//! A 3MF transform, and the arithmetic the project needs of it.

/// Moves a point as 3MF does: `p' = p · linear + translation`, the point a
/// row vector. A file writes it as twelve numbers, the three rows of
/// `linear` and then `translation`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub linear: [[f64; 3]; 3],
    pub translation: [f64; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        linear: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [0.0; 3],
    };

    /// A turn about Z by `degrees`, counter-clockwise seen from above.
    pub fn about_z(degrees: f64) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        Self {
            linear: [[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]],
            translation: [0.0; 3],
        }
    }

    pub fn moved(by: [f64; 3]) -> Self {
        Self {
            translation: by,
            ..Self::IDENTITY
        }
    }

    pub fn apply(&self, p: [f64; 3]) -> [f64; 3] {
        let l = &self.linear;
        let t = &self.translation;
        [
            p[0] * l[0][0] + p[1] * l[1][0] + p[2] * l[2][0] + t[0],
            p[0] * l[0][1] + p[1] * l[1][1] + p[2] * l[2][1] + t[1],
            p[0] * l[0][2] + p[1] * l[1][2] + p[2] * l[2][2] + t[2],
        ]
    }

    /// This transform, then `next`: a component's, then its object's item's.
    pub fn then(&self, next: &Self) -> Self {
        Self {
            linear: product(&self.linear, &next.linear),
            translation: next.apply(self.translation),
        }
    }

    /// The linear part's inverse, unless it flattens space.
    pub fn linear_inverse(&self) -> Option<[[f64; 3]; 3]> {
        let m = &self.linear;
        let cofactor = |r: usize, c: usize| {
            let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
            let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det = m[0][0] * cofactor(0, 0) + m[0][1] * cofactor(0, 1) + m[0][2] * cofactor(0, 2);
        if det.abs() < 1e-12 {
            return None;
        }
        let mut inverse = [[0.0; 3]; 3];
        for (r, row) in inverse.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = cofactor(c, r) / det;
            }
        }
        Some(inverse)
    }

    /// The turn about Z, in degrees, that takes what this transform does to
    /// a shape onto what `other` does to it, a move aside: `None` when the
    /// two differ by more than a turn about Z and a move (one lies the
    /// shape flat and the other stands it up, or they scale it differently).
    pub fn turn_to(&self, other: &Self) -> Option<f64> {
        let between = product(&self.linear_inverse()?, &other.linear);
        let (c, s) = (between[0][0], between[0][1]);
        let turn = Self::about_z(s.atan2(c).to_degrees());
        let same = (0..3).all(|r| (0..3).all(|col| (between[r][col] - turn.linear[r][col]).abs() < TOLERANCE));
        same.then(|| s.atan2(c).to_degrees())
    }

    pub fn near(&self, other: &Self) -> bool {
        let linear = (0..3).all(|r| (0..3).all(|c| (self.linear[r][c] - other.linear[r][c]).abs() < TOLERANCE));
        let moved = (0..3).all(|i| (self.translation[i] - other.translation[i]).abs() < TOLERANCE);
        linear && moved
    }
}

/// How far two numbers of a transform may differ and still be the same. The
/// slicers write nine significant digits.
const TOLERANCE: f64 = 1e-6;

fn product(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
    }

    #[test]
    fn a_quarter_turn_takes_x_to_y() {
        assert!(close(Transform::about_z(90.0).apply([1.0, 0.0, 5.0]), [0.0, 1.0, 5.0]));
    }

    #[test]
    fn then_applies_the_first_first() {
        let turn = Transform::about_z(90.0);
        let moved = Transform::moved([10.0, 0.0, 0.0]);
        // Turned, then moved: (1,0) -> (0,1) -> (10,1).
        assert!(close(turn.then(&moved).apply([1.0, 0.0, 0.0]), [10.0, 1.0, 0.0]));
        // Moved, then turned: (1,0) -> (11,0) -> (0,11).
        assert!(close(moved.then(&turn).apply([1.0, 0.0, 0.0]), [0.0, 11.0, 0.0]));
    }

    #[test]
    fn a_turn_about_z_and_a_move_is_found() {
        let placed = Transform::about_z(30.0).then(&Transform::moved([5.0, 6.0, 2.0]));
        let again = Transform::about_z(75.0).then(&Transform::moved([-40.0, 9.0, 2.0]));
        let turn = placed.turn_to(&again).expect("a turn about Z");
        assert!((turn - 45.0).abs() < 1e-9);
    }

    #[test]
    fn standing_up_is_not_a_turn_about_z() {
        // X to Z: the shape tipped onto its end.
        let tipped = Transform {
            linear: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            translation: [0.0; 3],
        };
        assert_eq!(Transform::IDENTITY.turn_to(&tipped), None);
    }

    #[test]
    fn a_different_size_is_not_a_turn() {
        let twice = Transform {
            linear: [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]],
            translation: [0.0; 3],
        };
        assert_eq!(Transform::IDENTITY.turn_to(&twice), None);
    }

    #[test]
    fn the_inverse_undoes() {
        let t = Transform::about_z(33.0);
        let inverse = t.linear_inverse().unwrap();
        let back = product(&t.linear, &inverse);
        assert!(Transform { linear: back, translation: [0.0; 3] }.near(&Transform::IDENTITY));
    }
}
