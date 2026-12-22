//! Triangles dropped onto the bed and unioned.
//!
//! The union is not asked of every triangle. Each triangle, dropped, is
//! made to run counter-clockwise; then an edge that two of them run along
//! in opposite ways lies inside what the two cover together, and is taken
//! away with its opposite. What is left are the edges around each sheet of
//! triangles: closed loops, far fewer than the triangles, that go round
//! every point as many times as there are triangles over it. The union of
//! what those loops go round at least once is the shadow.
//!
//! Nothing here asks the mesh to be closed or its triangles to be wound
//! alike: a triangle counts whichever way it faces. Edges are matched by
//! where their ends fall on the bed, not by which vertices they join, so
//! the top and the foot of an upright wall match too.
//!
//! # The lattice
//!
//! Every point dropped is moved to the nearest point of a lattice,
//! [`FINE`] to the millimetre, and from there to the union all is in whole
//! numbers and exact: which way a triangle runs, and whether two edges
//! are one.
//!
//! The union needs this. It works on a grid of its own, far finer, and
//! where long edges lie within a million or so of its squares of one
//! another without being the same edge, it takes seconds or does not
//! return. Numbers as they come from a transform are full of such edges:
//! the two ends of a wall that is upright but for rounding, or a part
//! tipped a billionth of a degree from square. On the lattice two edges
//! are the same or they are a square of it apart, which is a hundred
//! thousand million of the union's; and its points fall exactly on the
//! union's grid, so that the union's own rounding is only ever of where
//! edges cross (2026-12-22: of 3,991 meshes tipped all but on edge, 21
//! took over 50 ms or never returned without the lattice, and none with
//! it; three of them are kept in `tests/cases`).

use std::collections::HashMap;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::solver::Solver;
use i_overlay::float::overlay::OverlayOptions;
use i_overlay::float::simplify::SimplifyShape;
use pp_model::{Instance, Mesh, Point};

use crate::{Grid, contains, twice_area};

/// The lattice's squares to a millimetre: one is 15 millionths of a
/// millimetre across. That is about as finely as a mesh's 32-bit numbers
/// place a vertex at a bed's size, and as the nesting engine keeps a point.
const FINE: f64 = 65536.0;

/// A triangle whose shadow is narrower than this many squares has none:
/// it stands on edge. A face seen edge-on drops to a line, its corners
/// each to the lattice point nearest, and what is left of its triangles
/// are slivers a square or so wide, lying one over another.
const NARROW: f64 = 2.0;

/// A point further than this from the origin, in millimetres, is not on
/// any printer: a kilometre.
const FAR: f64 = 1e6;

/// A piece of shadow smaller than this, in square millimetres, is not a
/// piece: a square of it would be a thousandth of a millimetre a side.
/// The union leaves such specks where edges all but touch.
const SPECK: f64 = 1e-6;

/// Points of a boundary nearer one another than this, in millimetres, are
/// one point: two squares, as for [`NARROW`]. Where a corner of one
/// triangle lies within a square of the side of another, the union gives
/// the corner and the two places beside it where the outlines cross: a
/// spike a fraction of a square high, and of nothing.
const SAME: f64 = 2.0 / FINE;

/// A point of the lattice, in squares from the origin.
type Spot = (i64, i64);

/// The lattice point nearest `p`, or none if `p` is no number or too
/// [`FAR`] to be anywhere.
fn spot(p: Point) -> Option<Spot> {
    let squares = |x: f64| (x.abs() <= FAR).then(|| (x * FINE).round() as i64);
    Some((squares(p[0])?, squares(p[1])?))
}

fn point(spot: Spot) -> Point {
    [spot.0 as f64 / FINE, spot.1 as f64 / FINE]
}

/// The outer boundaries of the instance's true shadow in the slicer's
/// world, each a simple polygon running counter-clockwise, holes filled.
/// There is one unless the instance is in pieces seen from above; pieces
/// that meet only at a point are pieces.
///
/// The same instance gives the same boundaries, point for point, every
/// time. One with a vertex that is no number, or further than a kilometre
/// from the origin, gives none.
pub fn boundaries(instance: &Instance, meshes: &[Mesh]) -> Vec<Vec<Point>> {
    // How many more triangles run along an edge from its lesser end to
    // its greater than the other way.
    let mut edges: HashMap<(Spot, Spot), i32> = HashMap::new();
    let mut run = |from: Spot, to: Spot| {
        if from < to {
            *edges.entry((from, to)).or_insert(0) += 1;
        } else if to < from {
            *edges.entry((to, from)).or_insert(0) -= 1;
        }
    };
    for volume in instance.printed() {
        let to_world = volume.transform.then(&instance.transform);
        let mesh = &meshes[volume.mesh];
        let dropped: Vec<Option<Spot>> = mesh
            .vertices
            .iter()
            .map(|v| {
                let p = to_world.apply([f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]);
                spot([p[0], p[1]])
            })
            .collect();
        for t in &mesh.triangles[volume.triangles.clone()] {
            let [Some(a), Some(b), Some(c)] = t.map(|v| dropped[v as usize]) else { return Vec::new() };
            // Twice its area, in squares, is its longest side times its
            // width. The area is exact: no corner is beyond 2^37 squares.
            let across = |p: Spot, q: Spot| ((q.0 - p.0) as i128, (q.1 - p.1) as i128);
            let ((bx, by), (cx, cy)) = (across(a, b), across(a, c));
            let twice = bx * cy - by * cx;
            let longest = [(a, b), (b, c), (c, a)].map(|(p, q)| ((q.0 - p.0) as f64).hypot((q.1 - p.1) as f64)).into_iter().fold(0.0, f64::max);
            if twice.unsigned_abs() as f64 <= NARROW * longest {
                continue;
            }
            let [a, b, c] = if twice > 0 { [a, b, c] } else { [a, c, b] };
            run(a, b);
            run(b, c);
            run(c, a);
        }
    }

    outers(loops(edges))
}

/// The outer boundaries of what the loops go round.
fn outers(loops: Vec<Vec<Point>>) -> Vec<Vec<Point>> {
    if loops.is_empty() {
        return Vec::new();
    }
    // No point has more triangles under it than over: every count is 0
    // or more, and what is gone round at all is shadow. Asked for shapes
    // valid by the OGC's rules, the union gives each outer boundary as a
    // simple polygon: a hole that touches it at a point is still a hole,
    // not a bay, and two lobes that meet at a point are two shapes.
    let shapes: Vec<Vec<Vec<Point>>> = loops.simplify_shape_custom_as::<Grid>(FillRule::NonZero, OverlayOptions::ogc(), Solver::default());
    let mut outers: Vec<Vec<Point>> = shapes
        .into_iter()
        .filter_map(|shape| shape.into_iter().next())
        .map(welded)
        .filter(|outer| outer.len() >= 3 && twice_area(outer).abs() / 2.0 >= SPECK)
        .map(|mut outer| {
            if twice_area(&outer) < 0.0 {
                outer.reverse();
            }
            outer
        })
        .collect();

    // With the holes filled, a piece that lay inside another's hole is
    // covered by it. Pieces do not overlap, so a point well inside one is
    // inside another only if the whole piece is; a point of its boundary
    // would not do, for there it may touch the other.
    outers.sort_by(|a, b| twice_area(b).total_cmp(&twice_area(a)));
    let mut kept: Vec<Vec<Point>> = Vec::new();
    for outer in outers {
        let inside = within(&outer);
        if !kept.iter().any(|around| contains(around, inside)) {
            kept.push(outer);
        }
    }
    kept
}

/// The boundary with each run of points that are the [`SAME`] made one.
fn welded(mut boundary: Vec<Point>) -> Vec<Point> {
    let same = |a: Point, b: Point| (a[0] - b[0]).hypot(a[1] - b[1]) < SAME;
    boundary.dedup_by(|next, kept| same(*next, *kept));
    while boundary.len() > 1 && same(boundary[0], boundary[boundary.len() - 1]) {
        boundary.pop();
    }
    boundary
}

/// A point inside the polygon and off its boundary: midway along the
/// longest stretch of it on a level line between two of its corners'
/// heights.
fn within(polygon: &[Point]) -> Point {
    let mut heights: Vec<f64> = polygon.iter().map(|p| p[1]).collect();
    heights.sort_unstable_by(f64::total_cmp);
    // Between the two heights furthest apart with no corner between them.
    let (below, above) = heights.windows(2).map(|w| (w[0], w[1])).max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0))).unwrap_or((0.0, 0.0));
    let level = below + (above - below) / 2.0;
    let mut crossings: Vec<f64> = (0..polygon.len())
        .filter_map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            ((a[1] > level) != (b[1] > level)).then(|| a[0] + (level - a[1]) * (b[0] - a[0]) / (b[1] - a[1]))
        })
        .collect();
    crossings.sort_unstable_by(f64::total_cmp);
    let (enter, leave) = crossings.chunks_exact(2).map(|pair| (pair[0], pair[1])).max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0))).unwrap_or((polygon[0][0], polygon[0][0]));
    [enter + (leave - enter) / 2.0, level]
}

/// The edges left, each as many times as it is left, joined end to end
/// into closed loops. As many edges leave each point as come to it (they
/// are what is left of whole triangles), so a walk that begins at a point
/// can always go on until it is back there.
fn loops(edges: HashMap<(Spot, Spot), i32>) -> Vec<Vec<Point>> {
    // The ends of the edges that leave each point.
    let mut leaving: HashMap<Spot, Vec<Spot>> = HashMap::new();
    for ((lesser, greater), count) in edges {
        let (from, to) = if count > 0 { (lesser, greater) } else { (greater, lesser) };
        for _ in 0..count.abs() {
            leaving.entry(from).or_default().push(to);
        }
    }
    // In a fixed order, both where the walks begin and which way each
    // goes on from a point with several ways out, so that the same
    // instance gives the same loops: the map above is in a different
    // order every time.
    leaving.values_mut().for_each(|ends| ends.sort_unstable());
    let mut starts: Vec<Spot> = leaving.keys().copied().collect();
    starts.sort_unstable();

    let mut loops = Vec::new();
    for start in starts {
        while let Some(first) = leaving.get_mut(&start).and_then(Vec::pop) {
            let mut around = vec![point(start)];
            let mut at = first;
            while at != start {
                around.push(point(at));
                match leaving.get_mut(&at).and_then(Vec::pop) {
                    Some(next) => at = next,
                    // Not to be met: see above. The loop is left open
                    // rather than the walk never ending.
                    None => break,
                }
            }
            if around.len() >= 3 {
                loops.push(around);
            }
        }
    }
    loops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::area;
    use pp_model::{Transform, Volume, VolumeKind};

    fn instance_of(mesh: &Mesh) -> Instance {
        Instance {
            name: String::new(),
            volumes: vec![Volume { mesh: 0, triangles: 0..mesh.triangles.len(), transform: Transform::IDENTITY, kind: VolumeKind::Part }],
            transform: Transform::IDENTITY,
            printable: true,
            bed: None,
        }
    }

    /// A box from `low` to `high`, twelve triangles, wound outward.
    fn block(low: [f32; 3], high: [f32; 3]) -> Mesh {
        let corner = |i: usize| [if i & 1 == 0 { low[0] } else { high[0] }, if i & 2 == 0 { low[1] } else { high[1] }, if i & 4 == 0 { low[2] } else { high[2] }];
        let faces = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        Mesh { vertices: (0..8).map(corner).collect(), triangles: faces.iter().flat_map(|f| [[f[0], f[1], f[2]], [f[0], f[2], f[3]]]).collect() }
    }

    fn joined(meshes: &[Mesh]) -> Mesh {
        let mut all = Mesh::default();
        for mesh in meshes {
            let base = all.vertices.len() as u32;
            all.vertices.extend(&mesh.vertices);
            all.triangles.extend(mesh.triangles.iter().map(|t| t.map(|v| v + base)));
        }
        all
    }

    #[test]
    fn a_block_casts_a_rectangle() {
        let mesh = block([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let pieces = boundaries(&instance_of(&mesh), std::slice::from_ref(&mesh));
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].len(), 4);
        assert!((area(&pieces[0]) - 600.0).abs() < 1e-6);
        assert!(twice_area(&pieces[0]) > 0.0);
    }

    #[test]
    fn it_is_the_same_wound_inside_out_or_any_which_way() {
        let mut mesh = block([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let right = boundaries(&instance_of(&mesh), std::slice::from_ref(&mesh));
        for (i, t) in mesh.triangles.iter_mut().enumerate() {
            if i % 3 != 0 {
                t.swap(1, 2);
            }
        }
        let muddled = boundaries(&instance_of(&mesh), std::slice::from_ref(&mesh));
        assert_eq!(muddled.len(), 1);
        assert!((area(&muddled[0]) - area(&right[0])).abs() < 1e-6);
    }

    #[test]
    fn an_overhang_counts() {
        // A post with a wider cap: the shadow is the cap's.
        let mesh = joined(&[block([10.0, 10.0, 0.0], [20.0, 20.0, 30.0]), block([0.0, 0.0, 30.0], [30.0, 30.0, 35.0])]);
        let pieces = boundaries(&instance_of(&mesh), std::slice::from_ref(&mesh));
        assert_eq!(pieces.len(), 1);
        assert!((area(&pieces[0]) - 900.0).abs() < 1e-6);
    }

    #[test]
    fn two_blocks_apart_are_two_pieces_and_a_hole_is_filled() {
        let apart = joined(&[block([0.0, 0.0, 0.0], [10.0, 10.0, 5.0]), block([20.0, 0.0, 0.0], [30.0, 10.0, 5.0])]);
        assert_eq!(boundaries(&instance_of(&apart), std::slice::from_ref(&apart)).len(), 2);

        // Four bars round a square hole, and a peg standing in the hole.
        let frame = joined(&[
            block([0.0, 0.0, 0.0], [30.0, 5.0, 5.0]),
            block([0.0, 25.0, 0.0], [30.0, 30.0, 5.0]),
            block([0.0, 5.0, 0.0], [5.0, 25.0, 5.0]),
            block([25.0, 5.0, 0.0], [30.0, 25.0, 5.0]),
            block([12.0, 12.0, 0.0], [18.0, 18.0, 5.0]),
        ]);
        let pieces = boundaries(&instance_of(&frame), std::slice::from_ref(&frame));
        assert_eq!(pieces.len(), 1);
        assert!((area(&pieces[0]) - 900.0).abs() < 1e-6);
    }

    #[test]
    fn a_turned_and_tipped_block_casts_its_shadow_where_it_is() {
        let mesh = block([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let mut instance = instance_of(&mesh);
        // Stood on its end (X up), then moved.
        instance.transform = Transform { linear: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]], translation: [100.0, 50.0, 0.0] };
        let pieces = boundaries(&instance, std::slice::from_ref(&mesh));
        assert_eq!(pieces.len(), 1);
        // 10 (its height, now along -X) by 20.
        assert!((area(&pieces[0]) - 200.0).abs() < 1e-6);
        let xs: Vec<f64> = pieces[0].iter().map(|p| p[0]).collect();
        assert!((xs.iter().cloned().fold(f64::MAX, f64::min) - 90.0).abs() < 1e-6);
        assert!((xs.iter().cloned().fold(f64::MIN, f64::max) - 100.0).abs() < 1e-6);
    }

    /// Triangles lying flat, each on three points of its own.
    fn flat(triangles: &[[[f32; 2]; 3]]) -> Mesh {
        Mesh {
            vertices: triangles.iter().flatten().map(|p| [p[0], p[1], 0.0]).collect(),
            triangles: (0..triangles.len() as u32).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect(),
        }
    }

    fn cast(mesh: &Mesh) -> Vec<Vec<Point>> {
        boundaries(&instance_of(mesh), std::slice::from_ref(mesh))
    }

    /// Each was losing its smaller piece, the point where they touch
    /// having been taken for a point inside the larger (found by review,
    /// 2026-12-22).
    #[test]
    fn pieces_that_touch_at_a_point_are_both_kept() {
        // Corner to corner.
        let corners = cast(&flat(&[[[30.0, 5.0], [40.0, 5.0], [40.0, 35.0]], [[25.0, 0.0], [30.0, 5.0], [30.0, 0.0]]]));
        assert_eq!(corners.len(), 2);
        assert!((corners.iter().map(|p| area(p)).sum::<f64>() - 162.5).abs() < 1e-6);

        // A corner of one against the side of the other.
        let side = cast(&flat(&[[[6.0, 4.0], [5.0, 9.0], [7.0, 4.0]], [[9.0, 9.0], [7.0, 2.0], [7.0, 8.0]]]));
        assert_eq!(side.len(), 2);
        assert!((side.iter().map(|p| area(p)).sum::<f64>() - 8.5).abs() < 1e-6);
    }

    /// The loops used to be walked in whatever order a map gave, and came
    /// out begun at a different point from one call to the next: here, as
    /// one piece or as two (found by review, 2026-12-22).
    #[test]
    fn the_same_triangles_cast_the_same_shadow_every_time() {
        let mesh = flat(&[
            [[0.0, 0.0], [7.0, 7.0], [0.0, 7.0]],
            [[0.0, 7.0], [3.5, 7.0], [0.0, 14.0]],
            [[7.0, 0.0], [14.0, 0.0], [14.0, 7.0]],
            [[7.0, 0.0], [14.0, 7.0], [7.0, 7.0]],
            [[0.0, 0.0], [7.0, 0.0], [7.0, 1.0]],
        ]);
        let first = cast(&mesh);
        assert_eq!(first.len(), 2);
        assert!((first.iter().map(|p| area(p)).sum::<f64>() - 89.25).abs() < 1e-6);
        for _ in 0..100 {
            assert_eq!(cast(&mesh), first);
        }
    }

    #[test]
    fn a_corner_all_but_on_anothers_side_is_one_point_of_the_boundary() {
        // Two triangles of a pair of boxes turned about Z, a corner of one
        // within a square of a side of the other: the union gives nine
        // points, three of them at that corner.
        let loops = [
            [[270.64936112270914, -16.94763543443372], [269.8567859817909, -42.335266384708234], [295.2444169320654, -43.12784152562651]],
            [[270.25307355225, -29.641450909570978], [282.1543139162272, -55.42536847709471], [282.9468890273873, -30.037738480030114]],
        ];
        let mut edges = HashMap::new();
        for [a, b, c] in loops {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let (from, to) = (spot(from).unwrap(), spot(to).unwrap());
                *edges.entry(if from < to { (from, to) } else { (to, from) }).or_insert(0) += if from < to { 1 } else { -1 };
            }
        }
        let pieces = outers(super::loops(edges));
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].len(), 7);
    }

    #[test]
    fn a_hole_that_touches_the_outside_at_a_point_is_filled() {
        // Three triangles round a hole whose corner, at (0, 5), is on the
        // outside of the three together.
        let pieces = cast(&flat(&[
            [[5.0, 0.0], [10.0, 10.0], [5.0, 10.0]],
            [[0.0, 5.0], [10.0, 10.0], [0.0, 10.0]],
            [[0.0, 0.0], [10.0, 5.0], [0.0, 5.0]],
        ]));
        assert_eq!(pieces.len(), 1);
        // 75 of triangles, less what they overlap, and 6.25 of hole.
        assert!((area(&pieces[0]) - (75.0 - 25.0 / 6.0)).abs() < 1e-6, "{}", area(&pieces[0]));
        let mut points = pieces[0].clone();
        points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        assert!(points.windows(2).all(|w| w[0] != w[1]), "the boundary passes through a point twice");
    }

    /// A flat sheet tipped exactly on edge, far from the origin. Rounding
    /// leaves each triangle a sliver a hundred millimetres long and some
    /// 1e-14 wide, one over another; the union took 44 s over these four
    /// before they were taken out as too narrow (found by review,
    /// 2026-12-22).
    #[test]
    fn a_face_seen_edge_on_casts_nothing_and_takes_no_time() {
        let sheet = |points: [[f32; 2]; 3]| points;
        let mesh = flat(&[
            sheet([[0.0, 144.71555], [72.35777, 144.71559], [0.0, 289.4311]]),
            sheet([[144.71555, 144.71555], [289.4311, 198.98387], [289.4311, 217.07332]]),
            sheet([[144.71555, 144.71555], [289.4311, 271.34164], [289.4311, 289.4311]]),
            sheet([[144.71555, 144.71555], [289.4311, 289.4311], [144.71555, 289.4311]]),
        ]);
        let mut instance = instance_of(&mesh);
        instance.transform = Transform {
            linear: [
                [-6.527115410567724e-20, -6.12323051691759e-17, 1.0],
                [0.9999994318657137, -0.0010659588405591157, 0.0],
                [0.0010659588405591157, 0.9999994318657137, 6.123233995736766e-17],
            ],
            translation: [432.30369933621955, 190.40347565264685, 0.0],
        };
        // On a thread of its own, so that a shadow that does not come
        // fails the test and does not hang it.
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(boundaries(&instance, std::slice::from_ref(&mesh))));
        let pieces = receive.recv_timeout(std::time::Duration::from_secs(2)).expect("a shadow within 2 s");
        assert!(pieces.is_empty());
    }

    #[test]
    fn a_vertex_that_is_nowhere_leaves_no_shadow() {
        for nowhere in [1e30, f32::MAX, f32::NAN, f32::INFINITY] {
            let mesh = flat(&[[[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]], [[20.0, 0.0], [nowhere, 0.0], [20.0, 10.0]]]);
            assert!(cast(&mesh).is_empty());
        }
        let mesh = block([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let mut instance = instance_of(&mesh);
        instance.transform.linear[0][0] = 1e160;
        assert!(boundaries(&instance, std::slice::from_ref(&mesh)).is_empty());
    }

    #[test]
    fn nothing_printed_casts_nothing() {
        let mesh = block([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let mut instance = instance_of(&mesh);
        instance.volumes[0].kind = VolumeKind::Modifier;
        assert!(boundaries(&instance, std::slice::from_ref(&mesh)).is_empty());
    }
}
