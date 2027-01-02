//! What of a layer is seen, and what is chosen of a picture: pieces that show or hide, one laid over
//! the other. They are kept as they were drawn and not as pixels, so that they are as sharp at any
//! size. Pure.

use std::fmt;
use std::ops::{Deref, Range};
use std::sync::Arc;

use crate::draw::{from_box, from_oval, in_rows, smooth_by};
use crate::pixels::Rgb;
use crate::view::{Area, At, View, ordered};

/// Something that is the same wherever it is held: telling that takes no time, however much it is.
pub struct Held<T>(Arc<T>);

impl<T> Held<T> {
    pub fn new(of: T) -> Self {
        Self(Arc::new(of))
    }
}

impl<T> Clone for Held<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Deref for Held<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> PartialEq for Held<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> fmt::Debug for Held<T> {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(to, "Held({:p})", Arc::as_ptr(&self.0))
    }
}

/// Where each place goes as something is moved, turned, mirrored or made larger, or seen from another
/// side: what is straight stays so.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map([[f64; 3]; 3]);

/// What comes of one after the other.
fn times(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    a.map(|row| [0, 1, 2].map(|column| (0..3).map(|nth| row[nth] * b[nth][column]).sum()))
}

impl Map {
    pub const SAME: Map = Map([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    /// As numbers, to be written somewhere.
    pub fn parts(&self) -> [[f32; 3]; 3] {
        self.0.map(|row| row.map(|part| part as f32))
    }

    pub fn of_parts(parts: [[f32; 3]; 3]) -> Self {
        Self(parts.map(|row| row.map(f64::from)))
    }

    /// Of anything that keeps what is alike far from each other so.
    pub fn of(to: impl Fn(At) -> At) -> Self {
        // from places far apart, so that little is lost
        const FAR: f32 = 1024.0;
        let [o, x, y] = [[0.0; 2], [FAR, 0.0], [0.0, FAR]].map(|at| to(at).map(f64::from));
        let far = f64::from(FAR);
        let row = |side: usize| [(x[side] - o[side]) / far, (y[side] - o[side]) / far, o[side]];
        Self([row(0), row(1), [0.0, 0.0, 1.0]])
    }

    pub fn shift(by: At) -> Self {
        let [x, y] = by.map(f64::from);
        Self([[1.0, 0.0, x], [0.0, 1.0, y], [0.0, 0.0, 1.0]])
    }

    /// Turned by so much to the right and so many times as large, both around a place.
    pub fn around(middle: At, turn: f32, grows: f32) -> Self {
        let (sin, cos) = turn.sin_cos();
        Self::of(|at| {
            let [x, y] = [at[0] - middle[0], at[1] - middle[1]];
            [middle[0] + (x * cos - y * sin) * grows, middle[1] + (x * sin + y * cos) * grows]
        })
    }

    /// Seen from another side: what is at 0, 0 stays there, and the further one goes along `by` the
    /// smaller all gets.
    pub fn tilted(by: At) -> Self {
        let [x, y] = by.map(f64::from);
        Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [x, y, 1.0]])
    }

    /// Has the corners of an area, from the first around, be at four places. `None` where what these are
    /// the corners of is bent in or hardly there.
    pub fn onto([a, b]: Area, to: [At; 4]) -> Option<Self> {
        let [w, h] = [0, 1].map(|side| f64::from(b[side] - a[side]));
        let to = to.map(|at| at.map(f64::from));
        let turns = |nth: usize| {
            let [p, q, r] = [to[nth], to[(nth + 1) % 4], to[(nth + 2) % 4]];
            (q[0] - p[0]) * (r[1] - q[1]) - (q[1] - p[1]) * (r[0] - q[0])
        };
        if !(0..4).all(|nth| turns(nth) > w * h * 0.004) {
            return None;
        }
        let [o, x, far, y] = to;
        let by = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
        let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
        let (one, other, off) = (by(x, far), by(y, far), by(by(o, x), by(y, far)));
        let all = cross(one, other);
        let (g, h_) = (cross(off, other) / all, cross(one, off) / all);
        let row = |side: usize| {
            [x[side] - o[side] + g * x[side], y[side] - o[side] + h_ * y[side], o[side]]
        };
        let begins = Self::shift(a.map(|v| -v));
        let unit = Self([[1.0 / w, 0.0, 0.0], [0.0, 1.0 / h, 0.0], [0.0, 0.0, 1.0]]);
        Some(begins.then(&unit).then(&Self([row(0), row(1), [g, h_, 1.0]])))
    }

    pub fn at(&self, [x, y]: At) -> At {
        let [x, y] = [f64::from(x), f64::from(y)];
        let [a, b, c] = self.0.map(|[a, b, c]| a * x + b * y + c);
        if c == 1.0 { [a as f32, b as f32] } else { [(a / c) as f32, (b / c) as f32] }
    }

    pub fn then(&self, next: &Map) -> Self {
        Self(times(next.0, self.0))
    }

    /// The way back. `None` where all ends in one line.
    pub fn back(&self) -> Option<Self> {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.0;
        let turned = [
            [e * i - f * h, c * h - b * i, b * f - c * e],
            [f * g - d * i, a * i - c * g, c * d - a * f],
            [d * h - e * g, b * g - a * h, a * e - b * d],
        ];
        let all = a * turned[0][0] + b * turned[1][0] + c * turned[2][0];
        let last = turned[2][2];
        let most = turned[2].into_iter().map(f64::abs).fold(0.0, f64::max);
        // where the first place is as far away as can be, any other measure will do
        let by = if last.abs() > most * 1e-9 { last } else { most };
        (all.abs() > 1e-9 && most > 0.0).then(|| Self(turned.map(|row| row.map(|part| part / by))))
    }

    /// It is the same wherever one is: nothing is seen from another side.
    fn is_flat(&self) -> bool {
        self.0[2] == [0.0, 0.0, 1.0]
    }

    /// Where a step across and one down lead from a place.
    fn steps(&self, at: At) -> [[f64; 2]; 2] {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.0;
        let [x, y] = at.map(f64::from);
        let all = g * x + h * y + i;
        let [u, v] = [(a * x + b * y + c) / all, (d * x + e * y + f) / all];
        [[(a - u * g) / all, (d - v * g) / all], [(b - u * h) / all, (e - v * h) / all]]
    }

    /// How many times as large all gets around a place.
    pub fn grows(&self, at: At) -> f32 {
        let [[a, d], [b, e]] = self.steps(at);
        (a * e - b * d).abs().sqrt() as f32
    }

    /// How far to the right the way across is turned there, and whether left and right changed places.
    pub fn turns(&self, at: At) -> (f32, bool) {
        let [[a, d], [b, e]] = self.steps(at);
        let is_mirrored = a * e - b * d < 0.0;
        // what is mirrored is so first, and turned then
        let angle = if is_mirrored { (-d).atan2(-a) } else { d.atan2(a) };
        (angle as f32, is_mirrored)
    }

    /// Where something leads that is so far from a place.
    fn along(&self, at: At, by: At) -> At {
        let [from, to] = [at, [at[0] + by[0], at[1] + by[1]]].map(|at| self.at(at));
        [to[0] - from[0], to[1] - from[1]]
    }

    /// What was upright and level is so again.
    fn is_even(&self) -> bool {
        let [[a, b, _], [d, e, _], _] = self.0;
        self.is_flat() && (a.abs().max(e.abs()) < 1e-4 || b.abs().max(d.abs()) < 1e-4)
    }
}

/// What a brush leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lays {
    Color(Rgb),
    /// It takes away what was laid.
    Nothing,
    /// What is that far beside it.
    Taken(At),
    /// What could be there, by all that is around it: with what is fine of a place that far beside it,
    /// once one was found.
    Healed(Option<At>),
    /// What is there with more light, up to 1, or less, down to -1.
    Lit(f32),
}

impl Lays {
    /// Whether it is made of what is below.
    pub fn is_of_below(&self) -> bool {
        matches!(self, Lays::Taken(_) | Lays::Healed(_) | Lays::Lit(_))
    }
}

/// One stroke of a brush.
#[derive(Clone, Debug)]
pub struct Stroke {
    pub way: Vec<At>,
    pub wide: f32,
    /// How much of it is edge, 0 to 1.
    pub soft: f32,
    /// How much of what is below it covers, 0 to 1.
    pub much: f32,
    pub lays: Lays,
    /// It goes no further than that.
    pub within: Option<Held<Mask>>,
}

/// How much is covered of each pixel of a part of a sheet, 0 to 255.
pub struct Cover {
    /// The first pixel.
    pub at: [usize; 2],
    pub w: usize,
    pub h: usize,
    pub of: Vec<u8>,
}

impl Stroke {
    pub fn carry(&self, map: &Map) -> Self {
        let [a, b] = self.area();
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let along = |by: At| map.along(middle, by);
        Self {
            way: self.way.iter().map(|at| map.at(*at)).collect(),
            wide: self.wide * map.grows(middle),
            lays: match self.lays {
                Lays::Taken(by) => Lays::Taken(along(by)),
                Lays::Healed(by) => Lays::Healed(by.map(along)),
                lays => lays,
            },
            within: self.within.as_ref().map(|within| Held::new(within.carry(map))),
            ..self.clone()
        }
    }

    pub fn erases(&self) -> bool {
        self.lays == Lays::Nothing
    }

    /// The area it lies in.
    pub fn area(&self) -> Area {
        let first = self.way.first().copied().unwrap_or_default();
        let half = self.wide / 2.0;
        let [a, b] = self.way.iter().fold([first; 2], |[a, b], at| {
            [[a[0].min(at[0]), a[1].min(at[1])], [b[0].max(at[0]), b[1].max(at[1])]]
        });
        [a.map(|v| v - half), b.map(|v| v + half)]
    }

    /// What it covers of a sheet so large, as `view` has it there. `None` where that is nothing.
    pub fn cover(&self, size: [usize; 2], view: View) -> Option<Cover> {
        let round = (self.wide / 2.0 * view.scale).max(0.35);
        // a wide brush hides the corners that a fine one would show
        let step = (self.wide * 0.12).max(2.5 / view.scale);
        let way: Vec<At> =
            smooth_by(&self.way, step).into_iter().map(|at| view.shown(at)).collect();
        let first = *way.first()?;
        let (from, to) = within(self.area().map(|at| view.shown(at)), size)?;
        let [w, h] = [to[0] - from[0], to[1] - from[1]];
        let pieces: Vec<Area> = match way.len() {
            1 => vec![[first; 2]],
            _ => way.windows(2).map(|two| [two[0], two[1]]).collect(),
        };
        let (reach, edge) = (round + 0.5, 1.0 + round * self.soft);
        let much = self.much.clamp(0.0, 1.0) * 255.0;
        let mut of = vec![0u8; w * h];
        in_rows(&mut of, w, |first, part| {
            let mut near = vec![f32::MAX; w];
            for (row, covers) in part.chunks_exact_mut(w).enumerate() {
                let y = (from[1] + first + row) as f32 + 0.5;
                let mut touched = w..0;
                for piece in &pieces {
                    let Some(columns) = nearer(&mut near, piece, [from[0] as f32, y], reach) else {
                        continue;
                    };
                    touched = touched.start.min(columns.start)..touched.end.max(columns.end);
                }
                if touched.start >= touched.end {
                    continue;
                }
                for (cover, far) in covers[touched.clone()].iter_mut().zip(&mut near[touched]) {
                    let part = ((reach - far.sqrt()) / edge).clamp(0.0, 1.0);
                    let part =
                        if self.soft > 0.0 { part * part * (3.0 - 2.0 * part) } else { part };
                    *cover = (part * much + 0.5) as u8;
                    *far = f32::MAX;
                }
            }
        });
        if let Some(mask) = &self.within {
            let held = mask.cover(size, view, &mut None);
            for (row, covers) in of.chunks_exact_mut(w).enumerate() {
                let line = &held[(from[1] + row) * size[0] + from[0]..][..w];
                covers.iter_mut().zip(line).for_each(|(cover, held)| *cover = part(*cover, *held));
            }
        }
        Some(Cover { at: from, w, h, of })
    }
}

/// So much of that much, each of 255.
pub fn part(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
}

/// Takes the squares of how far the pixels of a row are from one more piece of a way, where that is
/// nearer. Answers the columns it has a say in.
fn nearer(near: &mut [f32], [a, b]: &Area, [left, y]: At, reach: f32) -> Option<Range<usize>> {
    if y < a[1].min(b[1]) - reach || y > a[1].max(b[1]) + reach {
        return None;
    }
    let from = (a[0].min(b[0]) - reach - left).floor().max(0.0) as usize;
    let to = ((a[0].max(b[0]) + reach - left).ceil().max(0.0) as usize).min(near.len());
    if from >= to {
        return None;
    }
    let along = [b[0] - a[0], b[1] - a[1]];
    let long = along[0] * along[0] + along[1] * along[1];
    let by = if long > 0.0 { 1.0 / long } else { 0.0 };
    let down = y - a[1];
    for (nth, near) in near[from..to].iter_mut().enumerate() {
        let across = left + (from + nth) as f32 + 0.5 - a[0];
        let part = ((across * along[0] + down * along[1]) * by).clamp(0.0, 1.0);
        let (x, y) = (across - along[0] * part, down - along[1] * part);
        *near = near.min(x * x + y * y);
    }
    Some(from..to)
}

/// The pixels of a sheet so large that touch an area: the first, and the one after the last.
fn within([a, b]: Area, size: [usize; 2]) -> Option<([usize; 2], [usize; 2])> {
    let from = [0, 1].map(|side| (a[side] - 1.0).floor().max(0.0) as usize);
    let to = [0, 1].map(|side| ((b[side] + 1.0).ceil().max(0.0) as usize).min(size[side]));
    (from[0] < to[0] && from[1] < to[1]).then_some((from, to))
}

/// A piece of a picture, a byte for each of its pixels.
pub struct Bits {
    pub w: usize,
    pub h: usize,
    pub of: Vec<u8>,
}

impl Bits {
    /// Between its pixels; nothing outside.
    fn between(&self, [x, y]: At) -> f32 {
        let (x, y) = (x - 0.5, y - 0.5);
        if x < -0.5 || y < -0.5 || x > self.w as f32 - 0.5 || y > self.h as f32 - 0.5 {
            return 0.0;
        }
        let (left, top) = (x.floor(), y.floor());
        let at = |x: f32, y: f32| {
            let held = |v: f32, end: usize| v.clamp(0.0, (end - 1) as f32) as usize;
            f32::from(self.of[held(y, self.h) * self.w + held(x, self.w)])
        };
        let (over, down) = (x - left, y - top);
        let row = |y: f32| at(left, y) * (1.0 - over) + at(left + 1.0, y) * over;
        (row(top) * (1.0 - down) + row(top + 1.0) * down) / 255.0
    }
}

/// What shows or hides something, or does something with all that was laid before.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// Hides where it erases.
    Stroke(Held<Stroke>),
    Box(Area, bool),
    Oval(Area, bool),
    /// What a line around it holds.
    Way(Held<Vec<At>>, bool),
    /// From nothing at the first place to all at the second.
    Fade([At; 2]),
    /// The way leads from a place to that of the bits.
    Alike(Held<Bits>, Map, bool),
    /// What another mask shows.
    In(Held<Mask>, bool),
    /// What was seen is not, and what was not is.
    Turn,
    /// The edges go over into each other, so far.
    Soften(f32),
}

/// What is seen where: all of it or nothing to begin with.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub shows: bool,
    pub of: Vec<Piece>,
    pub is_on: bool,
}

/// As much of a mask as does not change while one draws on it.
pub struct Baked {
    by: (View, [usize; 2], bool),
    of: Vec<Piece>,
    cover: Vec<u8>,
}

impl Mask {
    pub fn plain(shows: bool) -> Self {
        Self { shows, of: Vec::new(), is_on: true }
    }

    pub fn of(piece: Piece) -> Self {
        Self { shows: false, of: vec![piece], is_on: true }
    }

    /// What both show.
    pub fn and(&self, other: &Held<Mask>) -> Self {
        let outside = Held::new(other.with(Piece::Turn));
        // one that is off shows all
        let all = Self::plain(true);
        let own = if self.is_on { self } else { &all };
        own.with(Piece::In(outside, false))
    }

    /// The same with one more piece.
    pub fn with(&self, piece: Piece) -> Self {
        let mut mask = self.clone();
        match piece {
            // twice is not at all
            Piece::Turn if mask.of.last() == Some(&Piece::Turn) => _ = mask.of.pop(),
            // nothing of what was before is left
            Piece::Fade(_) => mask.of = vec![piece],
            piece => mask.of.push(piece),
        }
        mask
    }

    /// Only what was fitted to an edge of a picture, where that is as sharp as it was: what it shows half
    /// is half of something else there, and not half to be seen because somebody wants it so.
    pub fn edge(&self) -> Option<Self> {
        let (mut of, mut has) = (Vec::new(), false);
        for piece in self.of.iter().filter(|_| self.is_on) {
            match piece {
                Piece::Fade(_) => return None,
                Piece::Soften(far) if has && *far > 0.0 => return None,
                Piece::Stroke(_) => {}
                Piece::In(mask, shows) => match mask.edge() {
                    Some(edge) => {
                        has = true;
                        // the same one stays the same, so that one sees that nothing is left out
                        let is_same = edge == **mask;
                        let edge = if is_same { mask.clone() } else { Held::new(edge) };
                        of.push(Piece::In(edge, *shows));
                    }
                    None => of.push(piece.clone()),
                },
                _ => {
                    has |= matches!(piece, Piece::Alike(..));
                    of.push(piece.clone());
                }
            }
        }
        has.then_some(Self { of, ..*self })
    }

    /// A place in the middle of what it is made of.
    fn middle(&self) -> At {
        let of = |piece: &Piece| {
            let area = match piece {
                Piece::Stroke(stroke) => stroke.area(),
                Piece::Box(area, _) | Piece::Oval(area, _) | Piece::Fade(area) => *area,
                Piece::Way(way, _) => {
                    let all = way.iter().fold([0.0; 2], |sum, at| [sum[0] + at[0], sum[1] + at[1]]);
                    return Some(all.map(|sum| sum / way.len().max(1) as f32));
                }
                Piece::In(mask, _) => return Some(mask.middle()),
                Piece::Alike(..) | Piece::Turn | Piece::Soften(_) => return None,
            };
            Some([0, 1].map(|side| (area[0][side] + area[1][side]) / 2.0))
        };
        self.of.iter().find_map(of).unwrap_or_default()
    }

    /// The same after all of the picture was moved, turned or made larger.
    pub fn carry(&self, map: &Map) -> Self {
        let middle = self.middle();
        let area = |area: &Area| {
            let [a, b] = ordered(*area).map(|at| map.at(at));
            ordered([a, b])
        };
        let around = |area: &Area, is_round: bool| {
            let [a, b] = ordered(*area);
            let way = match is_round {
                false => vec![a, [b[0], a[1]], b, [a[0], b[1]]],
                true => (0..72)
                    .map(|step| {
                        let (sin, cos) = (step as f32 / 72.0 * std::f32::consts::TAU).sin_cos();
                        [
                            (a[0] + b[0]) / 2.0 + cos * (b[0] - a[0]) / 2.0,
                            (a[1] + b[1]) / 2.0 + sin * (b[1] - a[1]) / 2.0,
                        ]
                    })
                    .collect(),
            };
            Held::new(way.into_iter().map(|at| map.at(at)).collect())
        };
        let carried = |piece: &Piece| match piece {
            Piece::Stroke(stroke) => Piece::Stroke(Held::new(stroke.carry(map))),
            Piece::Box(of, shows) if map.is_even() => Piece::Box(area(of), *shows),
            Piece::Oval(of, shows) if map.is_even() => Piece::Oval(area(of), *shows),
            Piece::Box(of, shows) => Piece::Way(around(of, false), *shows),
            Piece::Oval(of, shows) => Piece::Way(around(of, true), *shows),
            Piece::Way(way, shows) => {
                Piece::Way(Held::new(way.iter().map(|at| map.at(*at)).collect()), *shows)
            }
            Piece::Fade(ends) => Piece::Fade(ends.map(|at| map.at(at))),
            Piece::Alike(bits, from, shows) => {
                let from = map.back().map_or(*from, |back| back.then(from));
                Piece::Alike(bits.clone(), from, *shows)
            }
            Piece::In(mask, shows) => Piece::In(Held::new(mask.carry(map)), *shows),
            Piece::Turn => Piece::Turn,
            Piece::Soften(far) => Piece::Soften(far * map.grows(middle)),
        };
        Self { of: self.of.iter().map(carried).collect(), ..self.clone() }
    }

    /// The area of a picture `all` that large in which it shows anything.
    pub fn bounds(&self, all: At) -> Option<Area> {
        if let ([Piece::Box(area, true)], false) = (&*self.of, self.shows) {
            return Some(ordered(*area));
        }
        let scale = (1200.0 / all[0].max(all[1])).min(1.0);
        let [w, h] = all.map(|side| (side * scale).ceil().max(1.0) as usize);
        let cover = self.cover([w, h], View { scale, at: [0.0; 2] }, &mut None);
        let (mut from, mut to) = ([w, h], [0; 2]);
        for nth in (0..w * h).filter(|nth| cover[*nth] > 127) {
            let at = [nth % w, nth / w];
            from = [0, 1].map(|side| from[side].min(at[side]));
            to = [0, 1].map(|side| to[side].max(at[side] + 1));
        }
        let place = |at: [usize; 2]| at.map(|v| (v as f32 / scale).round());
        (from[0] < to[0]).then(|| [place(from), place(to)])
    }

    /// How much is seen of each pixel of a sheet so large, as `view` has it there. What was laid of
    /// it before is gone on from, if nothing of that is another.
    pub fn cover(
        &self,
        size @ [w, h]: [usize; 2],
        view: View,
        baked: &mut Option<Baked>,
    ) -> Vec<u8> {
        let by = (view, size, self.shows);
        let is_ahead = |baked: &Baked| {
            baked.by == by && self.of.get(..baked.of.len()) == Some(baked.of.as_slice())
        };
        let (mut cover, done) = match baked.as_ref().filter(|baked| is_ahead(baked)) {
            Some(baked) => (baked.cover.clone(), baked.of.len()),
            None => (vec![if self.shows { 255 } else { 0 }; w * h], 0),
        };
        for (nth, piece) in self.of.iter().enumerate().skip(done) {
            if nth > 0 && nth + 1 == self.of.len() {
                let of = self.of[..nth].to_vec();
                *baked = Some(Baked { by, of, cover: cover.clone() });
            }
            lay(&mut cover, size, view, piece);
        }
        cover
    }
}

fn lay(cover: &mut Vec<u8>, size @ [w, h]: [usize; 2], view: View, piece: &Piece) {
    let to = |shows: bool| if shows { 255.0 } else { 0.0 };
    let mix = |cover: &mut u8, to: f32, much: f32| {
        let from = f32::from(*cover);
        *cover = (from + (to - from) * much + 0.5) as u8;
    };
    // each pixel by how much of it a shape has
    let by = |cover: &mut [u8], shows: bool, much: &(dyn Fn(At) -> f32 + Sync)| {
        in_rows(cover, w, |first, part| {
            for (nth, cover) in part.iter_mut().enumerate() {
                let at = [nth % w, first + nth / w].map(|v| v as f32 + 0.5);
                mix(cover, to(shows), much(at));
            }
        });
    };
    match piece {
        Piece::Stroke(stroke) => {
            let Some(laid) = stroke.cover(size, view) else { return };
            for (row, much) in laid.of.chunks_exact(laid.w).enumerate() {
                let line = &mut cover[(laid.at[1] + row) * w + laid.at[0]..][..laid.w];
                for (cover, much) in line.iter_mut().zip(much) {
                    mix(cover, to(!stroke.erases()), f32::from(*much) / 255.0);
                }
            }
        }
        Piece::Box(area, shows) => {
            let area = ordered(*area).map(|at| view.shown(at));
            by(cover, *shows, &|at| (0.5 - from_box(at, area, 0.0)).clamp(0.0, 1.0));
        }
        Piece::Oval(area, shows) => {
            let area = ordered(*area).map(|at| view.shown(at));
            by(cover, *shows, &|at| (0.5 - from_oval(at, area)).clamp(0.0, 1.0));
        }
        Piece::Way(way, shows) => {
            let way: Vec<At> = way.iter().map(|at| view.shown(*at)).collect();
            in_rows(cover, w, |first, part| {
                let mut much = vec![0f32; w];
                for (row, covers) in part.chunks_exact_mut(w).enumerate() {
                    if held(&way, (first + row) as f32, &mut much) {
                        for (cover, much) in covers.iter_mut().zip(&mut much) {
                            mix(cover, to(*shows), much.min(1.0));
                            *much = 0.0;
                        }
                    }
                }
            });
        }
        Piece::Fade([a, b]) => {
            let [a, b] = [a, b].map(|at| view.shown(*at));
            let along = [b[0] - a[0], b[1] - a[1]];
            let long = (along[0] * along[0] + along[1] * along[1]).max(0.01);
            cover.fill(0);
            by(cover, true, &|at| {
                let way = (at[0] - a[0]) * along[0] + (at[1] - a[1]) * along[1];
                (way / long).clamp(0.0, 1.0)
            });
        }
        Piece::Alike(bits, from, shows) => {
            by(cover, *shows, &|at| bits.between(from.at(view.place(at))));
        }
        Piece::In(mask, shows) => {
            let held = mask.cover(size, view, &mut None);
            for (cover, much) in cover.iter_mut().zip(held) {
                mix(cover, to(*shows), f32::from(much) / 255.0);
            }
        }
        Piece::Turn => cover.iter_mut().for_each(|cover| *cover = 255 - *cover),
        Piece::Soften(far) => {
            let far = (far * view.scale / 2.0).round() as usize;
            for _ in 0..if far > 0 { 2 } else { 0 } {
                *cover = spread(cover, [w, h], far);
                *cover = spread(cover, [h, w], far);
            }
        }
    }
}

/// How much of each pixel of a row lies in a closed way. Answers whether any does.
fn held(way: &[At], row: f32, much: &mut [f32]) -> bool {
    const FINE: usize = 4;
    let mut has = false;
    let mut edges: Vec<f32> = Vec::new();
    for step in 0..FINE {
        let y = row + (step as f32 + 0.5) / FINE as f32;
        edges.clear();
        for (nth, a) in way.iter().enumerate() {
            let b = way[(nth + 1) % way.len()];
            if (a[1] > y) != (b[1] > y) {
                edges.push(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
            }
        }
        edges.sort_by(f32::total_cmp);
        for two in edges.as_chunks::<2>().0 {
            let [from, to] = [two[0], two[1]].map(|x| x.clamp(0.0, much.len() as f32));
            if to <= from {
                continue;
            }
            has = true;
            for x in from as usize..(to.ceil() as usize).min(much.len()) {
                let inside = to.min(x as f32 + 1.0) - from.max(x as f32);
                much[x] += inside.clamp(0.0, 1.0) / FINE as f32;
            }
        }
    }
    has
}

/// Each the mean of those up to `far` to its left and right. What comes of it lies on its side, so
/// that the same once more does the columns.
fn spread(of: &[u8], [w, h]: [usize; 2], far: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h];
    let many = (2 * far + 1) as u32;
    let rows: Vec<&[u8]> = of.chunks_exact(w).collect();
    // one column after the other, each from its own sum
    let mut sums: Vec<u32> = rows
        .iter()
        .map(|row| {
            let at = |x: isize| u32::from(row[x.clamp(0, w as isize - 1) as usize]);
            (-(far as isize)..=far as isize).map(at).sum()
        })
        .collect();
    for x in 0..w {
        for ((sum, row), out) in sums.iter_mut().zip(&rows).zip(&mut out[x * h..]) {
            *out = ((*sum + many / 2) / many) as u8;
            *sum += u32::from(row[(x + far + 1).min(w - 1)]);
            *sum -= u32::from(row[x.saturating_sub(far)]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [usize; 2] = [40, 20];

    fn at(cover: &[u8], x: usize, y: usize) -> u8 {
        cover[y * SIZE[0] + x]
    }

    fn covered(mask: &Mask) -> Vec<u8> {
        mask.cover(SIZE, View::PLAIN, &mut None)
    }

    fn stroke(way: &[At], erases: bool) -> Held<Stroke> {
        Held::new(Stroke {
            way: way.to_vec(),
            wide: 6.0,
            soft: 0.0,
            much: 1.0,
            lays: if erases { Lays::Nothing } else { Lays::Color([0; 3]) },
            within: None,
        })
    }

    #[test]
    fn what_is_laid_last_counts() {
        let area = [[5.0, 5.0], [25.0, 15.0]];
        let mask = Mask::of(Piece::Box(area, true))
            .with(Piece::Oval([[10.0, 7.0], [20.0, 13.0]], false))
            .with(Piece::Stroke(stroke(&[[15.0, 10.0]], false)));
        let of = covered(&mask);
        assert_eq!((at(&of, 2, 2), at(&of, 6, 6), at(&of, 15, 10)), (0, 255, 255));
        assert_eq!(at(&of, 11, 10), 0, "the oval is out again");
        let turned = covered(&mask.with(Piece::Turn));
        assert!(of.iter().zip(&turned).all(|(a, b)| *a == 255 - *b));
        assert_eq!(mask.with(Piece::Turn).with(Piece::Turn), mask);
    }

    #[test]
    fn a_way_around_something_holds_what_is_in_it() {
        let way = vec![[5.0, 5.0], [30.0, 5.0], [30.0, 15.0], [5.0, 15.0]];
        let of = covered(&Mask::of(Piece::Way(Held::new(way), true)));
        let area = covered(&Mask::of(Piece::Box([[5.0, 5.0], [30.0, 15.0]], true)));
        assert!(of.iter().zip(&area).all(|(a, b)| a.abs_diff(*b) < 3));
        let fade = covered(&Mask::of(Piece::Fade([[0.0, 0.0], [40.0, 0.0]])));
        assert!(at(&fade, 1, 3) < 12 && at(&fade, 38, 3) > 243);
        assert!(at(&fade, 20, 3).abs_diff(130) < 4);
    }

    #[test]
    fn a_soft_edge_goes_over_and_the_middle_stays() {
        let mask = Mask::of(Piece::Box([[0.0, 0.0], [20.0, 20.0]], true)).with(Piece::Soften(6.0));
        let of = covered(&mask);
        assert_eq!((at(&of, 2, 10), at(&of, 38, 10)), (255, 0));
        assert!(at(&of, 20, 10).abs_diff(118) < 20, "{}", at(&of, 20, 10));
        // across as down, though the sheet is no square
        assert_eq!(at(&of, 20, 0), at(&of, 20, 19));
    }

    #[test]
    fn only_what_was_fitted_to_an_edge_is_half_something_else() {
        let bits = Held::new(Bits { w: 2, h: 1, of: vec![255, 90] });
        let found = Mask::of(Piece::Alike(bits, Map::SAME, true));
        assert_eq!(found.edge(), Some(found.clone()));
        // a brush that went over it has an edge of its own, which is soft because one wants it so
        let painted = found.with(Piece::Stroke(stroke(&[[4.0, 4.0]], true)));
        assert_eq!(painted.edge(), Some(found.clone()));
        let taken_out = Mask::plain(true).with(Piece::In(Held::new(painted), false));
        let edge = Mask::plain(true).with(Piece::In(Held::new(found.clone()), false));
        assert_eq!(edge.edge(), Some(edge.clone()));
        assert_eq!(covered(&taken_out.edge().unwrap()), covered(&edge));
        assert_eq!(found.with(Piece::Soften(6.0)).edge(), None);
        assert_eq!(Mask::of(Piece::Oval([[2.0, 2.0], [9.0, 9.0]], true)).edge(), None);
    }

    #[test]
    fn what_was_laid_before_is_gone_on_from() {
        let mut mask = Mask::plain(true);
        let mut baked = None;
        for nth in 0..4 {
            let to = [30.0 - nth as f32 * 5.0, 4.0 + nth as f32 * 4.0];
            mask = mask.with(Piece::Stroke(stroke(&[[4.0, 4.0], to], nth % 2 == 0)));
            assert_eq!(mask.cover(SIZE, View::PLAIN, &mut baked), covered(&mask), "{nth}");
        }
        assert!(baked.is_some_and(|baked| baked.of.len() == 3));
    }

    #[test]
    fn a_mask_goes_along_with_what_it_is_of() {
        let map = Map::of(|[x, y]| [20.0 - y, x]);
        assert!(map.then(&map.back().unwrap()).at([3.0, 7.0])[0] - 3.0 < 0.001);
        let (turn, is_mirrored) = map.turns([0.0; 2]);
        assert!((turn - std::f32::consts::FRAC_PI_2).abs() < 1e-4 && !is_mirrored);
        assert!(Map::of(|[x, y]| [-x, y]).turns([0.0; 2]) == (0.0, true));
        let mask = Mask::of(Piece::Box([[2.0, 4.0], [6.0, 12.0]], true));
        assert_eq!(mask.carry(&map).of, [Piece::Box([[8.0, 2.0], [16.0, 6.0]], true)]);
        // one that leans is no box any more, and holds the same
        let lean = Map::around([20.0, 10.0], 0.3, 1.0);
        let sum = |mask: &Mask| covered(mask).iter().map(|v| u32::from(*v)).sum::<u32>();
        let boxed = Mask::of(Piece::Box([[15.0, 6.0], [25.0, 14.0]], true));
        assert!(matches!(boxed.carry(&lean).of[0], Piece::Way(..)));
        assert!(sum(&boxed).abs_diff(sum(&boxed.carry(&lean))) < 800);
    }

    #[test]
    fn a_stroke_is_as_soft_as_it_is_to_be_and_stays_in_what_is_chosen() {
        let soft = Stroke { soft: 1.0, wide: 16.0, ..(*stroke(&[[20.0, 10.0]], false)).clone() };
        let of = soft.cover(SIZE, View::PLAIN).unwrap();
        let here = |x: usize, y: usize| of.of[(y - of.at[1]) * of.w + x - of.at[0]];
        assert!(here(20, 10) > 230 && (60..200).contains(&here(24, 10)) && here(27, 10) < 12);
        let within = Some(Held::new(Mask::of(Piece::Box([[20.0, 0.0], [40.0, 20.0]], true))));
        let held = Stroke { within, soft: 0.0, ..soft };
        let of = held.cover(SIZE, View::PLAIN).unwrap();
        let here = |x: usize, y: usize| of.of[(y - of.at[1]) * of.w + x - of.at[0]];
        assert_eq!((here(18, 10), here(22, 10)), (0, 255));
    }
}
