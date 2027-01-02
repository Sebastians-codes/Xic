//! What a picture is made of, one layer over the other: the picture itself, others laid on it, paint,
//! marks, and what makes something of all that is below it. Pure.

use std::sync::Arc;

use crate::base::{Base, Care};
use crate::draw::Sheet;
use crate::filter::{Filter, Set};
use crate::marks::{Mark, What, corners};
use crate::mask::{Held, Map, Mask, Stroke};
use crate::mix::Blend;
use crate::pixels::Rgb;
use crate::tune::Tune;
use crate::view::{Area, At, View, holds, sides};

/// Another picture that lies on this one. It is turned around its middle.
#[derive(Clone, Debug)]
pub struct Placed {
    pub base: Arc<Base>,
    /// Where it is from, if that has a name.
    pub name: String,
    pub middle: At,
    /// How many times as large as it is.
    pub scale: f32,
    /// How far it is turned to the right.
    pub turn: f32,
    /// Done first.
    pub is_mirrored: bool,
    pub tune: Tune,
    /// Where that is which is seen of it, in its own pixels, if its mask hides all else.
    pub piece: Option<Area>,
}

impl PartialEq for Placed {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.base, &other.base)
            && self.name == other.name
            && (self.middle, self.scale, self.turn) == (other.middle, other.scale, other.turn)
            && (self.is_mirrored, self.tune) == (other.is_mirrored, other.tune)
            && self.piece == other.piece
    }
}

impl Placed {
    pub fn new(base: Arc<Base>, name: String, middle: At) -> Self {
        let (tune, piece) = (Tune::default(), None);
        Self { base, name, middle, scale: 1.0, turn: 0.0, is_mirrored: false, tune, piece }
    }

    /// From a place of its own picture to where that lies.
    pub fn map(&self) -> Map {
        let [w, h] = self.base.size();
        let (sin, cos) = self.turn.sin_cos();
        Map::of(|[x, y]| {
            let x = if self.is_mirrored { w - x } else { x };
            let [x, y] = [(x - w / 2.0) * self.scale, (y - h / 2.0) * self.scale];
            [self.middle[0] + x * cos - y * sin, self.middle[1] + x * sin + y * cos]
        })
    }

    /// Those of what is seen of it, from the first around, and not as it was before it was mirrored.
    pub fn corners(&self) -> [At; 4] {
        self.around(self.piece.unwrap_or(self.base.area()))
    }

    /// The same of all of it.
    pub fn reach(&self) -> [At; 4] {
        self.around(self.base.area())
    }

    fn around(&self, [a, b]: Area) -> [At; 4] {
        let upright = Self { is_mirrored: false, ..self.clone() };
        let w = self.base.size()[0];
        let area = if self.is_mirrored { [[w - b[0], a[1]], [w - a[0], b[1]]] } else { [a, b] };
        corners(area).map(|at| upright.map().at(at))
    }

    /// The middle of what is seen of it.
    pub fn center(&self) -> At {
        let [a, _, b, _] = self.corners();
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
    }

    /// Has no more of it count than lies in an area of the picture below.
    pub fn only(&mut self, area: Area) {
        let Some(back) = self.map().back() else { return };
        let all = corners(area).map(|at| back.at(at));
        let [low, high] = self.piece.unwrap_or(self.base.area());
        let side = |nth: usize, by: fn(f32, f32) -> f32| {
            all[1..].iter().fold(all[0][nth], |so, at| by(so, at[nth]))
        };
        let from = [0, 1].map(|nth| side(nth, f32::min).clamp(low[nth], high[nth]));
        let to = [0, 1].map(|nth| side(nth, f32::max).clamp(low[nth], high[nth]));
        self.piece = (from[0] < to[0] && from[1] < to[1]).then_some([from, to]);
    }

    pub fn holds(&self, at: At) -> bool {
        self.map().back().is_some_and(|back| holds(self.base.area(), back.at(at)))
    }

    /// Lays it down with soft edges, whichever way it is turned.
    pub fn lay(&self, sheet: &mut Sheet<'_>, view: View, care: Care) {
        let Some(back) = self.map().back() else { return };
        let all = self.reach().map(|at| view.shown(at));
        let area = all.iter().fold([all[0]; 2], |[a, b], at| {
            [[a[0].min(at[0]), a[1].min(at[1])], [b[0].max(at[0]), b[1].max(at[1])]]
        });
        let Some([from, to]) = sheet.touched(area, 1.0) else { return };
        let (w, size) = (sheet.w, self.base.size());
        let scale = self.scale * view.scale;
        let is_even = self.turn == 0.0 && !self.is_mirrored;
        if is_even && view.scale < 2.0 {
            // as the picture itself is laid, so that the same is the same
            let at = [0, 1]
                .map(|side| (view.at[side] - self.middle[side]) / self.scale + size[side] / 2.0);
            let care = if scale >= 2.0 { Care::Done } else { care };
            return self.base.lay(sheet, View { scale, at }, care);
        }
        sheet.in_rows(|first, part| {
            for (row, pixels) in part.chunks_exact_mut(w).enumerate() {
                let y = first + row;
                if !(from[1]..to[1]).contains(&y) {
                    continue;
                }
                for (x, pixel) in pixels.iter_mut().enumerate().take(to[0]).skip(from[0]) {
                    let at = back.at(view.place([x as f32 + 0.5, y as f32 + 0.5]));
                    // how far inside its edge, in pixels of the sheet
                    let inside = [0, 1].map(|side| at[side].min(size[side] - at[side]) * scale);
                    let seen = (inside[0].min(inside[1]) + 0.5).clamp(0.0, 1.0);
                    if seen <= 0.0 {
                        continue;
                    }
                    let at = [0, 1].map(|side| at[side].clamp(0.0, size[side] - 0.01));
                    let of = self.base.seen(at, scale, care);
                    let alpha = ((of >> 24) as f32 * seen + 0.5) as u32;
                    *pixel = of & 0x00ff_ffff | alpha << 24;
                }
            }
        });
    }
}

/// Colour without anything in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Plain(Rgb),
    /// From one colour at the first place to another at the second, or to nothing.
    Fade([At; 2], [Rgb; 2], bool),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The picture that was opened.
    Photo,
    Placed(Placed),
    Mark(Mark),
    Paint(Vec<Held<Stroke>>),
    Fill(Fill),
    /// The light of all that is below it.
    Light(Tune),
    /// Something else is made of that.
    Filter(Filter, Set),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// It is known by that wherever it goes.
    pub id: u32,
    /// What somebody called it.
    pub name: Option<String>,
    pub kind: Kind,
    pub is_seen: bool,
    /// How much of it covers, 0 to 100.
    pub much: i16,
    pub blend: Blend,
    pub mask: Option<Held<Mask>>,
}

impl Layer {
    pub fn new(id: u32, kind: Kind) -> Self {
        let (is_seen, much, blend) = (true, 100, Blend::Normal);
        Self { id, name: None, kind, is_seen, much, blend, mask: None }
    }

    /// What it is called where nobody gave it a name.
    pub fn name(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        match &self.kind {
            Kind::Photo => "Picture".into(),
            Kind::Placed(placed) => placed.name.clone(),
            Kind::Paint(_) => "Paint".into(),
            Kind::Fill(Fill::Plain(_)) => "Colour".into(),
            Kind::Fill(Fill::Fade(..)) => "Gradient".into(),
            Kind::Light(_) => "Light".into(),
            Kind::Filter(filter, _) => capital(filter.name()),
            Kind::Mark(mark) => match &mark.what {
                What::Arrow(_) => "Arrow".into(),
                What::Line(_) => "Line".into(),
                What::Box(_) => "Box".into(),
                What::Oval(_) => "Oval".into(),
                What::Pen { is_marker: false, .. } => "Pen".into(),
                What::Pen { .. } => "Marker".into(),
                What::Text { says, .. } => says.lines().next().unwrap_or("Text").to_owned(),
                What::Number(_, nth) => format!("Number {nth}"),
                What::Blur(_) => "Hidden".into(),
                What::Spot(_) => "Spot".into(),
                What::Zoom { .. } => "Lens".into(),
            },
        }
    }

    /// It hides something for good: it has nothing that would let any of that through.
    pub fn hides(&self) -> bool {
        matches!(&self.kind, Kind::Mark(Mark { what: What::Blur(_), .. }))
    }

    /// It makes something of what is below it, and is nothing by itself.
    pub fn is_change(&self) -> bool {
        matches!(
            &self.kind,
            Kind::Light(_) | Kind::Filter(..) | Kind::Mark(Mark { what: What::Spot(_), .. })
        )
    }

    /// It has a light of its own that can be slid.
    pub fn has_light(&self) -> bool {
        matches!(&self.kind, Kind::Photo | Kind::Placed(_) | Kind::Light(_))
    }

    /// It is laid down as it is, without any more to do.
    pub fn is_plain(&self) -> bool {
        self.much == 100 && self.blend == Blend::Normal && self.has_mask().is_none()
    }

    /// The mask that counts.
    pub fn has_mask(&self) -> Option<&Held<Mask>> {
        self.mask.as_ref().filter(|mask| mask.is_on)
    }

    /// Nothing hides all but a piece of it any more.
    pub fn be_whole(&mut self) {
        if let Kind::Placed(placed) = &mut self.kind {
            placed.piece = None;
        }
    }

    /// Goes along with something, its mask too.
    pub fn carry(&mut self, map: &Map) {
        match &mut self.kind {
            Kind::Photo | Kind::Light(_) | Kind::Filter(..) | Kind::Fill(Fill::Plain(_)) => {}
            Kind::Mark(mark) => mark.carry(|at| map.at(at)),
            Kind::Paint(strokes) => {
                strokes.iter_mut().for_each(|stroke| *stroke = Held::new(stroke.carry(map)));
            }
            Kind::Fill(Fill::Fade(ends, ..)) => *ends = ends.map(|at| map.at(at)),
            Kind::Placed(placed) => {
                let (turn, is_mirrored) = map.turns();
                placed.middle = map.at(placed.middle);
                placed.scale *= map.grows();
                // in a mirror it is turned the other way
                let was = if is_mirrored { -placed.turn } else { placed.turn };
                placed.turn = even(was + turn);
                placed.is_mirrored ^= is_mirrored;
            }
        }
        self.carry_mask(map);
    }

    pub fn carry_mask(&mut self, map: &Map) {
        self.mask = self.mask.as_ref().map(|mask| Held::new(mask.carry(map)));
    }

    /// Whether it can be moved by itself.
    pub fn is_free(&self) -> bool {
        matches!(self.kind, Kind::Placed(_) | Kind::Mark(_) | Kind::Paint(_))
            || matches!(self.kind, Kind::Fill(Fill::Fade(..)))
    }

    /// Whether there is anything of it at a place, or `near` it.
    pub fn is_at(&self, at: At, near: f32) -> bool {
        match &self.kind {
            Kind::Placed(placed) => placed.holds(at),
            Kind::Mark(mark) => {
                mark.grip(at, near).is_some()
                    || mark.is_other && holds(mark.area(), at)
                    || matches!(mark.what, What::Text { .. }) && holds(mark.area(), at)
            }
            Kind::Paint(strokes) => strokes.iter().any(|stroke| {
                !stroke.erases
                    && holds(stroke.area(), at)
                    && (stroke.way.len() == 1
                        || stroke.way.windows(2).any(|two| {
                            crate::marks::beside(at, [two[0], two[1]]) <= stroke.wide / 2.0 + near
                        }))
            }),
            _ => false,
        }
    }

    /// The area it lies in, where it has one.
    pub fn area(&self) -> Option<Area> {
        let around = |all: &mut dyn Iterator<Item = Area>| {
            let first = all.next()?;
            Some(all.fold(first, |[a, b], [c, d]| {
                [[a[0].min(c[0]), a[1].min(c[1])], [b[0].max(d[0]), b[1].max(d[1])]]
            }))
        };
        match &self.kind {
            Kind::Placed(placed) => around(&mut placed.corners().into_iter().map(|at| [at; 2])),
            Kind::Mark(mark) => Some(mark.area()),
            Kind::Paint(strokes) => around(
                &mut strokes.iter().filter(|stroke| !stroke.erases).map(|stroke| stroke.area()),
            ),
            _ => None,
        }
    }
}

/// Between half a turn to the left and one to the right, and none where it is hardly any.
pub fn even(turn: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let turn = (turn + PI).rem_euclid(TAU) - PI;
    if turn.abs() < 1e-4 { 0.0 } else { turn }
}

pub fn capital(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + letters.as_str()
    })
}

/// How large something is that is laid on a picture `all` that large: as it is, or so that there is
/// room around it.
pub fn fitting(of: At, all: Area) -> f32 {
    let room = sides(all).map(|side| side * 0.8);
    (room[0] / of[0]).min(room[1] / of[1]).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::tests::striped;
    use crate::pixels::Pixels;
    use crate::shape::{Shape, Turn};

    fn placed() -> Placed {
        Placed::new(Arc::new(striped(40, 20)), "x".into(), [50.0, 30.0])
    }

    fn laid(placed: &Placed) -> Pixels {
        let mut out = Pixels::clear(100, 60);
        placed.lay(&mut Sheet { w: 100, h: 60, of: &mut out.of }, View::PLAIN, Care::Done);
        out
    }

    #[test]
    fn a_picture_lies_on_another_as_it_is() {
        let of = laid(&placed());
        let from = striped(40, 20);
        let at = |x: usize, y: usize| of.of[y * 100 + x];
        assert_eq!((at(30, 20), at(69, 39)), (from.pixel([0.5; 2]), from.pixel([39.5, 19.5])));
        assert_eq!((at(29, 20), at(30, 19), at(70, 39)), (0, 0, 0));
        let turned = Placed { turn: std::f32::consts::FRAC_PI_2, ..placed() };
        let of = laid(&turned);
        let at = |x: usize, y: usize| of.of[y * 100 + x];
        assert!(at(41, 11) >> 24 > 250 && at(59, 48) >> 24 > 250 && at(31, 30) == 0);
        assert_eq!(at(58, 12), from.pixel([2.5, 1.5]), "its first corner is at the right");
        assert!(turned.holds([45.0, 12.0]) && !turned.holds([32.0, 30.0]));
    }

    #[test]
    fn a_piece_of_it_has_corners_of_its_own() {
        let mut of = placed();
        of.only([[35.0, 25.0], [45.0, 30.0]]);
        assert_eq!(of.piece, Some([[5.0, 5.0], [15.0, 10.0]]));
        assert_eq!(of.corners()[0], [35.0, 25.0]);
        assert_eq!((of.center(), of.reach()[0]), ([40.0, 27.5], [30.0, 20.0]));
        // in a mirror it is at the other side, and its first corner is still the first
        of.is_mirrored = true;
        assert_eq!((of.corners()[0], of.corners()[2]), ([55.0, 25.0], [65.0, 30.0]));
        // no more than there is
        let mut of = placed();
        of.only([[0.0, 0.0], [40.0, 90.0]]);
        assert_eq!(of.piece, Some([[0.0, 0.0], [10.0, 20.0]]));
    }

    #[test]
    fn it_goes_along_as_the_picture_below_is_turned() {
        let of = [100.0, 60.0];
        for turn in [Turn::Left, Turn::Right, Turn::Mirror, Turn::Flip] {
            let (was, now) = (Shape::default(), Shape::default().turned(turn));
            let to = |at: At| now.place(of, was.source(of, at));
            let mut layer = Layer::new(1, Kind::Placed(Placed { turn: 0.3, ..placed() }));
            let Kind::Placed(before) = layer.kind.clone() else { panic!() };
            layer.carry(&Map::of(to));
            let Kind::Placed(after) = &layer.kind else { panic!() };
            for at in [[0.0, 0.0], [40.0, 0.0], [7.0, 19.0]] {
                let [a, b] = [to(before.map().at(at)), after.map().at(at)];
                let far = (a[0] - b[0]).hypot(a[1] - b[1]);
                assert!(far < 0.01, "{turn:?}: {a:?} {b:?}");
            }
        }
    }
}
