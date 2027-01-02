//! What the wand finds: all that hangs together with a place, up to the next real edge. To each pixel
//! it knows how high an edge has to be crossed to get there, and from that by itself where to stop:
//! where going a little further gains the least. Pure.

use std::sync::Arc;

use crate::base::Base;
use crate::draw::in_rows;
use crate::mask::Map;
use crate::thing::Learned;
use crate::view::At;

/// How large a picture is at most in which it looks: the outline is fitted to all of the pixels after.
const ENOUGH: usize = 2000;
/// How finely it tells how high an edge is, and how high the highest is that it tells from others.
pub const LEVELS: usize = 1024;
const HIGHEST: f32 = 0.5;
/// How much another colour counts beside an edge: a sky goes from one blue into another and is one.
const DRIFT: f32 = 0.35;
/// How far apart two colours are that count as two.
const APART: f32 = 0.03;
/// How little more there is to get to right after something that ends clearly.
const CLEAR: f32 = 0.03;
/// And after one that ends somehow.
const ENDS: f32 = 0.2;
/// How many pixels tell enough of the colours there are, and how much more of one there may be in the rest
/// than in a piece that has it.
const MANY: usize = 20_000;
const RARE: f32 = 4.0;
/// Nowhere to get to.
pub const NEVER: u16 = u16::MAX;

/// A colour by its lightness and two that are of its hue, as far apart as the eye has them.
pub type Color = [f32; 3];

pub fn square(a: Color, b: Color) -> f32 {
    (0..3).map(|nth| (a[nth] - b[nth]) * (a[nth] - b[nth])).sum()
}

/// The same where light and shadow are to make less of a difference.
fn apart(a: Color, b: Color) -> f32 {
    let [light, across, down] = [0, 1, 2].map(|nth| a[nth] - b[nth]);
    0.25 * light * light + across * across + down * down
}

/// A picture as the wand looks at it.
pub struct Sight {
    /// What it is of, and where a place one points at is in that.
    pub of: Arc<Base>,
    pub map: Map,
    pub w: usize,
    pub h: usize,
    /// How many pixels of the picture one of these is wide.
    pub wide: f32,
    colors: Vec<Color>,
    /// How much another colour is there at once. Endless where there is nothing.
    edges: Vec<f32>,
}

/// How high an edge has to be crossed to get to each pixel, from somewhere.
pub struct Reach {
    pub of: Vec<u16>,
    /// How many are got to up to each level.
    many: Vec<usize>,
}

/// Oklab, its two colours counted twice.
pub fn colors(pixels: &[u32], w: usize) -> Vec<Color> {
    let light: [f32; 256] = std::array::from_fn(|part| {
        let part = part as f32 / 255.0;
        if part <= 0.040_45 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    });
    let mut out = vec![[0.0; 3]; pixels.len()];
    in_rows(&mut out, w, |first, part| {
        for (out, pixel) in part.iter_mut().zip(&pixels[first * w..]) {
            let [_, r, g, b] = pixel.to_be_bytes().map(|part| light[usize::from(part)]);
            let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
            let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
            let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
            *out = [
                0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
                2.0 * (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s),
                2.0 * (0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s),
            ];
        }
    });
    out
}

/// Each as those around it that are like it: grain goes, and an edge stays.
fn calmed(of: &[Color], w: usize, like: f32) -> Vec<Color> {
    let (h, sharp) = (of.len() / w, 1.0 / (like * like));
    let mut out = vec![[0.0; 3]; of.len()];
    in_rows(&mut out, w, |first, part| {
        for (row, line) in part.chunks_exact_mut(w).enumerate() {
            let y = first + row;
            for (x, out) in line.iter_mut().enumerate() {
                let own = of[y * w + x];
                let (mut sum, mut all) = ([0.0; 3], 0.0);
                for down in y.saturating_sub(2)..(y + 3).min(h) {
                    let from = x.saturating_sub(2);
                    let beside = &of[down * w + from..down * w + (x + 3).min(w)];
                    for (across, other) in beside.iter().enumerate() {
                        let off = [(from + across).abs_diff(x), down.abs_diff(y)];
                        let far = 1.0 + (off[0] * off[0] + off[1] * off[1]) as f32 * 0.3;
                        let unlike = square(own, *other) * sharp;
                        let much = 1.0 / (far * (1.0 + unlike * unlike));
                        all += much;
                        (0..3).for_each(|nth| sum[nth] += other[nth] * much);
                    }
                }
                *out = sum.map(|part| part / all);
            }
        }
    });
    out
}

fn edges(of: &[Color], pixels: &[u32], w: usize) -> Vec<f32> {
    let h = of.len() / w;
    let mut out = vec![0.0; of.len()];
    in_rows(&mut out, w, |first, part| {
        for (nth, out) in part.iter_mut().enumerate() {
            let (x, y) = (nth % w, first + nth / w);
            let at = |x: usize, y: usize| of[y * w + x];
            let across = square(at(x.saturating_sub(1), y), at((x + 1).min(w - 1), y));
            let down = square(at(x, y.saturating_sub(1)), at(x, (y + 1).min(h - 1)));
            *out = match pixels[y * w + x] >> 24 {
                0..40 => f32::INFINITY,
                _ => (across + down).sqrt(),
            };
        }
    });
    out
}

/// Each pixel beside one, as far as there are some.
pub fn beside(nth: usize, w: usize, all: usize) -> impl Iterator<Item = usize> {
    let x = nth % w;
    let around = [
        (x > 0).then(|| nth - 1),
        (x + 1 < w).then(|| nth + 1),
        nth.checked_sub(w),
        Some(nth + w).filter(|below| *below < all),
    ];
    around.into_iter().flatten()
}

impl Sight {
    /// Takes its time.
    pub fn new(of: Arc<Base>, map: Map) -> Self {
        let (from, wide) = of.up_to(ENOUGH);
        let (w, h) = (from.w, from.h);
        let calm = calmed(&colors(&from.of, w), w, 0.06);
        let calm = calmed(&calm, w, 0.05);
        let edges = edges(&calm, &from.of, w);
        Self { map, w, h, wide, colors: calm, edges, of }
    }

    /// The pixel one points at. `None` where there is nothing.
    pub fn pixel(&self, at: At) -> Option<usize> {
        let [x, y] = self.map.at(at).map(|v| (v / self.wide).floor());
        let is_in = x >= 0.0 && y >= 0.0 && x < self.w as f32 && y < self.h as f32;
        let nth = is_in.then(|| y as usize * self.w + x as usize)?;
        self.is_there(nth).then_some(nth)
    }

    pub fn is_there(&self, nth: usize) -> bool {
        self.edges[nth].is_finite()
    }

    /// The same way with a place for each pixel it goes over.
    pub fn finely(&self, way: &[At]) -> Vec<At> {
        let mut all: Vec<At> = way.first().copied().into_iter().collect();
        for two in way.windows(2) {
            let [a, b] = [two[0], two[1]].map(|at| self.map.at(at));
            let steps = ((b[0] - a[0]).hypot(b[1] - a[1]) / self.wide).ceil().clamp(1.0, 9000.0);
            let place = |step: f32| {
                [0, 1].map(|side| two[0][side] + (two[1][side] - two[0][side]) * step / steps)
            };
            all.extend((1..=steps as usize).map(|step| place(step as f32)));
        }
        all
    }

    /// All pixels below a way.
    pub fn along(&self, way: &[At]) -> Vec<usize> {
        let mut all: Vec<usize> =
            self.finely(way).into_iter().filter_map(|at| self.pixel(at)).collect();
        all.dedup();
        all
    }

    /// The colours that are in some pixels, those that are alike once.
    fn kinds(&self, from: impl Iterator<Item = usize>) -> Vec<Color> {
        let mut all: Vec<Color> = Vec::new();
        for color in from.map(|nth| self.colors[nth]) {
            if all.len() < 40 && all.iter().all(|has| square(*has, color) > APART * APART) {
                all.push(color);
            }
        }
        all
    }

    /// The pixels up to `far` from one, to each side.
    fn around(&self, nth: usize, far: usize) -> impl Iterator<Item = usize> {
        let ([x, y], [w, h]) = ([nth % self.w, nth / self.w], [self.w, self.h]);
        let rows = y.saturating_sub(far)..(y + far + 1).min(h);
        rows.flat_map(move |y| {
            (x.saturating_sub(far)..(x + far + 1).min(w)).map(move |x| y * w + x)
        })
    }

    /// From some pixels to all others. Nothing is crossed where nothing is.
    pub fn reach(&self, from: &[usize]) -> Reach {
        let all = self.w * self.h;
        let kinds = self.kinds(
            from.iter().flat_map(|nth| self.around(*nth, 1)).filter(|nth| self.is_there(*nth)),
        );
        // as much as there is of it where one points at is no edge there, but what it is made of
        let mut grain: Vec<f32> =
            from.iter().flat_map(|nth| self.around(*nth, 3)).map(|nth| self.edges[nth]).collect();
        let middle = grain.len() / 2;
        let grain = match grain.is_empty() {
            true => 0.0,
            false => *grain.select_nth_unstable_by(middle, f32::total_cmp).1,
        };
        let mut costs = vec![0u16; all];
        in_rows(&mut costs, self.w, |first, part| {
            for (nth, cost) in (first * self.w..).zip(part) {
                let unlike = |kind: &Color| apart(*kind, self.colors[nth]);
                let unlike = kinds.iter().map(unlike).fold(f32::MAX, f32::min).sqrt();
                let much = (self.edges[nth] - grain).max(DRIFT * (unlike - 0.01)).max(0.0);
                *cost = match self.is_there(nth) {
                    true => ((much / HIGHEST * LEVELS as f32) as usize).min(LEVELS - 1) as u16,
                    false => NEVER,
                };
            }
        });
        let mut of = vec![NEVER; all];
        let mut ahead = vec![Vec::new(); LEVELS];
        from.iter().for_each(|nth| of[*nth] = 0);
        ahead[0] = from.to_vec();
        for level in 0..LEVELS {
            while let Some(nth) = ahead[level].pop() {
                for nth in beside(nth, self.w, all) {
                    if of[nth] == NEVER && costs[nth] != NEVER {
                        let to = usize::from(costs[nth]).max(level);
                        of[nth] = to as u16;
                        ahead[to].push(nth);
                    }
                }
            }
        }
        Reach::of(of)
    }

    /// What is got to up to a `level`.
    pub fn piece(&self, reach: &Reach, level: u16) -> Vec<bool> {
        reach.of.iter().map(|of| *of <= level).collect()
    }

    /// That and what has the colours of it anywhere else. One that it has only here and there, and that
    /// all the rest is made of, is none of them.
    pub fn everywhere(&self, reach: &Reach, level: u16) -> Vec<bool> {
        let mut is_in = self.piece(reach, level);
        // as many as tell enough
        let many = reach.up_to(level);
        let some = |is_own: bool, many: usize| {
            let all = (0..is_in.len()).filter(move |nth| reach.of[*nth] != NEVER);
            all.filter(move |nth| (reach.of[*nth] <= level) == is_own).step_by((many / MANY).max(1))
        };
        let kinds = self.kinds(some(true, many));
        let learned =
            |is_own, many| Learned::of(some(is_own, many).map(|nth| (self.colors[nth], 1.0)));
        let (own, other) = (learned(true, many), learned(false, is_in.len() - many));
        let near = 0.02 + f32::from(level) / LEVELS as f32 * HIGHEST * 0.5;
        in_rows(&mut is_in, self.w, |first, part| {
            for (nth, is_in) in (first * self.w..).zip(part) {
                let color = self.colors[nth];
                let is_like = |kind: &Color| square(*kind, color) <= near * near;
                // what is next to what was pointed at, and is not it, was looked at before
                *is_in |= reach.of[nth] != NEVER
                    && kinds.iter().any(is_like)
                    && own.much(color) * RARE > other.much(color);
            }
        });
        is_in
    }

    /// What is surely the same as what is around some pixels, and no more than so many steps away.
    pub fn nearest(&self, reach: &Reach, from: &[usize], far: usize) -> Vec<bool> {
        let to = reach.best() / 2;
        let mut is_in = vec![false; self.w * self.h];
        let mut ahead = from.to_vec();
        ahead.iter().for_each(|nth| is_in[*nth] = true);
        for _ in 0..far {
            for nth in std::mem::take(&mut ahead) {
                for nth in beside(nth, self.w, is_in.len()) {
                    if !is_in[nth] && reach.of[nth] <= to {
                        is_in[nth] = true;
                        ahead.push(nth);
                    }
                }
            }
        }
        is_in
    }

    /// The same without the specks that are only grain: what is as small, but stands out, is not.
    pub fn filled(&self, is_in: &mut [bool], reach: &Reach, level: u16) {
        let (all, many) = (is_in.len(), is_in.iter().filter(|is_in| **is_in).count());
        let most = (many / 500).max(6);
        let weak = u32::from(level) * 2 + 24;
        let mut was = vec![false; all];
        let mut hole = Vec::new();
        for first in 0..all {
            if is_in[first] || was[first] {
                continue;
            }
            hole.clear();
            hole.push(first);
            was[first] = true;
            let (mut next, mut highest) = (0, 0);
            while let Some(nth) = hole.get(next).copied() {
                next += 1;
                highest = highest.max(u32::from(reach.of[nth]));
                for nth in beside(nth, self.w, all) {
                    if !is_in[nth] && !was[nth] {
                        was[nth] = true;
                        hole.push(nth);
                    }
                }
            }
            if hole.len() <= 2 || hole.len() <= most && highest <= weak {
                hole.iter().for_each(|nth| is_in[*nth] = true);
            }
        }
    }
}

/// How much more is got to by going a little further than a level, and how far off that is from a
/// middling edge, which is what is mostly meant.
fn gains(many: &[usize], level: usize) -> (f32, f32) {
    let (own, next) = (many[level].max(1), (level * 21 / 20 + 8).min(LEVELS - 1));
    let more = (many[next] - many[level]) as f32 / own as f32;
    let off = ((level + 4) as f32 / 45.0).ln();
    (4.0 * (1.0 + more).ln(), off * off / 1.62)
}

impl Reach {
    fn of(of: Vec<u16>) -> Self {
        let mut many = vec![0; LEVELS];
        for level in of.iter().filter(|level| **level != NEVER) {
            many[usize::from(*level)] += 1;
        }
        (1..LEVELS).for_each(|level| many[level] += many[level - 1]);
        Self { of, many }
    }

    /// How many pixels are got to up to a level.
    pub fn up_to(&self, level: u16) -> usize {
        self.many[usize::from(level).min(LEVELS - 1)]
    }

    /// Without what is nearer to something else.
    pub fn against(self, other: &Self) -> Self {
        let nearer = |(own, other): (u16, &u16)| if own < *other { own } else { NEVER };
        Self::of(self.of.into_iter().zip(&other.of).map(nearer).collect())
    }

    /// Where to stop: where a little more gains the least, as long as it is neither next to nothing nor
    /// as good as everything.
    pub fn best(&self) -> u16 {
        let all = self.of.len() as f32;
        let gains = |level: usize| match self.many[level] {
            own if own < 24 || own as f32 > all * 0.985 => f32::MAX,
            _ => {
                let (more, off) = gains(&self.many, level);
                more + off
            }
        };
        let best = (2..600).min_by(|a, b| gains(*a).total_cmp(&gains(*b)));
        best.map_or(0, |level| level as u16)
    }

    /// The next place to stop after a level where there is clearly more of it, if there is one that ends
    /// as clearly.
    pub fn next(&self, level: u16) -> Option<u16> {
        let (own, all) = (self.up_to(level) as f32, self.of.len() as f32);
        let is_more = |level: &usize| {
            let many = self.many[*level] as f32;
            many > own * 1.25 && many < all * 0.8 && gains(&self.many, *level).0 <= CLEAR
        };
        let sum = |level: usize| {
            let (more, off) = gains(&self.many, level);
            more + off
        };
        let levels = (usize::from(level) + 1..600).filter(is_more);
        levels.min_by(|a, b| sum(*a).total_cmp(&sum(*b))).map(|level| level as u16)
    }

    /// Whether what is got to up to a level ends there as one sees it.
    pub fn ends_at(&self, level: u16) -> bool {
        gains(&self.many, usize::from(level)).0 <= ENDS
    }
}

/// How far that is as one slides it, 1 to 100: by little where little makes a difference.
pub fn level(slid: i16) -> u16 {
    match slid {
        100.. => LEVELS as u16 - 1,
        _ => (i32::from(slid) * i32::from(slid) * 64 / 1000) as u16,
    }
}

/// The nearest to a level that one can slide it to.
pub fn slid(at: u16) -> i16 {
    (1..100).min_by_key(|slid| level(*slid).abs_diff(at)).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{Pixels, word};

    const SIZE: [usize; 2] = [240, 160];

    /// A picture by what is at each place, all of it a little uneven.
    fn sight(of: impl Fn(usize, usize) -> u32) -> Sight {
        let [w, h] = SIZE;
        let pixel = |nth: usize| {
            let by = ((nth * 7919) ^ (nth >> 3)) % 9;
            let [alpha, rgb @ ..] = of(nth % w, nth / w).to_be_bytes();
            word(rgb.map(|part| (usize::from(part) + by).saturating_sub(4).min(255) as u8), alpha)
        };
        let of = (0..w * h).map(pixel).collect();
        Sight::new(Arc::new(Base::new(Pixels { w, h, of })), Map::SAME)
    }

    /// A sky that goes from one blue into another, a sun in it, and land from row 100 on.
    fn land(x: usize, y: usize) -> u32 {
        let (from_sun, blue) = (x.abs_diff(180).pow(2) + y.abs_diff(40).pow(2), y as u8 / 2);
        match y {
            _ if from_sun < 20 * 20 => word([250, 230, 150], 255),
            0..100 => word([60 + blue, 120 + blue, 225], 255),
            _ => word([70, 90, 50], 255),
        }
    }

    fn found(sight: &Sight, at: At) -> Vec<bool> {
        let reach = sight.reach(&sight.along(&[at]));
        let mut is_in = sight.piece(&reach, reach.best());
        sight.filled(&mut is_in, &reach, reach.best());
        is_in
    }

    /// How many are not as they are to be, but for those right at an edge.
    fn wrong(is_in: &[bool], is_it: impl Fn(usize, usize) -> bool) -> usize {
        let [w, h] = SIZE;
        let is_clear = |x: usize, y: usize| {
            let rows = y.saturating_sub(1)..(y + 2).min(h);
            let own = is_it(x, y);
            rows.into_iter()
                .all(|y| (x.saturating_sub(1)..(x + 2).min(w)).all(|x| is_it(x, y) == own))
        };
        let all = (0..w * h).map(|nth| (nth, nth % w, nth / w));
        all.filter(|(nth, x, y)| is_clear(*x, *y) && is_in[*nth] != is_it(*x, *y)).count()
    }

    #[test]
    fn it_stops_by_itself_where_something_else_begins() {
        let sight = sight(land);
        let is_sun = |x: usize, y: usize| x.abs_diff(180).pow(2) + y.abs_diff(40).pow(2) < 400;
        for at in [[20.0, 5.0], [100.0, 90.0], [230.0, 40.0]] {
            let wrong = wrong(&found(&sight, at), |x, y| y < 100 && !is_sun(x, y));
            // the edge of the sun alone is more than a hundred long
            assert!(wrong < 40, "{at:?}: {wrong}");
        }
        assert_eq!(wrong(&found(&sight, [180.0, 40.0]), is_sun), 0);
        assert_eq!(wrong(&found(&sight, [30.0, 150.0]), |_, y| y >= 100), 0);
    }

    #[test]
    fn it_goes_nowhere_where_nothing_is() {
        let sight = sight(|x, _| word([90; 3], if (100..140).contains(&x) { 0 } else { 255 }));
        assert_eq!(sight.pixel([120.0, 20.0]), None);
        assert_eq!(sight.pixel([-1.0, 20.0]), None);
        let reach = sight.reach(&sight.along(&[[20.0, 20.0]]));
        let all = sight.everywhere(&reach, LEVELS as u16 - 1);
        assert_eq!(wrong(&all, |x, _| x < 100), 0, "however far it reaches, and everywhere");
    }

    #[test]
    fn what_is_nearer_to_something_else_is_that() {
        // no more than a hint of an edge between them
        let sight = sight(|x, _| word(if x < 120 { [90; 3] } else { [104; 3] }, 255));
        let reach = |at: At| sight.reach(&sight.along(&[at]));
        let own = reach([10.0, 80.0]).against(&reach([230.0, 80.0]));
        let found = sight.piece(&own, LEVELS as u16 - 1);
        let many = found.iter().filter(|is_in| **is_in).count();
        let half = SIZE[0] * SIZE[1] / 2;
        assert!(many.abs_diff(half) < half / 20, "{many} of {half}");
    }

    #[test]
    fn a_colour_that_is_only_here_and_there_in_it_is_not_taken_elsewhere() {
        // two lawns with some earth in them that goes over into the green, and a field of earth
        let earth = word([150, 110, 70], 255);
        let sight = sight(|x, y| match (x, y) {
            (0..90, _) if x.abs_diff(40).pow(2) + y.abs_diff(80).pow(2) < 64 => earth,
            (0..90, _) | (110..140, _) => word([60, 130, 50], 255),
            (160.., _) => earth,
            _ => word([30, 30, 40], 255),
        });
        let reach = sight.reach(&sight.along(&[[20.0, 20.0], [40.0, 80.0]]));
        let found = sight.everywhere(&reach, 20);
        // the rim of the earth is some of both
        let wrong = wrong(&found, |x, _| x < 90 || (110..140).contains(&x));
        assert!(wrong < 60, "{wrong}");
    }

    #[test]
    fn what_was_slid_is_found_again() {
        // the lowest are so near to each other that some are the same
        for nth in 12..100 {
            assert_eq!(slid(level(nth)), nth);
        }
        assert_eq!(level(100), LEVELS as u16 - 1);
        assert!((1..100).contains(&slid(0)) && (1..100).contains(&slid(1000)));
    }
}
