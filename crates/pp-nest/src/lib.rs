//! How many sets of parts fit on a bed, and where each copy goes
//! (`docs/design.md` section 6).
//!
//! [`nest`] is given a bed, a set (some outlines, and how many of each make
//! one set), a spacing and a margin. It adds sets to the bed one at a time
//! for as long as it can find room, and gives every layout it finds to a
//! [`Watch`] as it finds it. [`job`] makes the request for one bed of a
//! project.
//!
//! The engine is `sparrow` on `jagua-rs`. Nothing outside this crate names
//! either, so the engine can be replaced without touching its callers. What
//! it gives is not taken on trust: [`clearance`] measures a layout without
//! it, and [`nest`] reports no layout that measures short ([`Ended::Fault`]).

mod check;
mod engine;
mod job;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jagua_rs::Instant;
use pp_model::Point;

pub use check::{Clearance, clearance};
pub use job::{Job, Note, Offered, Refused, job, offered};

/// One part of a set.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The part's outline in the bed's frame, where it lies now. The last
    /// point joins the first. A [`Placed`] says where a copy of it goes.
    ///
    /// It is to be a simple polygon, as a shadow's outline is, wound
    /// either way. One that crosses itself is nested as its convex hull
    /// ([`Outcome::hulled`]).
    pub outline: Vec<Point>,
    /// How many of it make one set.
    pub count: usize,
}

/// How a part may be turned about Z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turns {
    /// To any angle. The engine starts from sixteen, the part as it lies
    /// among them, and turns a little from each: a part that lies on the
    /// bed only at some angle between two of them is given no place.
    Any,
    /// By quarter turns from how it lies.
    Quarter,
    /// Not at all: every copy lies as its part does now.
    AsPlaced,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The least and greatest corners of the bed, in its own frame.
    pub bed: (Point, Point),
    pub set: Vec<Item>,
    /// The least distance between two parts.
    pub spacing_mm: f64,
    /// The least distance between a part and the bed's edge.
    pub margin_mm: f64,
    pub turns: Turns,
    /// The same seed and request give the same search, unless it is cut
    /// short by `time` or by its watcher.
    pub seed: u64,
    /// How many times a set that will not go in is tried, each time from
    /// other places, before the count stands.
    pub tries: usize,
    /// Stop after this long with the best found. The engine is first
    /// given the parts, which takes a fraction of a second whatever the
    /// limit; after that the clock is looked at before every round of
    /// moving parts apart, and a search runs over by one round: a tenth
    /// of a second at the worst seen.
    pub time: Option<Duration>,
}

/// Where one copy goes: its item's outline turned about the frame's origin
/// by `turn_deg`, counter-clockwise, then moved by `move_mm`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Index into [`Request::set`].
    pub item: usize,
    pub turn_deg: f64,
    pub move_mm: Point,
}

impl Placed {
    /// Where the copy has the point `p` of its item's outline.
    pub fn apply(&self, p: Point) -> Point {
        let (sin, cos) = self.turn_deg.to_radians().sin_cos();
        [cos * p[0] - sin * p[1] + self.move_mm[0], sin * p[0] + cos * p[1] + self.move_mm[1]]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// How many sets are on the bed.
    pub sets: usize,
    /// `sets` times each item's count of copies of it, in no order.
    pub placed: Vec<Placed>,
}

/// Why the search ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ended {
    /// No further set has room: by area alone, or because a part is
    /// larger than the bed whichever way it may be turned. Both are
    /// reckoned with the little more room the engine is asked to keep
    /// (see [`nest`]), so a set that would fit with less than that to
    /// spare is counted as not fitting.
    Full,
    /// A further set was tried [`Request::tries`] times and would not go in.
    /// This is not a proof that it cannot.
    NoRoomFound,
    /// [`Request::time`] ran out.
    OutOfTime,
    /// The watcher asked.
    Stopped,
    /// A further set would make more than [`MOST_COPIES`] copies.
    TooMany,
    /// The engine gave a layout that measured short of the request's
    /// spacing or margin; this is what it measured. That layout is not
    /// reported and the search went no further: the outcome's layout is
    /// the last that measured true. It is a fault in the tool, which asks
    /// the engine for a little more room than is wanted so that this does
    /// not happen.
    Fault(Clearance),
}

/// The longest side a bed may have: ten metres.
pub const MOST_BED_MM: f64 = 10_000.0;

/// How far from the frame's origin a bed's corner or an outline's point
/// may be: a kilometre, as far as a shadow is cast (`pp_shadow`).
pub const FARTHEST_MM: f64 = 1e6;

/// The most copies put on one bed. The engine keeps a number for every
/// pair of them, and several such tables at once: at 2,000 copies each
/// is 16 MB.
pub const MOST_COPIES: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// The most sets found to fit; none, if not even one was.
    pub layout: Layout,
    pub ended: Ended,
    /// The items the engine would not take as they were, and was given the
    /// convex hull of instead.
    pub hulled: Vec<usize>,
}

/// Told of each larger layout as it is found, and asked whether to go on.
pub trait Watch {
    fn found(&mut self, layout: &Layout);
    /// Return true to stop early. The best layout so far is returned. It
    /// is asked before every set and every round of moving parts apart.
    fn stop(&self) -> bool {
        false
    }
}

/// Watches nothing and never stops early.
pub struct Unwatched;
impl Watch for Unwatched {
    fn found(&mut self, _: &Layout) {}
}

#[derive(Clone, Debug, PartialEq)]
pub struct NestError(pub String);

impl std::fmt::Display for NestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for NestError {}

/// What may stop the search between one step and the next.
pub(crate) struct Limits<'a> {
    pub deadline: Option<Instant>,
    pub asked: &'a AtomicBool,
}

impl Limits<'_> {
    pub fn reached(&self) -> Option<Ended> {
        if self.asked.load(Ordering::Relaxed) {
            Some(Ended::Stopped)
        } else if self.deadline.is_some_and(|deadline| Instant::now() > deadline) {
            Some(Ended::OutOfTime)
        } else {
            None
        }
    }
}

/// Puts as many sets on the bed as it can find room for.
///
/// Parts are kept a little farther apart, and from the bed's edge, than
/// the request asks: 0.2% and some 0.02 mm, so that what the engine gives
/// measures no less than was asked ([`clearance`]). A fit with less than
/// that to spare is not found: squares of 32 mm, 2 mm apart, do not go
/// three across a bed of 100.
pub fn nest(request: &Request, watch: &mut impl Watch) -> Result<Outcome, NestError> {
    search(request, watch, engine::asked_of_engine(request))
}

/// [`nest`], with the engine asked to keep parts `asked` apart.
fn search(request: &Request, watch: &mut impl Watch, asked: f64) -> Result<Outcome, NestError> {
    // The engine works in 32-bit numbers and trusts what it is given: a
    // request that is no bed and parts is refused here.
    let distance = |x: f64, what: &str| if (0.0..=MOST_BED_MM).contains(&x) { Ok(()) } else { Err(NestError(format!("the {what} is {x} mm, which is no distance on a bed"))) };
    distance(request.spacing_mm, "spacing")?;
    distance(request.margin_mm, "margin")?;
    let (low, high) = request.bed;
    for axis in 0..2 {
        let side = high[axis] - low[axis];
        let sound = side > 0.0 && side <= MOST_BED_MM && low[axis].abs() <= FARTHEST_MM && high[axis].abs() <= FARTHEST_MM;
        // A corner that is no number makes every one of those false.
        if !sound {
            return Err(NestError(format!("the bed runs from {} to {} mm, which is no bed", low[axis], high[axis])));
        }
    }
    if request.set.is_empty() || request.set.iter().any(|item| item.count == 0) {
        return Err(NestError("the set has no parts, or none of one of them".into()));
    }
    for (i, item) in request.set.iter().enumerate() {
        if item.outline.len() < 3 {
            return Err(NestError(format!("part {i}'s outline has {} points, which is no outline", item.outline.len())));
        }
        if item.outline.iter().flatten().any(|x| x.is_nan() || x.abs() > FARTHEST_MM) {
            return Err(NestError(format!("part {i}'s outline has a point that is not a number, or is more than {FARTHEST_MM} mm from the frame's origin")));
        }
    }

    let stop_asked = AtomicBool::new(false);
    // A time too long to add to the clock is no limit.
    let limits = Limits { deadline: request.time.and_then(|time| Instant::now().checked_add(time)), asked: &stop_asked };
    let mut outcome = Outcome { layout: Layout::default(), ended: Ended::Full, hulled: Vec::new() };
    let Some(mut engine) = engine::Engine::new(request, asked)? else {
        // The bed is no larger than its margins, or too small for one set.
        return Ok(outcome);
    };
    outcome.hulled = engine.hulled.clone();
    let in_a_set = request.set.iter().fold(0usize, |sum, item| sum.saturating_add(item.count));

    outcome.ended = loop {
        if outcome.layout.sets >= engine.most {
            break Ended::Full;
        }
        if outcome.layout.placed.len().saturating_add(in_a_set) > MOST_COPIES {
            break Ended::TooMany;
        }
        if watch.stop() {
            break Ended::Stopped;
        }
        if let Some(ended) = limits.reached() {
            break ended;
        }
        match engine.add_set(request.tries, &limits, &mut || watch.stop()) {
            engine::Added::Yes => {
                let layout = Layout { sets: outcome.layout.sets + 1, placed: engine.placed() };
                let measured = clearance(request, &layout);
                if !measured.keeps(request) {
                    break Ended::Fault(measured);
                }
                watch.found(&layout);
                outcome.layout = layout;
            }
            engine::Added::No(ended) => break ended,
        }
    };
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Seen(Vec<usize>);
    impl Watch for Seen {
        fn found(&mut self, layout: &Layout) {
            self.0.push(layout.sets);
        }
    }

    fn squares(spacing_mm: f64, margin_mm: f64) -> Request {
        let outline = vec![[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]];
        Request { bed: ([0.0, 0.0], [100.0, 100.0]), set: vec![Item { outline, count: 1 }], spacing_mm, margin_mm, turns: Turns::AsPlaced, seed: 1, tries: 1, time: None }
    }

    #[test]
    fn a_layout_that_measures_short_is_not_reported() {
        // The engine is asked for half a millimetre less than is wanted.
        // The first square is laid in the bed's corner, and is that much
        // nearer the edge than the margin: nothing is reported.
        let request = squares(2.0, 1.0);
        let mut seen = Seen(Vec::new());
        let outcome = search(&request, &mut seen, 1.5).unwrap();
        assert!(seen.0.is_empty());
        assert_eq!(outcome.layout, Layout::default());
        let Ended::Fault(measured) = outcome.ended else { panic!("ended {:?}", outcome.ended) };
        assert!((measured.edge_mm - 0.5).abs() < 0.01, "{measured:?}");
    }
}
