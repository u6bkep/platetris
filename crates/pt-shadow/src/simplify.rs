//! An outline reduced to fewer points, outward only.
//!
//! Two changes take a point away without cutting inside the outline, and
//! every change made is one of them:
//!
//! - **filling a notch**: a point where the outline turns inward (or runs
//!   straight) is dropped, and its neighbours joined across it;
//! - **squaring a corner**: an edge between two points where the outline
//!   turns outward is dropped, and the edges before and after it carried
//!   on until they meet.
//!
//! Each adds a triangle to the outline, and costs how far the furthest
//! point of that triangle is from the outline as it was. Each edge keeps
//! how far it may already lie from the outline given, and a change is made
//! only while what it costs, added to that, is within the tolerance; so
//! however many are made, no point of the result is further out than the
//! tolerance. The cheaper are tried first.
//!
//! A change is not made if the edge it lays would meet another part of the
//! outline. Where a slot is narrower than the tolerance its two sides would
//! otherwise grow across one another, and whatever lay behind the slot be
//! closed in: far more than the tolerance from anything given.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use pt_model::Point;

use crate::twice_area;

/// `outline` with fewer points: nowhere inside it, and nowhere more than
/// `tolerance` outside it. Returned counter-clockwise.
///
/// That is promised of a simple polygon: one that neither crosses nor
/// touches itself, as [`crate::boundaries`] gives. Of any other, and of
/// one with points that are not numbers, only that this returns.
pub fn simplify(outline: &[Point], tolerance: f64) -> Vec<Point> {
    let mut points = outline.to_vec();
    if twice_area(&points) < 0.0 {
        points.reverse();
    }
    if points.len() < 4 {
        return points;
    }

    let mut ring = Ring::new(points);
    let mut near = Near::new(&ring);
    let mut queue = BinaryHeap::new();
    for v in 0..ring.at.len() {
        ring.propose(v, &mut queue);
    }
    while let Some(Candidate { cost, change, stamps }) = queue.pop() {
        if !stamps.iter().flatten().all(|&(v, stamp)| ring.alive[v] && ring.stamp[v] == stamp) {
            continue;
        }
        match change {
            Change::Fill(v) => {
                let (before, after) = (ring.prev[v], ring.next[v]);
                let (further_back, further_on) = (ring.prev[before], ring.next[after]);
                let off = cost + ring.off[before].max(ring.off[v]);
                // Asked this way round, a tolerance that is no number
                // allows nothing.
                let allowed = off <= tolerance;
                if !allowed || ring.count <= 3 {
                    continue;
                }
                // The edges at either end of the new one share a point
                // with it, and are in its way only if they run back into
                // the notch.
                let notch = [ring.at[before], ring.at[v], ring.at[after]];
                if in_triangle(ring.at[further_back], notch)
                    || in_triangle(ring.at[further_on], notch)
                    || near.meets(&ring, ring.at[before], ring.at[after], &[further_back, before, v, after])
                {
                    continue;
                }
                ring.alive[v] = false;
                ring.join(before, after, off);
                ring.count -= 1;
                near.add(&ring, before);
                for v in [ring.prev[further_back], further_back, before, after, further_on] {
                    ring.propose(v, &mut queue);
                }
            }
            Change::Square(b, c, corner) => {
                let (a, d) = (ring.prev[b], ring.next[c]);
                let off = cost + ring.off[a].max(ring.off[b]).max(ring.off[c]);
                let allowed = off <= tolerance;
                if !allowed || ring.count <= 4 {
                    continue;
                }
                // The two edges already there are only made longer: what
                // is new of them is from `b` to the corner and from the
                // corner to `c`.
                let own = [a, b, c];
                if near.meets(&ring, ring.at[b], corner, &own) || near.meets(&ring, corner, ring.at[c], &own) {
                    continue;
                }
                let further_back = ring.prev[a];
                ring.alive[b] = false;
                ring.alive[c] = false;
                let p = ring.add(corner);
                ring.join(a, p, off);
                ring.join(p, d, off);
                ring.count -= 1;
                near.add(&ring, a);
                near.add(&ring, p);
                for v in [ring.prev[further_back], further_back, a, p, d, ring.next[d]] {
                    ring.propose(v, &mut queue);
                }
            }
        }
    }
    ring.points()
}

/// The outline as a ring of points, each knowing its neighbours.
struct Ring {
    at: Vec<Point>,
    prev: Vec<usize>,
    next: Vec<usize>,
    alive: Vec<bool>,
    /// Counts the changes to a point's neighbours: a change thought of
    /// before one of its points' neighbours changed is thought of again.
    stamp: Vec<u32>,
    /// How far the edge from this point to the next may lie outside the
    /// outline given.
    off: Vec<f64>,
    count: usize,
}

enum Change {
    /// Drop this point.
    Fill(usize),
    /// Drop the edge between these two points, for the corner where its
    /// neighbours meet.
    Square(usize, usize, Point),
}

struct Candidate {
    cost: f64,
    change: Change,
    /// The points it was worked out from, and their stamps then.
    stamps: [Option<(usize, u32)>; 4],
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Candidate {
    /// The cheapest is the greatest: the heap gives it first.
    fn cmp(&self, other: &Self) -> Ordering {
        other.cost.total_cmp(&self.cost)
    }
}

fn cross(u: Point, w: Point) -> f64 {
    u[0] * w[1] - u[1] * w[0]
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

/// How far `p` is from the line through `a` and `b` (from `a`, when they
/// are one point).
fn off_line(p: Point, a: Point, b: Point) -> f64 {
    let along = sub(b, a);
    let length = along[0].hypot(along[1]);
    if length == 0.0 {
        let to = sub(p, a);
        return to[0].hypot(to[1]);
    }
    cross(along, sub(p, a)).abs() / length
}

/// How far `p` is from the nearest point of the edge from `a` to `b`.
fn off_edge(p: Point, a: Point, b: Point) -> f64 {
    let (along, to) = (sub(b, a), sub(p, a));
    let square = along[0] * along[0] + along[1] * along[1];
    let t = if square == 0.0 { 0.0 } else { ((to[0] * along[0] + to[1] * along[1]) / square).clamp(0.0, 1.0) };
    (to[0] - t * along[0]).hypot(to[1] - t * along[1])
}

/// Whether `p` is within the box around `corners`.
fn in_box(p: Point, corners: &[Point]) -> bool {
    (0..2).all(|axis| {
        let low = corners.iter().map(|c| c[axis]).fold(f64::INFINITY, f64::min);
        let high = corners.iter().map(|c| c[axis]).fold(f64::NEG_INFINITY, f64::max);
        low <= p[axis] && p[axis] <= high
    })
}

/// Whether `p` is in the triangle or on its edge. A triangle of no width
/// is the line between its ends.
fn in_triangle(p: Point, [a, b, c]: [Point; 3]) -> bool {
    let sides = [cross(sub(b, a), sub(p, a)), cross(sub(c, b), sub(p, b)), cross(sub(a, c), sub(p, c))];
    in_box(p, &[a, b, c]) && !(sides.iter().any(|&s| s > 0.0) && sides.iter().any(|&s| s < 0.0))
}

/// Whether the edge from `p` to `q` and the edge from `a` to `b` have a
/// point in common, an end of either included.
fn meet(p: Point, q: Point, a: Point, b: Point) -> bool {
    let (a_side, b_side) = (cross(sub(q, p), sub(a, p)), cross(sub(q, p), sub(b, p)));
    let (p_side, q_side) = (cross(sub(b, a), sub(p, a)), cross(sub(b, a), sub(q, a)));
    let apart = |s: f64, t: f64| (s > 0.0 && t < 0.0) || (s < 0.0 && t > 0.0);
    (apart(a_side, b_side) && apart(p_side, q_side))
        || (a_side == 0.0 && in_box(a, &[p, q]))
        || (b_side == 0.0 && in_box(b, &[p, q]))
        || (p_side == 0.0 && in_box(p, &[a, b]))
        || (q_side == 0.0 && in_box(q, &[a, b]))
}

impl Ring {
    fn new(points: Vec<Point>) -> Self {
        let n = points.len();
        Self {
            prev: (0..n).map(|i| (i + n - 1) % n).collect(),
            next: (0..n).map(|i| (i + 1) % n).collect(),
            alive: vec![true; n],
            stamp: vec![0; n],
            off: vec![0.0; n],
            count: n,
            at: points,
        }
    }

    fn add(&mut self, at: Point) -> usize {
        self.at.push(at);
        self.prev.push(0);
        self.next.push(0);
        self.alive.push(true);
        self.stamp.push(0);
        self.off.push(0.0);
        self.at.len() - 1
    }

    /// Makes `to` follow `from`, by an edge that may lie `off` outside.
    fn join(&mut self, from: usize, to: usize, off: f64) {
        self.next[from] = to;
        self.prev[to] = from;
        self.off[from] = off;
        self.stamp[from] += 1;
        self.stamp[to] += 1;
    }

    /// Positive where the outline turns outward at `v` (to the left, the
    /// outline running counter-clockwise).
    fn turn(&self, v: usize) -> f64 {
        cross(sub(self.at[v], self.at[self.prev[v]]), sub(self.at[self.next[v]], self.at[v]))
    }

    fn stamped(&self, v: usize) -> Option<(usize, u32)> {
        Some((v, self.stamp[v]))
    }

    /// Queues the changes that begin at `v`: dropping it, and dropping the
    /// edge from it to the next.
    fn propose(&self, v: usize, queue: &mut BinaryHeap<Candidate>) {
        if !self.alive[v] {
            return;
        }
        let (before, after) = (self.prev[v], self.next[v]);
        if self.turn(v) <= 0.0 {
            // No point of the new edge is further from the two it
            // replaces than the notch is deep.
            queue.push(Candidate {
                cost: off_line(self.at[v], self.at[before], self.at[after]),
                change: Change::Fill(v),
                stamps: [self.stamped(before), self.stamped(v), self.stamped(after), None],
            });
            return;
        }
        // `v` turns outward. With the next doing so too, the edge between
        // them can go, if the edges either side of it meet beyond it.
        let (b, c) = (v, after);
        let (a, d) = (before, self.next[c]);
        if a == c || a == d || b == d || self.turn(c) <= 0.0 {
            return;
        }
        let (onward, back) = (sub(self.at[b], self.at[a]), sub(self.at[c], self.at[d]));
        let apart = cross(onward, back);
        if apart == 0.0 {
            return;
        }
        let across = sub(self.at[c], self.at[b]);
        let (t, s) = (cross(across, back) / apart, cross(across, onward) / apart);
        if t <= 0.0 || s <= 0.0 {
            return;
        }
        let corner = [self.at[b][0] + t * onward[0], self.at[b][1] + t * onward[1]];
        // The new corner is the furthest point from the edge dropped, and
        // it is from the edge, not from the line through it: beside a
        // sharp corner the nearest point of the edge is its end.
        queue.push(Candidate {
            cost: off_edge(corner, self.at[b], self.at[c]),
            change: Change::Square(b, c, corner),
            stamps: [self.stamped(a), self.stamped(b), self.stamped(c), self.stamped(d)],
        });
    }

    fn points(&self) -> Vec<Point> {
        let Some(start) = (0..self.at.len()).find(|&v| self.alive[v]) else { return Vec::new() };
        let mut points = Vec::with_capacity(self.count);
        let mut v = start;
        loop {
            points.push(self.at[v]);
            v = self.next[v];
            if v == start {
                return points;
            }
        }
    }
}

/// The ring's edges by where they lie, to find those a new edge might
/// meet without looking at them all.
///
/// The outline's box is cut into about as many squares as it has points.
/// An edge is noted, by the point it runs from, in every square its own
/// box touches; one whose box touches a great many (a long edge running
/// aslant) is noted once among the `long` instead, which are always looked
/// at. A note is never taken away: of a point that is gone it is passed
/// over, and of a point whose edge has changed it finds the edge there now.
/// What lies beyond the outline's box (a new corner may) counts as in the
/// squares along its rim.
struct Near {
    low: Point,
    square: f64,
    columns: usize,
    rows: usize,
    squares: Vec<Vec<u32>>,
    long: Vec<u32>,
}

impl Near {
    /// An edge whose box touches more squares than this is `long`.
    const MANY: usize = 64;

    fn new(ring: &Ring) -> Self {
        let n = ring.at.len();
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in &ring.at {
            for axis in 0..2 {
                low[axis] = low[axis].min(p[axis]);
                high[axis] = high[axis].max(p[axis]);
            }
        }
        let (width, height) = (high[0] - low[0], high[1] - low[1]);
        let mut square = (width * height / n as f64).sqrt().max(width.max(height) / n as f64);
        if !(square > 0.0 && square.is_finite()) {
            square = 1.0;
        }
        let count = |span: f64| ((span / square) as usize).saturating_add(1).min(n);
        let (mut columns, mut rows) = (count(width), count(height));
        // Never, of an outline whose points are numbers; one square does
        // for one whose points are not.
        if columns.saturating_mul(rows) > 4 * n {
            (columns, rows) = (1, 1);
        }
        let mut near = Self { low, square, columns, rows, squares: vec![Vec::new(); columns * rows], long: Vec::new() };
        for from in 0..n {
            near.add(ring, from);
        }
        near
    }

    /// The columns and the rows that the box around `p` and `q` touches.
    fn span(&self, p: Point, q: Point) -> [std::ops::RangeInclusive<usize>; 2] {
        let along = |axis: usize, count: usize| {
            let index = |x: f64| (((x - self.low[axis]) / self.square).max(0.0) as usize).min(count - 1);
            index(p[axis].min(q[axis]))..=index(p[axis].max(q[axis]))
        };
        [along(0, self.columns), along(1, self.rows)]
    }

    /// Notes the edge that now runs from `from`.
    fn add(&mut self, ring: &Ring, from: usize) {
        let [columns, rows] = self.span(ring.at[from], ring.at[ring.next[from]]);
        if (columns.end() - columns.start() + 1).saturating_mul(rows.end() - rows.start() + 1) > Self::MANY {
            self.long.push(from as u32);
            return;
        }
        for column in columns {
            for row in rows.clone() {
                self.squares[column * self.rows + row].push(from as u32);
            }
        }
    }

    /// Whether the edge from `p` to `q` would meet an edge of the ring,
    /// other than those that run from the points in `own`.
    fn meets(&self, ring: &Ring, p: Point, q: Point, own: &[usize]) -> bool {
        let in_the_way = |&from: &u32| {
            let from = from as usize;
            ring.alive[from] && !own.contains(&from) && meet(p, q, ring.at[from], ring.at[ring.next[from]])
        };
        if self.long.iter().any(in_the_way) {
            return true;
        }
        let [columns, rows] = self.span(p, q);
        columns.into_iter().any(|column| rows.clone().any(|row| self.squares[column * self.rows + row].iter().any(in_the_way)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{area, contains};

    /// How far `p` is from the nearest edge of `polygon`.
    fn off_boundary(p: Point, polygon: &[Point]) -> f64 {
        (0..polygon.len()).map(|i| off_edge(p, polygon[i], polygon[(i + 1) % polygon.len()])).fold(f64::MAX, f64::min)
    }

    /// Points along the polygon's edges, its corners among them.
    fn along(polygon: &[Point], each: usize) -> Vec<Point> {
        (0..polygon.len())
            .flat_map(|i| {
                let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
                (0..each).map(move |k| {
                    let t = k as f64 / each as f64;
                    [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
                })
            })
            .collect()
    }

    /// Checks all that is promised of `simple`: that it is nowhere inside
    /// `given` and nowhere more than `tolerance` outside it, at points all
    /// along the edges of each, and that it neither crosses nor touches
    /// itself.
    fn check(given: &[Point], simple: &[Point], tolerance: f64) {
        const NEAR: f64 = 1e-6;
        assert!(simple.len() <= given.len(), "no more points");
        assert!(twice_area(simple) > 0.0, "counter-clockwise");
        assert!(area(simple) >= area(given) - NEAR, "no smaller");
        for p in along(given, 4) {
            assert!(contains(simple, p) || off_boundary(p, simple) < NEAR, "{p:?} of the outline given is outside the result");
        }
        for p in along(simple, 16) {
            let off = off_boundary(p, given);
            assert!(off <= tolerance + NEAR, "{p:?} of the result is {off} from the outline given");
            assert!(!contains(given, p) || off < NEAR, "{p:?} of the result is inside the outline given");
        }
        let n = simple.len();
        for i in 0..n {
            for j in i + 2..n {
                if (j + 1) % n != i {
                    assert!(!meet(simple[i], simple[i + 1], simple[j], simple[(j + 1) % n]), "edges {i} and {j} of the result meet");
                }
            }
        }
    }

    fn circle(radius: f64, points: usize) -> Vec<Point> {
        (0..points)
            .map(|i| {
                let angle = std::f64::consts::TAU * i as f64 / points as f64;
                [radius * angle.cos(), radius * angle.sin()]
            })
            .collect()
    }

    #[test]
    fn points_along_an_edge_go_at_no_tolerance() {
        let square = vec![[0.0, 0.0], [5.0, 0.0], [10.0, 0.0], [10.0, 10.0], [4.0, 10.0], [0.0, 10.0], [0.0, 3.0]];
        let simple = simplify(&square, 0.0);
        assert_eq!(simple.len(), 4);
        check(&square, &simple, 0.0);
    }

    #[test]
    fn a_circle_keeps_its_shape_in_fewer_points() {
        let round = circle(50.0, 720);
        for tolerance in [0.01, 0.05, 0.2] {
            let simple = simplify(&round, tolerance);
            check(&round, &simple, tolerance);
        }
        // 720 points come to 318, 151 and 79 at these tolerances. The
        // fewest a polygon around this circle could have at 0.05 is 70.
        let counts = [0.01, 0.05, 0.2].map(|tolerance| simplify(&round, tolerance).len());
        assert!(counts[0] < 330 && counts[1] < 160 && counts[2] < 90, "{counts:?}");
    }

    #[test]
    fn a_small_notch_is_filled_and_a_large_one_kept() {
        // A 10 x 10 square with a notch 0.04 deep in its lower edge and one
        // 3 deep in its upper.
        let notched = vec![
            [0.0, 0.0], [4.0, 0.0], [5.0, 0.04], [6.0, 0.0], [10.0, 0.0],
            [10.0, 10.0], [6.0, 10.0], [5.0, 7.0], [4.0, 10.0], [0.0, 10.0],
        ];
        let simple = simplify(&notched, 0.05);
        check(&notched, &simple, 0.05);
        assert_eq!(simple.len(), 7);
        assert!(simple.contains(&[5.0, 7.0]));
        assert!(!simple.contains(&[5.0, 0.04]));
    }

    #[test]
    fn a_clockwise_outline_comes_back_counter_clockwise() {
        let mut round = circle(20.0, 90);
        round.reverse();
        let simple = simplify(&round, 0.05);
        round.reverse();
        check(&round, &simple, 0.05);
    }

    #[test]
    fn a_gear_is_never_cut_into() {
        // Teeth and gaps, each of several points: both changes at work.
        let gear: Vec<Point> = (0..1440)
            .map(|i| {
                let angle = std::f64::consts::TAU * i as f64 / 1440.0;
                let radius = 30.0 + 2.0 * (angle * 12.0).sin();
                [radius * angle.cos(), radius * angle.sin()]
            })
            .collect();
        for tolerance in [0.02, 0.1, 0.5] {
            let simple = simplify(&gear, tolerance);
            check(&gear, &simple, tolerance);
        }
        // 1440 points come to 432, 192 and 60.
        let counts = [0.02, 0.1, 0.5].map(|tolerance| simplify(&gear, tolerance).len());
        assert!(counts[0] < 450 && counts[1] < 200 && counts[2] < 70, "{counts:?}");
    }

    /// Squaring the blunt end of a needle puts the new corner far beyond
    /// its sharp point, though hardly off the line of the edge dropped
    /// (found by review, 2026-12-22: these came back 1.25 and 6.67 out).
    #[test]
    fn a_corner_beside_a_sharp_point_is_not_squared_far_beyond_it() {
        let needles: [&[Point]; 2] = [
            &[[-20.0, 0.0], [10.0, 0.0], [5.0, 0.5], [-20.0, 2.5], [-21.0, 1.25]],
            &[[0.0, 0.0], [100.0, 0.0], [80.0, 0.5], [0.0, 2.0], [-2.0, 1.0]],
        ];
        for needle in needles {
            check(needle, &simplify(needle, 0.2), 0.2);
        }
    }

    /// A room reached by a slot narrower than the tolerance. The slot's
    /// sides must not grow across one another, which would close the room
    /// in (found by review, 2026-12-22: at 0.8 the room was gone).
    #[test]
    fn a_narrow_slot_is_not_closed_over_the_room_behind_it() {
        let room = vec![
            [100.0, 100.0], [0.0, 100.0], [0.0, 0.0], [100.0, 0.0], [100.0, 49.9], [95.0, 50.4],
            [90.0, 49.4], [85.0, 50.4], [80.0, 49.9], [80.0, 20.0], [20.0, 20.0], [20.0, 80.0],
            [80.0, 80.0], [80.0, 50.1], [85.0, 50.6], [90.0, 49.6], [95.0, 50.6], [100.0, 50.1],
        ];
        // The middle of the room is 30 from its walls: no tolerance less
        // than that allows it to be covered.
        for tolerance in [0.3, 0.8, 1.5, 10.0] {
            let simple = simplify(&room, tolerance);
            check(&room, &simple, tolerance);
            assert!(!contains(&simple, [50.0, 50.0]), "the room is closed in at {tolerance}");
        }
    }

    #[test]
    fn a_tolerance_that_is_no_number_changes_nothing_but_the_winding() {
        let round = circle(20.0, 90);
        assert_eq!(simplify(&round, f64::NAN), round);
        assert_eq!(simplify(&round, -1.0), round);
    }

    #[test]
    fn points_that_are_no_numbers_do_not_stop_it() {
        let mut round = circle(20.0, 90);
        round[7] = [f64::NAN, 3.0];
        round[40] = [f64::INFINITY, f64::NEG_INFINITY];
        round[41] = [1e200, -1e200];
        for tolerance in [0.0, 0.05, f64::INFINITY] {
            assert!(simplify(&round, tolerance).len() <= round.len());
        }
    }

    /// The same every time, to the last bit, for the same seed.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }

        fn between(&mut self, low: f64, high: f64) -> f64 {
            low + (high - low) * self.roll()
        }
    }

    /// A shape that goes once round its middle, its radius jumping about:
    /// spikes, notches and slots between neighbouring spikes.
    fn star(dice: &mut Dice) -> Vec<Point> {
        let points = 8 + (dice.roll() * 120.0) as usize;
        let (size, rough) = (dice.between(2.0, 150.0), dice.roll());
        (0..points)
            .map(|i| {
                let angle = std::f64::consts::TAU * (i as f64 + dice.between(0.0, 0.9)) / points as f64;
                let radius = size * (1.0 - rough * dice.roll() * 0.9);
                [300.0 + radius * angle.cos(), 200.0 + radius * angle.sin()]
            })
            .collect()
    }

    /// A strip folded back and forth, the slots between its folds of any
    /// width down to a hundredth of a millimetre.
    fn comb(dice: &mut Dice) -> Vec<Point> {
        let teeth = 2 + (dice.roll() * 12.0) as usize;
        let (tall, lean) = (dice.between(5.0, 80.0), dice.between(-0.5, 0.5));
        let mut outline = vec![[0.0, -3.0]];
        let mut x = 0.0;
        for _ in 0..teeth {
            let (tooth, slot) = (dice.between(0.5, 6.0), 10f64.powf(dice.between(-2.0, 0.5)));
            // Up one side of the tooth, across its chamfered top, down
            // the other, and across the foot of the slot.
            outline.extend([[x, 0.0], [x + lean, tall], [x + tooth * 0.3 + lean, tall + dice.between(0.0, 0.4)], [x + tooth + lean, tall], [x + tooth, 0.0]]);
            x += tooth + slot;
        }
        outline.push([x, -3.0]);
        outline.reverse();
        outline
    }

    #[test]
    fn whatever_the_shape_the_promise_is_kept() {
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
        for case in 0..600 {
            let given = if case % 2 == 0 { star(&mut dice) } else { comb(&mut dice) };
            assert!(twice_area(&given) > 0.0);
            let tolerance = 10f64.powf(dice.between(-3.0, 0.7));
            let simple = simplify(&given, tolerance);
            check(&given, &simple, tolerance);
        }
    }

    /// Looking only at the edges nearby must find all that looking at
    /// every edge would.
    #[test]
    fn the_edges_nearby_are_all_the_edges_in_the_way() {
        let mut dice = Dice(0x2545_F491_4F6C_DD1D);
        for _ in 0..200 {
            let ring = Ring::new(star(&mut dice));
            let near = Near::new(&ring);
            for _ in 0..50 {
                let p = [dice.between(100.0, 500.0), dice.between(0.0, 400.0)];
                let reach = 10f64.powf(dice.between(-2.0, 2.5));
                let q = [p[0] + dice.between(-reach, reach), p[1] + dice.between(-reach, reach)];
                let all = (0..ring.at.len()).any(|from| meet(p, q, ring.at[from], ring.at[ring.next[from]]));
                assert_eq!(near.meets(&ring, p, q, &[]), all);
            }
        }
    }
}
