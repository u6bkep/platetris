//! The engine, and the loop that fills a bed with it (`docs/design.md`
//! section 6, "Engine").
//!
//! sparrow packs a strip: its own loop shortens the strip each time the
//! items on it can be moved apart. Ours keeps the strip at the bed's size
//! and puts another set on it each time. Both are made of the same step,
//! sparrow's separator: given items lying over one another in a fixed
//! container, move them until none does, or give up.
//!
//! The separator's workers, its tracker of what lies over what and its
//! search for a better place are sparrow's, used as they are. Its outer
//! loop is written again here ([`Engine::separate`]), after sparrow's
//! `Separator::separate` and `move_items_multi` (MIT; `LICENSES/sparrow`
//! at the repository's root), because sparrow's can be stopped only
//! between bouts of hundreds of rounds, and this one after any round.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use jagua_rs::entities::{Item as EngineItem, Layout, PItemKey};
use jagua_rs::geometry::DTransformation;
use jagua_rs::geometry::shape_modification::ShapeModifyConfig;
use jagua_rs::io::export::int_to_ext_transformation;
use jagua_rs::io::ext_repr::{ExtItem, ExtOrientation, ExtRotation, ExtSPolygon, ExtShape};
use jagua_rs::io::import::Importer;
use jagua_rs::probs::spp::entities::{SPInstance, SPPlacement, SPProblem, SPSolution, Strip};
use pp_model::Point;
use rand::{RngExt, SeedableRng};
use rand::rngs::Xoshiro256PlusPlus;
use rayon::prelude::*;
use sparrow::config::DEFAULT_SPARROW_CONFIG;
use sparrow::consts::LBF_SAMPLE_CONFIG;
use sparrow::eval::lbf_evaluator::LBFEvaluator;
use sparrow::eval::sample_eval::SampleEval;
use sparrow::optimizer::separator::Separator;
use sparrow::quantify::tracker::CollisionTracker;
use sparrow::sample::search::search_placement;
use sparrow::sample::uniform_sampler::UniformBBoxSampler;

use crate::{Ended, Limits, MOST_COPIES, NestError, Placed, Request, Turns};

/// The engine is asked for a little more than the spacing wanted, so that
/// what it gives measures no less than the spacing (see [`crate::clearance`]).
/// Three things of its own can bring two parts nearer than it was asked:
///
/// - It rounds the corners of the room it keeps about a part with flat
///   cuts, which come up to 0.13% nearer than the round.
/// - It works in 32-bit numbers, good to some 3e-5 mm on a bed.
/// - It drops a point of an outline that is nearer than a
///   hundred-thousandth of the part's size to the point before, which can
///   leave its outline that far inside the one it was given. A part is no
///   longer than the bed is across.
pub(crate) fn asked_of_engine(request: &Request) -> f64 {
    let (low, high) = request.bed;
    request.spacing_mm * 1.002 + 0.01 + (high[0] - low[0]).hypot(high[1] - low[1]) * 2.5e-5
}

/// Whether a set was added.
pub(crate) enum Added {
    Yes,
    No(Ended),
}

pub(crate) struct Engine {
    separator: Separator,
    rng: Xoshiro256PlusPlus,
    /// One set's copies as items' indices, the largest first.
    order: Vec<usize>,
    /// What the engine's outline of each item is the request's outline less.
    centres: Vec<Point>,
    /// Where the engine's origin is in the bed's frame.
    origin: Point,
    turns: Turns,
    /// By area, no more sets than this can fit.
    pub most: usize,
    pub hulled: Vec<usize>,
}

impl Engine {
    /// `None` when there is no room for even one set: by area, or because
    /// a part is larger than the bed whichever way it may be turned.
    /// `asked` is the spacing the engine is to keep: [`asked_of_engine`].
    pub fn new(request: &Request, asked: f64) -> Result<Option<Self>, NestError> {
        let config = DEFAULT_SPARROW_CONFIG;
        let (low, high) = request.bed;
        // The engine keeps parts as far from the container's edge as from
        // each other. For a margin of our choosing it is given a container
        // that much larger or smaller than the bed, on every side. The
        // little more it is asked for is left out of this, so that it
        // covers the margin as it does the spacing.
        let overhang = request.spacing_mm - request.margin_mm;
        let across = (high[0] - low[0]).hypot(high[1] - low[1]);
        let size = [high[0] - low[0] + 2.0 * overhang, high[1] - low[1] + 2.0 * overhang];
        if size[0] <= asked || size[1] <= asked {
            return Ok(None);
        }

        // The engine makes its own, coarser outline of each part, never
        // inside the one it is given: a tenth of a percent more area, and
        // narrow bays closed. On the paper slicer's two parts that is 73
        // points for 391, the same counts found, and half the time
        // (2026-12-22, design section 6).
        let importer = Importer::new(config.cde_config, config.poly_simpl_tolerance, config.narrow_concavity_cutoff_ratio).with_min_item_separation(asked as f32).map_err(|err| NestError(format!("the spacing could not be given to the nesting engine: {err:#}")))?;
        let rotation = match request.turns {
            Turns::Any => ExtRotation::Continuous {},
            Turns::Quarter => ExtRotation::Discrete { angles: vec![0.0, 90.0, 180.0, 270.0] },
            Turns::AsPlaced => ExtRotation::Discrete { angles: vec![0.0] },
        };
        let mut items: Vec<(Arc<EngineItem>, usize)> = Vec::new();
        let mut centres = Vec::new();
        let mut hulled = Vec::new();
        for (i, item) in request.set.iter().enumerate() {
            // The engine's numbers are 32-bit: it is given each outline
            // about its own middle, where they are finest.
            let span = [0, 1].map(|axis| item.outline.iter().fold((f64::MAX, f64::MIN), |(least, most), p| (least.min(p[axis]), most.max(p[axis]))));
            let centre = span.map(|(least, most)| (least + most) / 2.0);
            // A part longer one way than the bed is from corner to corner
            // lies on it no way up, and is not shown to the engine.
            if span.iter().any(|(least, most)| most - least > across) {
                return Ok(None);
            }
            // The engine's making of its own outline takes time as the
            // cube of the points: a quarter of a second at 400, 18 s at
            // 1,600. An outline of more is first made coarser here, never
            // inside what was given.
            let coarser = fewer_points(&item.outline);
            let outline = coarser.as_deref().unwrap_or(&item.outline);
            let import = |outline: &[Point]| {
                let points = outline.iter().map(|p| ((p[0] - centre[0]) as f32, (p[1] - centre[1]) as f32)).collect();
                let item = ExtItem { id: i as u64, orientation: ExtOrientation { rotation: rotation.clone(), reflection_axes: Vec::new() }, shape: ExtShape::SimplePolygon(ExtSPolygon(points)), min_quality: None };
                importer.import_item(&item, i)
            };
            let imported = match import(outline) {
                Ok(imported) => imported,
                // An outline the engine will not take (one that meets
                // itself once its points are rounded, say) is given as its
                // convex hull: more room than it needs, never less.
                Err(first) => {
                    hulled.push(i);
                    let hull = pp_shadow::convex_hull(item.outline.iter().copied());
                    let coarser = fewer_points(&hull);
                    import(coarser.as_deref().unwrap_or(&hull)).map_err(|_| NestError(format!("part {i}'s outline could not be given to the nesting engine: {first:#}")))?
                }
            };
            items.push((imported, item.count));
            centres.push(centre);
        }

        let strip = Strip::new(size[1] as f32, config.cde_config, ShapeModifyConfig { offset: importer.shape_modify_config.offset, simplify_tolerance: None, narrow_concavity_cutoff: None }, size[0] as f32).map_err(|err| NestError(format!("the bed could not be given to the nesting engine: {err:#}")))?;
        let problem = |items: Vec<(Arc<EngineItem>, usize)>| SPProblem::new(SPInstance::new(items, strip)).map_err(|err| NestError(format!("the bed could not be given to the nesting engine: {err:#}")));

        let empty = problem(items.clone())?;
        // With the turns given one by one, a part that fits none of them
        // fits not at all. (Of any angle the engine tries sixteen, which
        // proves nothing.)
        let bed = empty.layout().container().outer_cd().bbox();
        if request.turns != Turns::Any && items.iter().any(|(item, _)| UniformBBoxSampler::new(bed, item, bed).is_none()) {
            return Ok(None);
        }
        // What the engine keeps clear about each part does not overlap, and
        // lies inside its container: their areas bound the count.
        let room = f64::from(empty.layout().container().outer_cd().area());
        let set: f64 = items.iter().map(|(item, count)| f64::from(item.shape_cd().area()) * *count as f64).sum();
        let most = (room / set * (1.0 + 1e-6)).floor() as usize;
        if most == 0 {
            return Ok(None);
        }

        let mut order: Vec<usize> = (0..items.len()).collect();
        let weight = |i: usize| items[i].0.shape_cd().surrogate().convex_hull_area * items[i].0.shape_cd().diameter();
        order.sort_by(|&a, &b| weight(b).total_cmp(&weight(a)));
        let order = order.into_iter().flat_map(|i| std::iter::repeat_n(i, items[i].1)).collect();

        // The engine counts down from a demand for each item: it is asked
        // for all that could ever be put on the bed.
        let demanded = items.into_iter().map(|(item, count)| (item, count.saturating_mul(most.min(MOST_COPIES)))).collect();
        let mut rng = Xoshiro256PlusPlus::seed_from_u64(request.seed);
        let separator = Separator::new(problem(demanded)?, Xoshiro256PlusPlus::from_rng(&mut rng), config.expl_cfg.separator_config);
        Ok(Some(Self { separator, rng, order, centres, origin: [low[0] - overhang, low[1] - overhang], turns: request.turns, most, hulled }))
    }

    /// Puts one more set on the bed, or leaves the bed as it was.
    pub fn add_set(&mut self, tries: usize, limits: &Limits<'_>, stop: &mut dyn FnMut() -> bool) -> Added {
        let before = self.separator.prob.save();
        if self.lay_set() {
            return Added::Yes;
        }
        // Some of the set lie over others. Can they all be moved apart?
        self.separator.ct = CollisionTracker::new(self.separator.prob.layout());
        let mut nearest: Option<(SPSolution, f32)> = None;
        for _ in 0..tries.max(1) {
            if limits.reached().is_some() {
                break;
            }
            if let Some((miss, _)) = &nearest {
                // Again from the nearest miss, with fresh weights and two
                // of its copies thrown elsewhere.
                self.separator.rollback(miss, None);
                self.disturb();
            }
            let (reached, loss) = self.separate(limits, stop);
            if loss == 0.0 {
                return Added::Yes;
            }
            if nearest.as_ref().is_none_or(|(_, least)| loss < *least) {
                nearest = Some((reached, loss));
            }
        }
        self.separator.rollback(&before, None);
        Added::No(limits.reached().unwrap_or(Ended::NoRoomFound))
    }

    /// Moves the copies on the bed until none lies over another or over
    /// the bed's edge, or gives up: the best layout it came to, which the
    /// bed is left in, and how much still lies over (nothing, if it
    /// succeeded).
    ///
    /// After sparrow's `Separator::separate`, to the letter but for the
    /// limits, which are looked at before every round. A bout goes on until
    /// so many rounds in a row have gained nothing; a bout that gains
    /// little is a strike, and so many strikes end it.
    fn separate(&mut self, limits: &Limits<'_>, stop: &mut dyn FnMut() -> bool) -> (SPSolution, f32) {
        let separator = &mut self.separator;
        let mut least = (separator.prob.save(), separator.ct.save());
        let mut least_loss = separator.ct.get_total_loss();
        let mut strikes = 0;
        'bouts: while strikes < separator.config.strike_limit && limits.reached().is_none() {
            let mut gained_nothing = 0;
            let loss_before = separator.ct.get_total_loss();
            while gained_nothing < separator.config.iter_no_imprv_limit {
                if stop() {
                    limits.asked.store(true, Ordering::Relaxed);
                }
                if limits.reached().is_some() {
                    break;
                }
                round(separator);
                let loss = separator.ct.get_total_loss();
                if loss == 0.0 {
                    least = (separator.prob.save(), separator.ct.save());
                    least_loss = loss;
                    break 'bouts;
                } else if loss < least_loss {
                    // Only a gain of some size starts the count again.
                    if loss < least_loss * 0.98 {
                        gained_nothing = 0;
                    }
                    least = (separator.prob.save(), separator.ct.save());
                    least_loss = loss;
                } else {
                    gained_nothing += 1;
                }
                separator.ct.update_weights();
            }
            if loss_before * 0.98 <= least_loss {
                strikes += 1;
            } else {
                strikes = 0;
            }
            separator.rollback(&least.0, Some(&least.1));
        }
        (least.0, least_loss)
    }

    /// Throws the copy that lies most over others, and one other, each to
    /// somewhere else on the bed.
    fn disturb(&mut self) {
        let keys: Vec<PItemKey> = self.separator.prob.layout().placed_items().keys().collect();
        let Some(worst) = keys.iter().copied().max_by(|&a, &b| self.separator.ct.get_loss(a).total_cmp(&self.separator.ct.get_loss(b))) else { return };
        let other = keys[self.rng.random_range(0..keys.len())];
        for key in [Some(worst), (other != worst).then_some(other)].into_iter().flatten() {
            let layout = self.separator.prob.layout();
            let item = Arc::clone(layout.placed_items()[key].item());
            let d_transf = anywhere(layout, &item, &mut self.rng);
            self.separator.move_item(key, d_transf);
        }
    }

    /// Lays a set's copies on the bed: each where it is clear of everything
    /// and nearest the bed's left and bottom, or, when no such place is
    /// found, anywhere. Whether all are clear.
    fn lay_set(&mut self) -> bool {
        let mut clear = true;
        for n in 0..self.order.len() {
            let item_idx = self.order[n];
            let layout = self.separator.prob.layout();
            let item = Arc::clone(self.separator.prob.instance().item(item_idx));
            let (found, _) = search_placement(layout, &item, None, LBFEvaluator::new(layout, &item), LBF_SAMPLE_CONFIG, &mut self.rng);
            let d_transf = match found {
                Some((d_transf, SampleEval::Clear { .. })) => d_transf,
                _ => {
                    clear = false;
                    anywhere(layout, &item, &mut self.rng)
                }
            };
            self.separator.prob.place_item(SPPlacement { item_idx, d_transf });
        }
        clear
    }

    /// Where every copy on the bed is, in the request's terms.
    pub fn placed(&self) -> Vec<Placed> {
        self.separator
            .prob
            .layout()
            .placed_items()
            .values()
            .map(|placed| {
                let item = placed.item();
                // The engine's own outline is about the part's centroid;
                // this is the move of the outline it was given, which was
                // the request's less `centres`.
                let given = int_to_ext_transformation(&placed.d_transf(), &item.shape_orig().pre_transform);
                // The engine's angle is a 32-bit number of radians: a
                // quarter turn comes back as 90.0000025 degrees, and is
                // made the quarter turn that was meant.
                let turn_deg = match self.turns {
                    Turns::Any => f64::from(given.rotation()).to_degrees().rem_euclid(360.0),
                    Turns::Quarter => ((f64::from(given.rotation()).to_degrees() / 90.0).round() * 90.0).rem_euclid(360.0),
                    Turns::AsPlaced => 0.0,
                };
                let (x, y) = given.translation();
                let (sin, cos) = turn_deg.to_radians().sin_cos();
                let centre = self.centres[item.idx()];
                Placed { item: item.idx(), turn_deg, move_mm: [f64::from(x) + self.origin[0] - (cos * centre[0] - sin * centre[1]), f64::from(y) + self.origin[1] - (sin * centre[0] + cos * centre[1])] }
            })
            .collect()
    }
}

/// The most points of an outline the engine is given.
const MOST_POINTS: usize = 300;

/// An outline of more than [`MOST_POINTS`] points made one of fewer that
/// lies nowhere inside it: allowed to lie outside by 0.02 mm, then by
/// twice that, and so on until it is few enough. `None` when it is few
/// enough as it is.
fn fewer_points(outline: &[Point]) -> Option<Vec<Point>> {
    if outline.len() <= MOST_POINTS {
        return None;
    }
    let mut fewer = outline.to_vec();
    let mut tolerance = 0.02;
    // Sixteen doublings come to over a metre. What is still too many then
    // (an outline that winds about itself, which cannot be made coarser
    // without meeting itself) goes as it is, and takes the time it takes.
    for _ in 0..16 {
        fewer = pp_shadow::simplify(&fewer, tolerance);
        if fewer.len() <= MOST_POINTS {
            break;
        }
        tolerance *= 2.0;
    }
    Some(fewer)
}

/// One round of the separator, after sparrow's `move_items_multi`: every
/// worker starts from the layout as it is and moves each copy that lies
/// over another to the best place it finds, in an order of its own; the
/// worker left with the least lying over is taken.
fn round(separator: &mut Separator) {
    let from = separator.prob.save();
    let (tracker, workers) = (&separator.ct, &mut separator.workers);
    match separator.thread_pool.as_ref() {
        Some(pool) => pool.install(|| {
            workers.par_iter_mut().for_each(|worker| {
                worker.load(&from, tracker);
                worker.move_items();
            })
        }),
        // Where there are no threads (the browser), one after another.
        None => workers.iter_mut().for_each(|worker| {
            worker.load(&from, tracker);
            worker.move_items();
        }),
    }
    let best = separator.workers.iter().min_by(|a, b| a.ct.get_total_weighted_loss().total_cmp(&b.ct.get_total_weighted_loss())).expect("the separator has a worker");
    let (reached, tracker) = (best.prob.save(), best.ct.clone());
    separator.prob.restore(&reached);
    separator.ct = tracker;
}

/// Somewhere on the bed for an item, whatever lies there already.
fn anywhere(layout: &Layout, item: &EngineItem, rng: &mut Xoshiro256PlusPlus) -> DTransformation {
    let bed = layout.container().outer_cd().bbox();
    match UniformBBoxSampler::new(bed, item, bed) {
        Some(sampler) => sampler.sample(rng),
        // It lies on the bed at none of the turns the sampler tries (of
        // any angle, sixteen): the middle. The engine then finds no place
        // for it, since its search starts from the same turns.
        None => DTransformation::new(0.0, (bed.x_min + bed.width() / 2.0, bed.y_min + bed.height() / 2.0)),
    }
}
