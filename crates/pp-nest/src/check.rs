//! A layout measured without the engine (`docs/design.md` section 9): how
//! near its parts come to each other and to the bed's edge.

use pp_model::Point;
use crate::{Layout, Request};

/// How clear a layout is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clearance {
    /// The least distance between two parts' outlines: nothing when they
    /// cross or one lies inside another, and without end when there are
    /// fewer than two.
    pub between_mm: f64,
    /// The least distance from a part's outline to the bed's edge, less
    /// than nothing when a part is over it.
    pub edge_mm: f64,
}

impl Clearance {
    /// What a layout measures when a copy of it is nowhere: a turn or a
    /// move that is not a number. It keeps no request.
    const NOWHERE: Self = Self { between_mm: f64::NAN, edge_mm: f64::NAN };

    /// Whether the layout keeps the request's spacing and margin. A
    /// millionth of a millimetre is allowed for the measuring, but not
    /// down to nothing: with no spacing asked, parts that touch or lie
    /// over one another still do not keep it.
    pub fn keeps(&self, request: &Request) -> bool {
        const MEASURING: f64 = 1e-6;
        self.between_mm >= (request.spacing_mm - MEASURING).max(MEASURING) && self.edge_mm >= request.margin_mm - MEASURING
    }
}

type Box2 = (Point, Point);

fn bounds(points: &[Point]) -> Box2 {
    let mut low = [f64::MAX; 2];
    let mut high = [f64::MIN; 2];
    for p in points {
        for i in 0..2 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    (low, high)
}

/// How far apart two boxes are; nothing when they meet.
fn apart(a: &Box2, b: &Box2) -> f64 {
    let gap = |i: usize| (b.0[i] - a.1[i]).max(a.0[i] - b.1[i]).max(0.0);
    gap(0).hypot(gap(1))
}

fn cross(o: Point, a: Point, b: Point) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn point_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let along = [b[0] - a[0], b[1] - a[1]];
    let length = along[0] * along[0] + along[1] * along[1];
    let t = if length > 0.0 { (((p[0] - a[0]) * along[0] + (p[1] - a[1]) * along[1]) / length).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * along[0]).hypot(p[1] - a[1] - t * along[1])
}

/// The least distance between two segments; nothing when they meet.
fn segments(a: [Point; 2], b: [Point; 2]) -> f64 {
    let (d1, d2) = (cross(b[0], b[1], a[0]), cross(b[0], b[1], a[1]));
    let (d3, d4) = (cross(a[0], a[1], b[0]), cross(a[0], a[1], b[1]));
    if ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) {
        return 0.0;
    }
    point_to_segment(a[0], b[0], b[1]).min(point_to_segment(a[1], b[0], b[1])).min(point_to_segment(b[0], a[0], a[1])).min(point_to_segment(b[1], a[0], a[1]))
}

/// Whether `p` is inside an outline, counted by how many times the
/// outline winds about it: an outline that crosses itself or goes round
/// twice is taken for everything it goes round, which is what the engine
/// keeps clear for it (its convex hull). A shadow's outline does neither.
fn inside(outline: &[Point], p: Point) -> bool {
    let mut winding = 0;
    for i in 0..outline.len() {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        if a[1] <= p[1] {
            if b[1] > p[1] && cross(a, b, p) > 0.0 {
                winding += 1;
            }
        } else if b[1] <= p[1] && cross(a, b, p) < 0.0 {
            winding -= 1;
        }
    }
    winding != 0
}

/// A copy as it lies: its outline, the box round it, and the box round
/// each of its edges.
struct Lying {
    outline: Vec<Point>,
    around: Box2,
    edges: Vec<Box2>,
}

impl Lying {
    fn edge(&self, i: usize) -> [Point; 2] {
        [self.outline[i], self.outline[(i + 1) % self.outline.len()]]
    }
}

/// The least distance between two outlines, if it is less than `under`.
fn between(a: &Lying, b: &Lying, under: f64) -> Option<f64> {
    if apart(&a.around, &b.around) >= under {
        return None;
    }
    // With no holes, one outline inside another is an overlap whose edges
    // need not cross.
    if inside(&b.outline, a.outline[0]) || inside(&a.outline, b.outline[0]) {
        return Some(0.0);
    }
    let mut least = under;
    // Only the edges of each that come near the other's box can be nearest.
    let near_a: Vec<usize> = (0..a.edges.len()).filter(|&i| apart(&a.edges[i], &b.around) < least).collect();
    let near_b: Vec<usize> = (0..b.edges.len()).filter(|&j| apart(&b.edges[j], &a.around) < least).collect();
    for &i in &near_a {
        for &j in &near_b {
            if apart(&a.edges[i], &b.edges[j]) < least {
                least = least.min(segments(a.edge(i), b.edge(j)));
            }
        }
    }
    (least < under).then_some(least)
}

/// Measures a layout of the request's items. An item's index out of range
/// panics: the layout is not of this request. A copy that is nowhere (a
/// turn or a move that is not a number, or an outline of no points) makes
/// both measures no number.
pub fn clearance(request: &Request, layout: &Layout) -> Clearance {
    let lying: Vec<Lying> = layout
        .placed
        .iter()
        .map(|placed| {
            let outline: Vec<Point> = request.set[placed.item].outline.iter().map(|&p| placed.apply(p)).collect();
            let edges = (0..outline.len()).map(|i| bounds(&[outline[i], outline[(i + 1) % outline.len()]])).collect();
            Lying { around: bounds(&outline), edges, outline }
        })
        .collect();

    let (low, high) = request.bed;
    // `min` and `max` pass over what is not a number, so a copy that is
    // nowhere would be boxed as if it were not there at all.
    // A copy with no outline is as lost.
    if lying.iter().any(|copy| copy.outline.is_empty()) || lying.iter().flat_map(|copy| &copy.outline).chain([&low, &high]).flatten().any(|x| !x.is_finite()) {
        return Clearance::NOWHERE;
    }
    let edge_mm = lying
        .iter()
        .map(|copy| (0..2).map(|i| (copy.around.0[i] - low[i]).min(high[i] - copy.around.1[i])).fold(f64::INFINITY, f64::min))
        .fold(f64::INFINITY, f64::min);

    let mut between_mm = f64::INFINITY;
    // Sorted along x, a copy need only be tried against those that begin
    // before it ends, by more than the least found.
    let mut order: Vec<usize> = (0..lying.len()).collect();
    order.sort_by(|&a, &b| lying[a].around.0[0].total_cmp(&lying[b].around.0[0]));
    for (n, &a) in order.iter().enumerate() {
        for &b in &order[n + 1..] {
            if lying[b].around.0[0] - lying[a].around.1[0] >= between_mm {
                break;
            }
            if let Some(nearer) = between(&lying[a], &lying[b], between_mm) {
                between_mm = nearer;
            }
        }
    }
    Clearance { between_mm, edge_mm }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Item, Placed, Turns};

    fn request(outline: Vec<Point>) -> Request {
        Request { bed: ([0.0, 0.0], [100.0, 50.0]), set: vec![Item { outline, count: 1 }], spacing_mm: 2.0, margin_mm: 1.0, turns: Turns::Any, seed: 0, tries: 1, time: None }
    }

    fn square() -> Vec<Point> {
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]
    }

    fn at(x: f64, y: f64, turn_deg: f64) -> Placed {
        Placed { item: 0, turn_deg, move_mm: [x, y] }
    }

    fn measure(request: &Request, placed: Vec<Placed>) -> Clearance {
        clearance(request, &Layout { sets: placed.len(), placed })
    }

    #[test]
    fn the_gap_between_two_squares_is_measured() {
        let request = request(square());
        let measured = measure(&request, vec![at(5.0, 5.0, 0.0), at(18.0, 6.0, 0.0)]);
        assert!((measured.between_mm - 3.0).abs() < 1e-12, "{measured:?}");
        assert!((measured.edge_mm - 5.0).abs() < 1e-12, "{measured:?}");
        assert!(measured.keeps(&request));
    }

    #[test]
    fn a_corner_towards_a_side_is_measured_to_the_side() {
        let request = request(square());
        // The second square stands on a corner. Turned about its own first
        // corner, its leftmost is half a diagonal to the left and up: that
        // one is put 1.5 mm from the middle of the first's right side.
        let half = 50f64.sqrt();
        let measured = measure(&request, vec![at(5.0, 5.0, 0.0), at(16.5 + half, 10.0 - half, 45.0)]);
        assert!((measured.between_mm - 1.5).abs() < 1e-9, "{measured:?}");
    }

    #[test]
    fn squares_that_cross_are_no_distance_apart() {
        let request = request(square());
        assert_eq!(measure(&request, vec![at(5.0, 5.0, 0.0), at(12.0, 8.0, 0.0)]).between_mm, 0.0);
    }

    #[test]
    fn one_inside_another_is_no_distance_apart() {
        let mut request = request(square());
        request.set.push(Item { outline: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]], count: 1 });
        let inner = Placed { item: 1, turn_deg: 0.0, move_mm: [9.0, 9.0] };
        assert_eq!(measure(&request, vec![at(5.0, 5.0, 0.0), inner]).between_mm, 0.0);
    }

    #[test]
    fn a_copy_that_is_nowhere_keeps_no_request() {
        let request = request(square());
        for lost in [Placed { item: 0, turn_deg: 0.0, move_mm: [f64::NAN, 20.0] }, Placed { item: 0, turn_deg: f64::NAN, move_mm: [20.0, 20.0] }, Placed { item: 0, turn_deg: 0.0, move_mm: [f64::INFINITY, 20.0] }] {
            let measured = measure(&request, vec![at(5.0, 5.0, 0.0), lost]);
            assert!(measured.between_mm.is_nan() && measured.edge_mm.is_nan(), "{measured:?}");
            assert!(!measured.keeps(&request));
            assert!(!measure(&request, vec![lost]).keeps(&request));
        }
        let mut request = request;
        request.set.push(Item { outline: Vec::new(), count: 1 });
        assert!(!measure(&request, vec![at(5.0, 5.0, 0.0), Placed { item: 1, turn_deg: 0.0, move_mm: [20.0, 20.0] }]).keeps(&request));
    }

    #[test]
    fn with_no_spacing_asked_parts_still_may_not_touch_or_overlap() {
        let request = Request { spacing_mm: 0.0, ..request(square()) };
        // One on another, crossing, touching along a side.
        for second in [at(5.0, 5.0, 0.0), at(12.0, 8.0, 0.0), at(15.0, 5.0, 0.0)] {
            let measured = measure(&request, vec![at(5.0, 5.0, 0.0), second]);
            assert_eq!(measured.between_mm, 0.0);
            assert!(!measured.keeps(&request), "{second:?}");
        }
        assert!(measure(&request, vec![at(5.0, 5.0, 0.0), at(15.001, 5.0, 0.0)]).keeps(&request));
    }

    #[test]
    fn an_outline_that_goes_round_twice_hides_nothing_inside_it() {
        // Round the outside of a square and then round just inside it:
        // counted by crossings, its middle would be outside.
        let twice = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [1.0, 1.0], [9.0, 1.0], [9.0, 9.0], [1.0, 9.0]];
        let mut request = request(twice);
        request.set.push(Item { outline: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]], count: 1 });
        let within = Placed { item: 1, turn_deg: 0.0, move_mm: [24.0, 24.0] };
        assert_eq!(measure(&request, vec![at(20.0, 20.0, 0.0), within]).between_mm, 0.0);
    }

    #[test]
    fn a_part_over_the_edge_is_less_than_nothing_from_it() {
        let request = request(square());
        let measured = measure(&request, vec![at(93.0, 5.0, 0.0)]);
        assert!((measured.edge_mm + 3.0).abs() < 1e-12, "{measured:?}");
        assert_eq!(measured.between_mm, f64::INFINITY);
        assert!(!measured.keeps(&request));
    }

    #[test]
    fn a_layout_too_tight_does_not_keep_the_request() {
        let request = request(square());
        assert!(!measure(&request, vec![at(5.0, 5.0, 0.0), at(16.9, 5.0, 0.0)]).keeps(&request));
        assert!(measure(&request, vec![at(5.0, 5.0, 0.0), at(17.0, 5.0, 0.0)]).keeps(&request));
        // Near enough to the edge to break the margin.
        assert!(!measure(&request, vec![at(0.5, 5.0, 0.0)]).keeps(&request));
    }

    #[test]
    fn the_nearest_pair_is_found_among_many() {
        let request = request(square());
        // A row of squares 3 mm apart, and one pair 2.5 mm apart in it.
        let mut placed: Vec<Placed> = (0..6).map(|i| at(2.0 + 13.0 * f64::from(i), 2.0, 0.0)).collect();
        placed.push(at(2.0 + 13.0 * 2.0, 14.5, 0.0));
        let measured = measure(&request, placed);
        assert!((measured.between_mm - 2.5).abs() < 1e-12, "{measured:?}");
    }
}
