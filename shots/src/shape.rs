//! How a picture lies: mirrored, turned by quarters, leaned a little to set a horizon straight, and seen
//! from another side so that what stands upright does. Pure.

use crate::mask::Map;
use crate::view::{Area, At, ordered};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    /// Done first.
    pub is_mirrored: bool,
    /// How many quarters it is turned to the right, 0 to 3.
    pub quarters: u8,
    /// Tenths of a degree to the right.
    pub lean: i16,
    /// How far it is seen from another side: how much larger it is at its right, and at its top.
    pub tilts: [i16; 2],
}

/// How much smaller it is at its end than in its middle at most.
const STEEP: f32 = 0.45;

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
    /// And is seen no more from the side than that.
    pub const FAR: i16 = 100;

    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    pub fn turned(self, turn: Turn) -> Self {
        let Self { is_mirrored, quarters, lean, tilts: [right, top] } = self;
        let by = |more: u8| (quarters + more) % 4;
        match turn {
            Turn::Left => Self { quarters: by(3), tilts: [-top, right], ..self },
            Turn::Right => Self { quarters: by(1), tilts: [top, -right], ..self },
            // seen in a mirror all that was turned is turned the other way
            Turn::Mirror => Self {
                is_mirrored: !is_mirrored,
                quarters: (4 - quarters) % 4,
                lean: -lean,
                tilts: [-right, top],
            },
            Turn::Flip => self.turned(Turn::Mirror).turned(Turn::Left).turned(Turn::Left),
        }
    }

    /// Each pixel of it is one of the picture's.
    pub fn is_even(&self) -> bool {
        self.lean == 0 && !self.is_tilted()
    }

    /// It is seen from another side.
    pub fn is_tilted(&self) -> bool {
        self.tilts != [0, 0]
    }

    fn sides(&self, [w, h]: At) -> At {
        if self.quarters % 2 == 1 { [h, w] } else { [w, h] }
    }

    fn angle(&self) -> f32 {
        (f32::from(self.lean) / 10.0).to_radians()
    }

    /// How much smaller all gets at the end of a picture with those sides.
    fn tilt(&self, sides: At) -> Map {
        // what gets larger is at the right, or at the top
        let by = |nth: usize| f32::from(self.tilts[nth]) / f32::from(Self::FAR) * STEEP;
        let [x, y] = [0, 1].map(|nth| by(nth) / (sides[nth] / 2.0));
        Map::tilted([-x, y])
    }

    /// How large a picture `of` that size is then, without an empty corner. One that only leans is as
    /// wide for its height as before.
    pub fn size(&self, of: At) -> At {
        self.piece(of).0
    }

    /// How large it is, and where the middle of that lies when it is tilted and not yet leaned.
    fn piece(&self, of: At) -> (At, At) {
        let [w, h] = self.sides(of);
        if self.is_even() {
            return ([w, h], [0.0; 2]);
        }
        let (sin, cos) = self.angle().abs().sin_cos();
        if !self.is_tilted() {
            let part = (w / (w * cos + h * sin)).min(h / (w * sin + h * cos));
            return ([w, h].map(|side| (side * part).floor().max(1.0)), [0.0; 2]);
        }
        let tilt = self.tilt([w, h]);
        let [a, b] = largest_in(corners([w, h]).map(|at| tilt.at(at)));
        let middle = [0, 1].map(|nth| f32::midpoint(a[nth], b[nth]));
        let sides = [0, 1].map(|nth| b[nth] - a[nth]);
        let mut part = 1.0;
        if self.lean != 0 {
            // all four corners of it have to be in the picture, and then all between them is
            let leaned = Map::around([0.0; 2], -self.angle(), 1.0);
            let back = leaned.then(&Map::shift(middle)).then(&self.untilt([w, h]));
            let holds = |part: f32| {
                corners(sides.map(|side| side * part)).into_iter().all(|at| {
                    let at = back.at(at);
                    at[0].abs() <= w / 2.0 && at[1].abs() <= h / 2.0
                })
            };
            let (mut least, mut most) = (0.0, 1.5);
            for _ in 0..24 {
                let middle = (least + most) / 2.0;
                if holds(middle) { least = middle } else { most = middle }
            }
            part = least;
        }
        (sides.map(|side| (side * part).floor().max(1.0)), middle)
    }

    fn untilt(&self, sides: At) -> Map {
        self.tilt(sides).back().unwrap_or(Map::SAME)
    }

    /// Where the places of a picture `of` that size are then, and the way back.
    pub fn lies(&self, of: At) -> Lies {
        let ((all, middle), turned) = (self.piece(of), self.sides(of));
        let mirrored = Map::of(|[x, y]| [if self.is_mirrored { of[0] - x } else { x }, y]);
        let quarters = Map::of(|[x, y]| match self.quarters {
            0 => [x, y],
            1 => [of[1] - y, x],
            2 => [of[0] - x, of[1] - y],
            _ => [y, of[0] - x],
        });
        let to = mirrored
            .then(&quarters)
            .then(&Map::shift(turned.map(|side| -side / 2.0)))
            .then(&self.tilt(turned))
            .then(&Map::shift(middle.map(|at| -at)))
            .then(&Map::around([0.0; 2], self.angle(), 1.0))
            .then(&Map::shift(all.map(|side| side / 2.0)));
        Lies { to, back: to.back().unwrap_or(Map::SAME) }
    }
}

/// Where each place of a picture lies now, and from where it is.
#[derive(Clone, Copy, Debug)]
pub struct Lies {
    pub to: Map,
    pub back: Map,
}

/// The corners of what has those sides and its middle at nought, one after the other.
fn corners(sides: At) -> [At; 4] {
    let [x, y] = sides.map(|side| side / 2.0);
    [[-x, -y], [x, -y], [x, y], [-x, y]]
}

/// The largest area that stands upright between four corners, with nought somewhere between its top
/// and its foot.
fn largest_in(corners: [At; 4]) -> Area {
    let corners = corners.map(|at| at.map(f64::from));
    // from where to where it goes at a height
    let row = |y: f64| {
        let mut ends = [f64::INFINITY, f64::NEG_INFINITY];
        for (nth, a) in corners.iter().enumerate() {
            let b = corners[(nth + 1) % 4];
            if (a[1] - y) * (b[1] - y) <= 0.0 && a[1] != b[1] {
                let x = a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]);
                ends = [ends[0].min(x), ends[1].max(x)];
            }
        }
        ends
    };
    let between = |top: f64, foot: f64| {
        let (a, b) = (row(top), row(foot));
        [a[0].max(b[0]), a[1].min(b[1])]
    };
    let much = |top: f64, foot: f64| {
        let [a, b] = between(top, foot);
        // where there is no room at all, more is nearer to having some
        if b <= a { b - a } else { (b - a) * (foot - top) }
    };
    let highest = corners.iter().map(|at| at[1]).fold(f64::INFINITY, f64::min);
    let lowest = corners.iter().map(|at| at[1]).fold(f64::NEG_INFINITY, f64::max);
    let foot = |top: f64| best([0.0, lowest], |foot| much(top, foot));
    let top = best([highest, 0.0], |top| much(top, foot(top)));
    let foot = foot(top);
    let [left, right] = between(top, foot);
    [[left, top], [right, foot]].map(|at| at.map(|at| at as f32))
}

/// Where the most is between two ends, with less the farther one goes from there.
fn best([mut a, mut b]: [f64; 2], much: impl Fn(f64) -> f64) -> f64 {
    const GOLD: f64 = 0.618_033_988_749_895;
    let mut at = [b - (b - a) * GOLD, a + (b - a) * GOLD];
    let mut has = at.map(&much);
    for _ in 0..36 {
        if has[0] < has[1] {
            a = at[0];
            (at[0], has[0]) = (at[1], has[1]);
            at[1] = a + (b - a) * GOLD;
            has[1] = much(at[1]);
        } else {
            b = at[1];
            (at[1], has[1]) = (at[0], has[0]);
            at[0] = b - (b - a) * GOLD;
            has[0] = much(at[0]);
        }
    }
    // an end itself is never come to
    [a, b, (a + b) / 2.0].into_iter().max_by(|a, b| much(*a).total_cmp(&much(*b))).unwrap_or(a)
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
        assert!(near(shape.lies(OF).to.at([0.0, 200.0]), [0.0, 0.0]), "its foot on the left");
        assert!(near(shape.lies(OF).to.at([0.0, 0.0]), [200.0, 0.0]));
        assert_eq!(shape.turned(Turn::Left), Shape::default());
        let mirror = Shape::default().turned(Turn::Mirror);
        assert!(near(mirror.lies(OF).to.at([10.0, 20.0]), [390.0, 20.0]));
        let flip = Shape::default().turned(Turn::Flip);
        assert!(near(flip.lies(OF).to.at([10.0, 20.0]), [10.0, 180.0]));
    }

    #[test]
    fn every_way_of_lying_leads_back() {
        let ways = [Turn::Left, Turn::Mirror, Turn::Right, Turn::Flip, Turn::Left, Turn::Mirror];
        let mut shape = Shape { lean: 73, tilts: [30, -60], ..Shape::default() };
        for way in ways {
            let before = shape;
            shape = shape.turned(way);
            let at = [37.0, 111.0];
            assert!(near(shape.lies(OF).back.at(shape.lies(OF).to.at(at)), at), "{shape:?}");
            // what was in the middle stays there, whichever way it is turned
            let middle = before.size(OF).map(|side| side / 2.0);
            let now = shape.lies(OF).to.at(before.lies(OF).back.at(middle));
            assert!(near(now, shape.size(OF).map(|side| side / 2.0)));
        }
    }

    #[test]
    fn what_falls_back_is_set_upright() {
        // a wall that gets narrower to its top, as one sees it from below
        let wall = [[120.0, 10.0], [280.0, 10.0], [340.0, 190.0], [60.0, 190.0]];
        let slope = |shape: &Shape| {
            let lies = shape.lies(OF);
            let [a, b, c, d] = wall.map(|at| lies.to.at(at));
            [d[0] - a[0], b[0] - c[0]]
        };
        assert_eq!(slope(&Shape::default()), [-60.0, -60.0]);
        let by = (0..=Shape::FAR)
            .find(|top| slope(&Shape { tilts: [0, *top], ..Shape::default() })[0] > 0.0);
        let shape = Shape { tilts: [0, by.unwrap()], ..Shape::default() };
        assert!(slope(&shape).iter().all(|off| off.abs() < 2.0), "{shape:?} {:?}", slope(&shape));
        // on its side it is the same wall
        let turned = shape.turned(Turn::Right);
        let [a, _, _, d] = wall.map(|at| turned.lies(OF).to.at(at));
        assert!((a[1] - d[1]).abs() < 2.0, "{turned:?}");
    }

    #[test]
    fn of_one_that_is_tilted_the_largest_piece_is_kept() {
        let shape = Shape { tilts: [0, 70], ..Shape::default() };
        let of = [1600.0, 1200.0];
        let lies = shape.lies(of);
        // its middle at the top is still there, and its foot from side to side
        let top = lies.to.at([800.0, 0.0]);
        assert!((top[0] - shape.size(of)[0] / 2.0).abs() < 1.0 && top[1].abs() < 1.0, "{top:?}");
        let foot = [[0.0, 1200.0], [1600.0, 1200.0]].map(|at| lies.to.at(at));
        assert!(foot[0][0].abs() < 2.0 && (foot[1][0] - shape.size(of)[0]).abs() < 2.0, "{foot:?}");
        // and nothing jumps as it is tilted or leaned
        let mut was = Shape::default();
        for (lean, top) in (1..=100).map(|top| (0, top)).chain((1..90).map(|lean| (lean, 100))) {
            let now = Shape { lean, tilts: [0, top], ..Shape::default() };
            let moved = [0, 1].map(|nth| (now.size(of)[nth] - was.size(of)[nth]).abs());
            assert!(moved.iter().all(|by| *by < 20.0), "{now:?}: {moved:?}");
            was = now;
        }
    }

    #[test]
    fn one_that_leans_has_no_empty_corner() {
        for lean in [-450i16, -120, -5, 5, 30, 300, 450] {
            for quarters in 0..4 {
                let tilts = [lean / 5, 90 - lean.abs() / 5];
                let shape = Shape { lean, quarters, is_mirrored: lean > 0, tilts };
                let [w, h] = shape.size(OF);
                for corner in [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]] {
                    let [x, y] = shape.lies(OF).back.at(corner);
                    let is_in = (-0.01..=400.01).contains(&x) && (-0.01..=200.01).contains(&y);
                    assert!(is_in, "{lean} {quarters}: {x} {y}");
                }
            }
        }
    }
}
