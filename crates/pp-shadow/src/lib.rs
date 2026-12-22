//! A part's shadow (`docs/design.md` section 5): the outline of an instance
//! as it lies on the bed, seen from above.
//!
//! [`shadow`] drops every triangle of the instance's printed volumes onto
//! the XY plane and unions them ([`boundaries`]), fills the holes, joins
//! what is in several pieces by its convex hull, and reduces the outline to
//! fewer points without ever cutting inside it ([`simplify`]).

mod hull;
mod project;
mod simplify;

use pp_model::{Instance, Mesh, Point};

pub use hull::convex_hull;
pub use project::boundaries;
pub use simplify::simplify;

/// The whole numbers the union works in: 64 bits, which make its grid's
/// squares some 1e-17 mm across on a bed, a hundred thousand million to
/// one of the lattice the points are put on before it sees them (see
/// [`boundaries`]). The union rounds where edges cross to its grid, and
/// on one that much finer than the lattice its rounding moves nothing far
/// enough to matter.
///
/// Before there was a lattice the choice was all that kept the union
/// working: on its usual 32-bit grid it spent 13 s on the 2,500 edges
/// round the paper slicer's body, against 2 ms on this (2026-12-22). With
/// the lattice it does that body as quickly on either.
pub(crate) type Grid = i64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// How far the outline may lie outside the true shadow, in
    /// millimetres, for the sake of fewer points. It never lies inside.
    pub tolerance_mm: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    /// The outline in the slicer's world, counter-clockwise; the last point
    /// joins the first.
    pub outline: Vec<Point>,
    /// How many separate pieces the true shadow is in. More than one, and
    /// the outline is the convex hull of them all.
    pub pieces: usize,
    /// The points of the true shadow's outer boundaries, before any were
    /// taken away.
    pub exact_points: usize,
}

/// An instance's shadow, or `None` when nothing of it is printed, it has
/// no area seen from above, or a vertex of it is nowhere (see
/// [`boundaries`]).
pub fn shadow(instance: &Instance, meshes: &[Mesh], options: &Options) -> Option<Shadow> {
    let pieces = boundaries(instance, meshes);
    let exact_points = pieces.iter().map(Vec::len).sum();
    let outline = match pieces.len() {
        0 => return None,
        1 => simplify(&pieces[0], options.tolerance_mm),
        // A hull has no more points than what it is around, and none of
        // them can be taken away without cutting inside it.
        _ => hull::convex_hull(pieces.iter().flatten().copied()),
    };
    Some(Shadow { outline, pieces: pieces.len(), exact_points })
}

/// Twice a polygon's area, positive when it runs counter-clockwise.
pub(crate) fn twice_area(points: &[Point]) -> f64 {
    (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// A polygon's area.
pub fn area(points: &[Point]) -> f64 {
    twice_area(points).abs() / 2.0
}

/// Whether `p` is inside the polygon. A point on its boundary may be
/// found either: ask only of points known to be off it.
pub fn contains(polygon: &[Point], p: Point) -> bool {
    let mut inside = false;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            inside = !inside;
        }
    }
    inside
}
