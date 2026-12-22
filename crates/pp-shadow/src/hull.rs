//! The convex hull of some points.

use pp_model::Point;

fn cross(o: Point, a: Point, b: Point) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// The hull, counter-clockwise, without points that lie along its edges.
pub(crate) fn convex_hull(points: impl IntoIterator<Item = Point>) -> Vec<Point> {
    let mut points: Vec<Point> = points.into_iter().collect();
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let mut hull: Vec<Point> = Vec::with_capacity(points.len() + 1);
    // The lower chain, left to right, then the upper, right to left.
    for chain in [points.iter().collect::<Vec<_>>(), points.iter().rev().collect()] {
        let start = hull.len();
        for &p in chain {
            while hull.len() >= start + 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
                hull.pop();
            }
            hull.push(p);
        }
        // The chain's last point begins the next.
        hull.pop();
    }
    hull
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hull_goes_round_the_outside() {
        let hull = convex_hull([[0.0, 0.0], [4.0, 0.0], [2.0, 0.0], [4.0, 4.0], [2.0, 2.0], [0.0, 4.0], [1.0, 3.0]]);
        assert_eq!(hull, vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]);
    }
}
