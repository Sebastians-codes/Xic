//! A thing one paints over roughly, or has a piece of, whole: its colours and those around it are learned
//! from that, and the cheapest outline between the two is looked for. That is done on a small
//! picture first, where it takes no time, and then along the edge on larger ones. Pure.

use crate::cut::{NONE, Ties, cut};
use crate::mask::Map;
use crate::pixels::Pixels;
use crate::rim::along_edge;
use crate::view::At;
use crate::wand::{Color, Sight, beside, colors, square};

/// How large the picture is in which the thing is looked for.
const SMALL: usize = 256;
/// Into how many kinds lightness and both hues are parted each, and how far those go to each side.
const KINDS: usize = 16;
const WIDE: f32 = 0.6;
/// How often what was found is learned from.
const ROUNDS: usize = 5;
/// What it costs to part two that are alike, beside what one leans by its colour.
const PARTS: f32 = 11.0;
/// How much of a cost is 1.
const FINE: f32 = 100.0;
/// What part of a thing a hole in it is at least.
const HOLE: usize = 60;
/// How much of all sides of the picture a piece has that is no thing in it, but what is around one.
const GROUND: f32 = 0.15;
/// How much there is of a colour that was never seen: of what is not the thing a little more where that
/// is the ground, which a thing nobody spoke of may stand on.
const UNSEEN: f32 = 2e-5;
const STANDS: f32 = 2e-4;
/// What was painted over is on its side whatever it costs.
const SURE: i32 = 1 << 24;

/// What lies around a place, so that what is across from each has the other end of the row.
const AROUND: [[i32; 2]; 8] =
    [[-1, -1], [0, -1], [1, -1], [-1, 0], [1, 0], [-1, 1], [0, 1], [1, 1]];

/// How much there is of each colour.
pub struct Learned(Vec<f32>);

/// The eight kinds a colour is between, and how near it is to each.
fn kinds([light, across, down]: Color) -> impl Iterator<Item = (usize, f32)> {
    let end = (KINDS - 1) as f32;
    let at = [light, (across / WIDE + 1.0) / 2.0, (down / WIDE + 1.0) / 2.0];
    let at = at.map(|part| (part * end).clamp(0.0, end - 0.001));
    (0..8).map(move |corner| {
        let (mut kind, mut near) = (0, 1.0);
        for (part, at) in at.iter().enumerate() {
            let (low, off) = (at.floor(), at.fract());
            let is_high = corner >> part & 1 == 1;
            kind = kind * KINDS + low as usize + usize::from(is_high);
            near *= if is_high { off } else { 1.0 - off };
        }
        (kind, near)
    })
}

impl Learned {
    pub fn of(from: impl Iterator<Item = (Color, f32)>) -> Self {
        let (mut of, mut all) = (vec![0.0; KINDS * KINDS * KINDS], 0.0);
        for (color, much) in from {
            kinds(color).for_each(|(kind, near)| of[kind] += near * much);
            all += much;
        }
        // one that is next to what was seen may well be there too
        for step in [1, KINDS, KINDS * KINDS] {
            let was = of.clone();
            for (nth, of) in of.iter_mut().enumerate() {
                let at = nth / step % KINDS;
                let low = if at > 0 { was[nth - step] } else { 0.0 };
                let high = if at + 1 < KINDS { was[nth + step] } else { 0.0 };
                *of = was[nth] * 0.7 + (low + high) * 0.15;
            }
        }
        of.iter_mut().for_each(|of| *of /= f32::max(all, 1.0));
        Self(of)
    }

    /// What part of all it is.
    pub fn much(&self, color: Color) -> f32 {
        kinds(color).map(|(kind, near)| self.0[kind] * near).sum::<f32>()
    }
}

/// A picture of some size with what was painted over in it.
struct Level<'a> {
    w: usize,
    h: usize,
    pixels: &'a Pixels,
    colors: Vec<Color>,
    /// More than 0 where it is the thing, less where it is not.
    painted: Vec<i8>,
    /// How much two that are beside each other mostly differ.
    grain: f32,
}

impl<'a> Level<'a> {
    fn new(sight: &'a Sight, most: usize, ways: [&[Vec<At>]; 2], has: &[bool]) -> Self {
        let (pixels, wide) = sight.of.up_to(most);
        let (w, h) = (pixels.w, pixels.h);
        let colors = colors(&pixels.of, w);
        let has = |nth: usize| {
            let at = [nth % w * sight.w / w, nth / w * sight.h / h];
            i8::from(has.get(at[1] * sight.w + at[0]).is_some_and(|has| *has))
        };
        let mut painted: Vec<i8> = (0..w * h).map(has).collect();
        let map = sight.map.then(&Map::of(|at| at.map(|v| v / wide)));
        for (ways, side) in ways.into_iter().zip([1, -1]) {
            for way in ways {
                let places = way.iter().map(|at| map.at(*at)).collect::<Vec<_>>();
                let mut put = |at: At| {
                    let [x, y] = at.map(f32::floor);
                    if x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 {
                        painted[y as usize * w + x as usize] = side;
                    }
                };
                places.first().into_iter().for_each(|at| put(*at));
                for two in places.windows(2) {
                    let by = [two[1][0] - two[0][0], two[1][1] - two[0][1]];
                    let steps = by[0].hypot(by[1]).ceil().clamp(1.0, 9000.0);
                    (1..=steps as usize).for_each(|step| {
                        let part = step as f32 / steps;
                        put([two[0][0] + by[0] * part, two[0][1] + by[1] * part]);
                    });
                }
            }
        }
        let pairs = (0..w * h).filter(|nth| nth % w + 1 < w);
        let sum: f32 = pairs.map(|nth| square(colors[nth], colors[nth + 1])).sum();
        let grain = (sum / (w * h) as f32).max(1e-5);
        Self { w, h, pixels, colors, painted, grain }
    }

    fn slot(&self, nth: usize, slot: usize) -> Option<usize> {
        let [x, y] = [0, 1].map(|side| {
            let at = if side == 0 { nth % self.w } else { nth / self.w };
            at as i32 + AROUND[slot][side]
        });
        let is_in = x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32;
        is_in.then(|| y as usize * self.w + x as usize)
    }

    fn cost(&self, a: usize, b: usize, slot: usize) -> i32 {
        let far = if AROUND[slot].contains(&0) { 1.0 } else { std::f32::consts::FRAC_1_SQRT_2 };
        let apart = square(self.colors[a], self.colors[b]) / (2.0 * self.grain);
        ((PARTS * (-apart).exp() + 0.15) * far * FINE) as i32
    }

    fn is_there(&self, nth: usize) -> bool {
        self.pixels.of[nth] >> 24 >= 40
    }

    /// Parts some of the places, where the others are on the side they are on.
    fn part(&self, which: &[usize], is_in: &mut [bool], leans: impl Fn(usize) -> f32) {
        let mut nths = vec![NONE; is_in.len()];
        which.iter().zip(0..).for_each(|(at, nth)| nths[*at] = nth);
        let mut ties = Ties {
            beside: vec![[NONE; 8]; which.len()],
            costs: vec![[0; 8]; which.len()],
            leans: Vec::with_capacity(which.len()),
        };
        for (nth, at) in which.iter().enumerate() {
            let mut lean = match self.painted[*at] {
                0 if !self.is_there(*at) => -SURE,
                0 => (leans(*at) * FINE) as i32,
                side => i32::from(side) * SURE,
            };
            for slot in 0..8 {
                let Some(other) = self.slot(*at, slot) else { continue };
                let cost = self.cost(*at, other, slot);
                match nths[other] {
                    NONE => lean += if is_in[other] { cost } else { -cost },
                    other => (ties.beside[nth][slot], ties.costs[nth][slot]) = (other, cost),
                }
            }
            ties.leans.push(lean);
        }
        cut(ties).iter().zip(which).for_each(|(is, at)| is_in[*at] = *is);
    }

    /// What hangs together with something that was painted over, and nothing else. Small holes in it are
    /// of it.
    fn joined(&self, is_in: &mut [bool]) {
        let mut ahead: Vec<usize> = (0..is_in.len()).filter(|nth| self.painted[*nth] > 0).collect();
        let mut has = vec![false; is_in.len()];
        ahead.iter().for_each(|nth| has[*nth] = true);
        while let Some(nth) = ahead.pop() {
            for nth in beside(nth, self.w, is_in.len()) {
                if is_in[nth] && !has[nth] {
                    has[nth] = true;
                    ahead.push(nth);
                }
            }
        }
        is_in.copy_from_slice(&has);
        // an eye is no hole, and neither is what shines
        let most = has.iter().filter(|has| **has).count() / HOLE;
        let mut was = has;
        for first in 0..is_in.len() {
            if was[first] {
                continue;
            }
            let (mut hole, mut next, mut is_open) = (vec![first], 0, false);
            was[first] = true;
            while let Some(nth) = hole.get(next).copied() {
                next += 1;
                let (x, y) = (nth % self.w, nth / self.w);
                is_open |= x == 0 || y == 0 || x + 1 == self.w || y + 1 == self.h;
                is_open |= self.painted[nth] < 0 || !self.is_there(nth);
                for nth in beside(nth, self.w, is_in.len()) {
                    if !was[nth] {
                        was[nth] = true;
                        hole.push(nth);
                    }
                }
            }
            if !is_open && hole.len() <= most {
                hole.iter().for_each(|nth| is_in[*nth] = true);
            }
        }
    }

    /// How far each place is from those on a side, in pixels.
    fn far(&self, from: i8) -> Vec<f32> {
        let mut far: Vec<f32> =
            self.painted.iter().map(|side| if *side == from { 0.0 } else { f32::MAX }).collect();
        let mut go = |nth: usize, slots: [usize; 4]| {
            for slot in slots {
                if let Some(other) = self.slot(nth, slot) {
                    let step = if AROUND[slot].contains(&0) { 1.0 } else { 1.4 };
                    far[nth] = far[nth].min(far[other] + step);
                }
            }
        };
        (0..self.painted.len()).for_each(|nth| go(nth, [0, 1, 2, 3]));
        (0..self.painted.len()).rev().for_each(|nth| go(nth, [4, 5, 6, 7]));
        far
    }

    /// How large about it is what one painted over, in pixels: as far as it goes from one side to the
    /// other.
    fn size(&self, of: i8) -> f32 {
        let all = (0..self.painted.len()).filter(|nth| self.painted[*nth] == of);
        let (mut from, mut to) = ([usize::MAX; 2], [0; 2]);
        for nth in all {
            let at = [nth % self.w, nth / self.w];
            from = [0, 1].map(|side| from[side].min(at[side]));
            to = [0, 1].map(|side| to[side].max(at[side]));
        }
        let [x, y] = [0, 1].map(|side| to[side].saturating_sub(from[side]) as f32);
        x.hypot(y).max(self.w.max(self.h) as f32 * 0.04)
    }
}

/// Whether a piece is what is around a thing, as it goes along the sides of the picture.
pub fn is_ground(sight: &Sight, has: &[bool]) -> bool {
    if has.is_empty() {
        return false;
    }
    let (w, h) = (sight.w, sight.h);
    let across = (0..w).flat_map(|x| [x, (h - 1) * w + x]);
    let ends = across.chain((0..h).flat_map(|y| [y * w, y * w + w - 1]));
    ends.filter(|nth| has[*nth]).count() as f32 > GROUND * (2 * (w + h)) as f32
}

/// The thing that is painted over by the first ways and not by the others, each in places of the
/// picture, or that one `has` a piece of: what of the sight is of it. The more it `leans`, the more is
/// taken for it. `None` where there is nothing.
pub fn thing(sight: &Sight, ways: [&[Vec<At>]; 2], has: &[bool], leans: f32) -> Option<Vec<bool>> {
    let level = Level::new(sight, SMALL, ways, has);
    if !level.painted.iter().any(|side| *side > 0) {
        return None;
    }
    let (w, h, far, size) = (level.w, level.h, level.far(1), level.size(1));
    let all: Vec<usize> = (0..w * h).collect();
    let at_end = |nth: usize| {
        let (x, y) = (nth % w, nth / w);
        x == 0 || y == 0 || x + 1 == w || y + 1 == h
    };
    let is_ground = is_ground(sight, has);
    let farthest = far.iter().copied().filter(|far| *far < 1e9).fold(1.0, f32::max);
    // at first it is what was painted over, and what is around it is not
    let beside = if is_ground { 1.0 } else { size * 0.04 + 1.0 };
    let near = |nth: usize| (1.0 - far[nth] / beside).max(0.0);
    let beyond = |nth: usize| {
        if is_ground {
            return (far[nth] / farthest).powi(2) + 0.002;
        }
        let out = ((far[nth] / size - 0.25) * 2.0).clamp(0.0, 1.0);
        if at_end(nth) { out.max(0.1) * 4.0 } else { out + 0.002 }
    };
    let learn = |much: &dyn Fn(usize) -> f32| {
        let has = all.iter().filter(|nth| level.is_there(**nth));
        Learned::of(has.map(|nth| (level.colors[*nth], much(*nth))).filter(|(_, much)| *much > 0.0))
    };
    let mut own = learn(&near);
    let mut other = learn(&beyond);
    let lean = |own: &Learned, other: &Learned, color: Color| {
        let unseen = if is_ground { STANDS } else { UNSEEN };
        ((own.much(color) + UNSEEN) / (other.much(color) + unseen)).ln().clamp(-5.0, 5.0) + leans
    };
    let mut is_in = vec![false; w * h];
    for _ in 0..ROUNDS {
        // far from all that was painted over it has to be all the more like it
        let away = |nth: usize| match is_ground {
            true => 0.0,
            false => (far[nth] / size - 0.3).clamp(0.0, 2.0) * 1.5,
        };
        let was = is_in.clone();
        level.part(&all, &mut is_in, |nth| lean(&own, &other, level.colors[nth]) - away(nth));
        level.joined(&mut is_in);
        if was == is_in {
            break;
        }
        own = learn(&|nth| if is_in[nth] { 1.0 + 3.0 * near(nth) } else { 0.0 });
        other = learn(&|nth| if is_in[nth] { 0.0 } else { 1.0 });
    }
    Some(as_fine(sight, (is_in, [w, h]), (ways, has), |color| lean(&own, &other, color)))
}

/// What was found in a small picture as fine as the sight is: only its edge is looked for again.
fn as_fine(
    sight: &Sight,
    (mut is_in, mut size): (Vec<bool>, [usize; 2]),
    (ways, has): ([&[Vec<At>]; 2], &[bool]),
    lean: impl Fn(Color) -> f32,
) -> Vec<bool> {
    while size != [sight.w, sight.h] {
        let level =
            Level::new(sight, (2 * size[0].max(size[1])).min(sight.w.max(sight.h)), ways, has);
        let (w, h) = (level.w, level.h);
        is_in = (0..w * h).map(|nth| is_in[nth / w / 2 * size[0] + nth % w / 2]).collect();
        let edge = along_edge(&is_in, w, 2);
        let which: Vec<usize> =
            (0..w * h).filter(|nth| edge[*nth] || level.painted[*nth] != 0).collect();
        level.part(&which, &mut is_in, |nth| lean(level.colors[nth]));
        size = [w, h];
    }
    is_in
}

/// What of a piece goes with what of it is `gone`: what is like that, and not like the rest, the nearer
/// the more. The more it `leans`, the more goes.
pub fn less(sight: &Sight, piece: &[bool], gone: &[bool], leans: f32) -> Vec<bool> {
    let level = Level::new(sight, SMALL, [&[], &[]], gone);
    let (w, h, far, size) = (level.w, level.h, level.far(1), level.size(1));
    let all: Vec<usize> = (0..w * h).collect();
    let is_piece = |nth: usize| piece[nth / w * sight.h / h * sight.w + nth % w * sight.w / w];
    let learn = |much: &dyn Fn(usize) -> f32| {
        let has = all.iter().filter(|nth| level.is_there(**nth));
        Learned::of(has.map(|nth| (level.colors[*nth], much(*nth))).filter(|(_, much)| *much > 0.0))
    };
    let near = |nth: usize| (1.0 - far[nth] / (size * 0.3)).max(0.0);
    let (gone_before, gone) = (gone, learn(&near));
    let stays = learn(&|nth| if is_piece(nth) { 1.0 - near(nth) } else { 0.0 });
    let lean = |color: Color| {
        let (gone, stays) = (gone.much(color) + UNSEEN, stays.much(color) + UNSEEN);
        (gone / stays).ln().clamp(-3.0, 3.0) + leans
    };
    let mut is_gone = vec![false; w * h];
    level.part(&all, &mut is_gone, |nth| match is_piece(nth) {
        // what is not chosen is as good as gone
        false => 4.0,
        true => lean(level.colors[nth]) - (far[nth] / size - 0.5).clamp(0.0, 3.0) * 2.0,
    });
    let found = as_fine(sight, (is_gone, [w, h]), ([&[], &[]], gone_before), lean);
    // what is beside what is not chosen is easily parted anywhere: only what hangs together with it goes
    let mut out = vec![false; piece.len()];
    let mut ahead: Vec<usize> = (0..out.len()).filter(|nth| gone_before[*nth]).collect();
    while let Some(nth) = ahead.pop() {
        if piece[nth] && found[nth] && !out[nth] {
            out[nth] = true;
            ahead.extend(beside(nth, sight.w, out.len()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::base::Base;
    use crate::pixels::word;

    /// A flower of three colours on a ground that is one of leaves and one of earth.
    fn flower(x: usize, y: usize) -> [u8; 3] {
        let far = x.abs_diff(300).pow(2) + y.abs_diff(220).pow(2);
        match far {
            0..1600 => [90, 50, 30],
            1600..14400 if x < 300 => [240, 200, 40],
            1600..14400 => [230, 120, 50],
            _ if y < 330 => [60, 110, 60],
            _ => [110, 100, 120],
        }
    }

    fn sight() -> Sight {
        let (w, h) = (600, 420);
        let pixel = |nth: usize| {
            let by = ((nth * 7919) ^ (nth >> 3)) % 15;
            word(flower(nth % w, nth / w).map(|part| part.saturating_add(by as u8)), 255)
        };
        let of = (0..w * h).map(pixel).collect();
        Sight::new(Arc::new(Base::new(Pixels { w, h, of })), Map::SAME)
    }

    /// How many pixels are not as they are to be.
    fn wrong(found: &[bool], is_it: impl Fn(usize, usize) -> bool) -> usize {
        let all = found.iter().enumerate();
        all.filter(|(nth, is_in)| **is_in != is_it(nth % 600, nth / 600)).count()
    }

    fn is_flower(x: usize, y: usize) -> bool {
        x.abs_diff(300).pow(2) + y.abs_diff(220).pow(2) < 14400
    }

    #[test]
    fn what_is_painted_over_roughly_is_found_to_the_pixel() {
        let way = [vec![[215.0, 200.0], [300.0, 220.0], [380.0, 250.0]]];
        let found = thing(&sight(), [&way, &[]], &[], 0.0).unwrap();
        // the edge of it is 750 pixels long
        assert!(wrong(&found, is_flower) < 250, "{}", wrong(&found, is_flower));
        // without what is said not to be of it
        let not = vec![[285.0, 205.0], [300.0, 235.0], [315.0, 205.0]];
        let way = [vec![[215.0, 200.0], [225.0, 260.0]], vec![[380.0, 190.0], [380.0, 250.0]]];
        let found = thing(&sight(), [&way, &[not]], &[], 0.0).unwrap();
        assert!(!found[220 * 600 + 300] && found[220 * 600 + 220] && found[220 * 600 + 385]);
    }

    #[test]
    fn a_piece_of_it_is_enough() {
        let sight = sight();
        // one half without what is in the middle
        let is_half = |x: usize, y: usize| flower(x, y) == [240, 200, 40];
        let mut has: Vec<bool> = (0..600 * 420).map(|n| is_half(n % 600, n / 600)).collect();
        assert!(!is_ground(&sight, &has));
        for _ in 0..3 {
            has = thing(&sight, [&[], &[]], &has, 0.0).unwrap();
        }
        assert!(wrong(&has, is_flower) < 300, "{}", wrong(&has, is_flower));
    }

    #[test]
    fn what_is_around_a_thing_is_taken_without_it() {
        let sight = sight();
        let is_leaves = |x: usize, y: usize| y < 300 && !is_flower(x, y) && x < 500;
        let has: Vec<bool> = (0..600 * 420).map(|n| is_leaves(n % 600, n / 600)).collect();
        assert!(is_ground(&sight, &has));
        let found = thing(&sight, [&[], &[]], &has, 0.0).unwrap();
        assert!(found[310 * 600 + 20] && found[50 * 600 + 590], "there is more of it");
        let inside = (0..600 * 420).filter(|n| is_flower(n % 600, n / 600) && found[*n]).count();
        assert!(inside < 200, "{inside}");
    }

    #[test]
    fn what_goes_is_near_to_where_it_begins_and_like_it() {
        let sight = sight();
        // too much was chosen: a piece of the ground beside the flower
        let is_more = |x: usize, y: usize| (400..470).contains(&x) && (180..260).contains(&y);
        let all = (0..600 * 420).map(|nth| (nth % 600, nth / 600));
        let piece: Vec<bool> = all.map(|(x, y)| is_flower(x, y) || is_more(x, y)).collect();
        let mut gone = vec![false; piece.len()];
        (215..225).for_each(|y| gone[y * 600 + 440..][..10].fill(true));
        let gone = less(&sight, &piece, &gone, 0.0);
        let inside = (0..gone.len()).filter(|n| is_flower(n % 600, n / 600) && gone[*n]).count();
        assert!(inside < 100, "{inside} of the flower");
        let left = (0..gone.len()).filter(|n| {
            let (x, y) = (n % 600, n / 600);
            !is_flower(x, y) && piece[*n] && !gone[*n]
        });
        let left = left.count();
        assert!(left < 300, "{left} of what is too much");
        assert!(gone.iter().zip(&piece).all(|(gone, is_in)| !gone || *is_in));
    }

    #[test]
    fn nothing_is_no_thing() {
        assert!(thing(&sight(), [&[vec![[-5.0, -5.0]]], &[]], &[], 0.0).is_none());
        assert!(thing(&sight(), [&[], &[]], &[], 0.0).is_none());
        assert!(!is_ground(&sight(), &[]));
    }
}
