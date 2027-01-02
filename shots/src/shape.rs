//! How a picture lies: mirrored, turned by quarters, and leaned a little to set a horizon straight.
//! Pure.

use crate::view::{Area, At, ordered};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    /// Done first.
    pub is_mirrored: bool,
    /// How many quarters it is turned to the right, 0 to 3.
    pub quarters: u8,
    /// Tenths of a degree to the right.
    pub lean: i16,
}

/// What can be done with a picture as it lies now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Left,
    Right,
    /// Left and right change places.
    Mirror,
    /// Above and below do.
    Flip,
}

impl Shape {
    /// It leans no further than that, to either side.
    pub const MOST: i16 = 450;

    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    pub fn turned(self, turn: Turn) -> Self {
        let Self { is_mirrored, quarters, lean } = self;
        let by = |more: u8| (quarters + more) % 4;
        match turn {
            Turn::Left => Self { quarters: by(3), ..self },
            Turn::Right => Self { quarters: by(1), ..self },
            // seen in a mirror all that was turned is turned the other way
            Turn::Mirror => {
                Self { is_mirrored: !is_mirrored, quarters: (4 - quarters) % 4, lean: -lean }
            }
            Turn::Flip => self.turned(Turn::Mirror).turned(Turn::Left).turned(Turn::Left),
        }
    }

    fn sides(&self, [w, h]: At) -> At {
        if self.quarters % 2 == 1 { [h, w] } else { [w, h] }
    }

    fn angle(&self) -> f32 {
        (f32::from(self.lean) / 10.0).to_radians()
    }

    /// How large a picture `of` that size is then. One that leans is as large as it can be without
    /// an empty corner, and as wide for its height as before.
    pub fn size(&self, of: At) -> At {
        let [w, h] = self.sides(of);
        if self.lean == 0 {
            return [w, h];
        }
        let (sin, cos) = self.angle().abs().sin_cos();
        let part = (w / (w * cos + h * sin)).min(h / (w * sin + h * cos));
        [w, h].map(|side| (side * part).floor().max(1.0))
    }

    /// Where in the picture a place is that lies at `at` now.
    pub fn source(&self, of: At, at: At) -> At {
        let (all, turned) = (self.size(of), self.sides(of));
        let by = [0, 1].map(|side| at[side] - all[side] / 2.0);
        let (sin, cos) = self.angle().sin_cos();
        let [x, y] = [
            by[0] * cos + by[1] * sin + turned[0] / 2.0,
            by[1] * cos - by[0] * sin + turned[1] / 2.0,
        ];
        let [x, y] = match self.quarters {
            0 => [x, y],
            1 => [y, of[1] - x],
            2 => [of[0] - x, of[1] - y],
            _ => [of[0] - y, x],
        };
        if self.is_mirrored { [of[0] - x, y] } else { [x, y] }
    }

    /// Where a place of the picture lies now.
    pub fn place(&self, of: At, [x, y]: At) -> At {
        let x = if self.is_mirrored { of[0] - x } else { x };
        let [x, y] = match self.quarters {
            0 => [x, y],
            1 => [of[1] - y, x],
            2 => [of[0] - x, of[1] - y],
            _ => [y, of[0] - x],
        };
        let (all, turned) = (self.size(of), self.sides(of));
        let by = [x - turned[0] / 2.0, y - turned[1] / 2.0];
        let (sin, cos) = self.angle().sin_cos();
        [by[0] * cos - by[1] * sin + all[0] / 2.0, by[0] * sin + by[1] * cos + all[1] / 2.0]
    }
}

/// The smallest area with all four corners of another where `to` puts them.
pub fn around(area: Area, to: impl Fn(At) -> At) -> Area {
    let [a, b] = ordered(area);
    let first = to(a);
    [[b[0], a[1]], b, [a[0], b[1]]].into_iter().map(to).fold([first; 2], |[a, b], at| {
        [[a[0].min(at[0]), a[1].min(at[1])], [b[0].max(at[0]), b[1].max(at[1])]]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OF: At = [400.0, 200.0];

    fn near(a: At, b: At) -> bool {
        (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
    }

    #[test]
    fn a_quarter_to_the_right_has_the_left_side_at_the_top() {
        let shape = Shape::default().turned(Turn::Right);
        assert_eq!(shape.size(OF), [200.0, 400.0]);
        assert!(near(shape.place(OF, [0.0, 200.0]), [0.0, 0.0]), "its foot on the left");
        assert!(near(shape.place(OF, [0.0, 0.0]), [200.0, 0.0]));
        assert_eq!(shape.turned(Turn::Left), Shape::default());
        let mirror = Shape::default().turned(Turn::Mirror);
        assert!(near(mirror.place(OF, [10.0, 20.0]), [390.0, 20.0]));
        let flip = Shape::default().turned(Turn::Flip);
        assert!(near(flip.place(OF, [10.0, 20.0]), [10.0, 180.0]));
    }

    #[test]
    fn every_way_of_lying_leads_back() {
        let ways = [Turn::Left, Turn::Mirror, Turn::Right, Turn::Flip, Turn::Left, Turn::Mirror];
        let mut shape = Shape { lean: 73, ..Shape::default() };
        for way in ways {
            let before = shape;
            shape = shape.turned(way);
            let at = [37.0, 111.0];
            assert!(near(shape.source(OF, shape.place(OF, at)), at), "{shape:?}");
            // what was in the middle stays there, whichever way it is turned
            let middle = before.size(OF).map(|side| side / 2.0);
            let now = shape.place(OF, before.source(OF, middle));
            assert!(near(now, shape.size(OF).map(|side| side / 2.0)));
        }
    }

    #[test]
    fn one_that_leans_has_no_empty_corner() {
        for lean in [-450, -120, -5, 5, 30, 300, 450] {
            for quarters in 0..4 {
                let shape = Shape { lean, quarters, is_mirrored: lean > 0 };
                let [w, h] = shape.size(OF);
                for corner in [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]] {
                    let [x, y] = shape.source(OF, corner);
                    let is_in = (-0.01..=400.01).contains(&x) && (-0.01..=200.01).contains(&y);
                    assert!(is_in, "{lean} {quarters}: {x} {y}");
                }
            }
        }
    }
}
