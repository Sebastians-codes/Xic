//! What a healing brush leaves where something was: the light of all that is around it, and in that
//! what is fine of another place, which is looked for as soon as the stroke is done. Pure.

use crate::draw::in_rows;
use crate::pixels::Pixels;
use crate::view::{At, View, sides};

/// The longer side of what is healed has no more pixels than that where its light is worked out.
pub const SMALL: f32 = 96.0;
/// So many more are around it, by which that light goes.
pub const AROUND: f32 = 8.0;

type Light = [f32; 3];

/// Parts of a picture as they are counted with, and whether they are known.
struct Known {
    w: usize,
    h: usize,
    of: Vec<Light>,
    is: Vec<bool>,
}

/// The light over what is healed: as large wherever it is seen from, so that it is always the same.
pub struct Field {
    view: View,
    w: usize,
    h: usize,
    /// With how much there is of the picture there, 0 to 1.
    of: Vec<[f32; 4]>,
}

fn lights(of: u32) -> Light {
    let [_, r, g, b] = of.to_be_bytes().map(f32::from);
    [r, g, b]
}

fn is_there(of: u32) -> bool {
    of >> 24 > 127
}

impl Field {
    /// The light over what is `gone` of a picture, seen with `view`. Where it is to get what is fine of
    /// another place, that one lies in `source`, and it is how much lighter than that it has to be.
    /// `None` where nothing is around it.
    pub fn of(view: View, below: &Pixels, source: Option<&Pixels>, gone: &[bool]) -> Option<Self> {
        let (w, h) = (below.w, below.h);
        let is = (0..w * h)
            .map(|nth| {
                let has = source.is_none_or(|source| is_there(source.of[nth]));
                !gone[nth] && is_there(below.of[nth]) && has
            })
            .collect();
        let of = (0..w * h)
            .map(|nth| {
                let from = source.map_or([0.0; 3], |source| lights(source.of[nth]));
                let own = lights(below.of[nth]);
                [0, 1, 2].map(|part| own[part] - from[part])
            })
            .collect();
        let mut known = Known { w, h, of, is };
        if !known.is.contains(&true) {
            return None;
        }
        // one pixel at the edge is no measure for all that is beside it
        known.calm(2);
        known.fill();
        let there = |nth: usize| if is_there(below.of[nth]) { 1.0 } else { 0.0 };
        let of = known.of.iter().enumerate().map(|(nth, [r, g, b])| [*r, *g, *b, there(nth)]);
        Some(Self { view, w, h, of: of.collect() })
    }

    /// At a place of the picture, between its own.
    pub fn at(&self, place: At) -> [f32; 4] {
        let [x, y] = self.view.shown(place).map(|v| v - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (over, down) = (x - left, y - top);
        let held = |v: f32, end: usize| v.clamp(0.0, (end - 1) as f32) as usize;
        let at = |x: f32, y: f32| self.of[held(y, self.h) * self.w + held(x, self.w)];
        let mix = |a: [f32; 4], b: [f32; 4], part: f32| {
            std::array::from_fn(|nth| a[nth] + (b[nth] - a[nth]) * part)
        };
        let row = |y: f32| mix(at(left, y), at(left + 1.0, y), over);
        mix(row(top), row(top + 1.0), down)
    }
}

impl Known {
    /// Each that is known the mean of those around it that are.
    fn calm(&mut self, far: usize) {
        let (w, h) = (self.w, self.h);
        let mut of = self.of.clone();
        for nth in (0..w * h).filter(|nth| self.is[*nth]) {
            let (x, y) = (nth % w, nth / w);
            let (mut sum, mut many) = ([0.0; 3], 0.0);
            for y in y.saturating_sub(far)..(y + far + 1).min(h) {
                for x in x.saturating_sub(far)..(x + far + 1).min(w) {
                    if self.is[y * w + x] {
                        let of = self.of[y * w + x];
                        sum = [0, 1, 2].map(|part| sum[part] + of[part]);
                        many += 1.0;
                    }
                }
            }
            of[nth] = sum.map(|sum| sum / many);
        }
        self.of = of;
    }

    /// Has what is not known go over from one side to the other without any edge: each is the mean of
    /// those beside it. Found in a smaller one first, so that few steps are enough.
    fn fill(&mut self) {
        let (w, h) = (self.w, self.h);
        let gone: Vec<usize> = (0..w * h).filter(|nth| !self.is[*nth]).collect();
        if gone.is_empty() {
            return;
        }
        let half = [w, h].map(|side| side.div_ceil(2));
        if half != [w, h] {
            let mut small = self.halved(half);
            small.fill();
            for nth in &gone {
                let at = [nth % w, nth / w].map(|v| (v as f32 + 0.5) / 2.0 - 0.5);
                self.of[*nth] = small.between(at);
            }
        }
        for step in 0..24 {
            let mut even = |nth: usize| {
                let (x, y) = (nth % w, nth / w);
                let beside = [
                    (x > 0).then(|| nth - 1),
                    (x + 1 < w).then(|| nth + 1),
                    (y > 0).then(|| nth - w),
                    (y + 1 < h).then(|| nth + w),
                ];
                let (mut sum, mut many) = ([0.0; 3], 0.0);
                for at in beside.into_iter().flatten() {
                    sum = [0, 1, 2].map(|part| sum[part] + self.of[at][part]);
                    many += 1.0;
                }
                if many > 0.0 {
                    self.of[nth] = sum.map(|sum| sum / many);
                }
            };
            // from both ends in turn, or what is at one of them gets further than the other
            match step % 2 {
                0 => gone.iter().for_each(|nth| even(*nth)),
                _ => gone.iter().rev().for_each(|nth| even(*nth)),
            }
        }
    }

    fn halved(&self, [w, h]: [usize; 2]) -> Self {
        let mut of = vec![[0.0; 3]; w * h];
        let mut many = vec![0.0f32; w * h];
        for nth in (0..self.of.len()).filter(|nth| self.is[*nth]) {
            let to = nth / self.w / 2 * w + nth % self.w / 2;
            of[to] = [0, 1, 2].map(|part| of[to][part] + self.of[nth][part]);
            many[to] += 1.0;
        }
        of.iter_mut().zip(&many).for_each(|(of, many)| *of = of.map(|sum| sum / many.max(1.0)));
        Self { w, h, of, is: many.iter().map(|many| *many > 0.0).collect() }
    }

    fn between(&self, [x, y]: At) -> Light {
        let held = |v: f32, end: usize| v.clamp(0.0, (end - 1) as f32);
        let (x, y) = (held(x, self.w), held(y, self.h));
        let (left, top) = (x as usize, y as usize);
        let (right, foot) = ((left + 1).min(self.w - 1), (top + 1).min(self.h - 1));
        let (over, down) = (x - left as f32, y - top as f32);
        let at = |x: usize, y: usize| self.of[y * self.w + x];
        [0, 1, 2].map(|part| {
            let row = |y: usize| at(left, y)[part] * (1.0 - over) + at(right, y)[part] * over;
            row(top) * (1.0 - down) + row(foot) * down
        })
    }
}

/// A piece of a picture in which one looks for what could stand where something is gone.
pub struct Search<'a> {
    pub of: &'a Pixels,
    /// What can't be taken: it is to be healed itself.
    pub gone: &'a [bool],
    /// What is to be filled now, in pixels of it, and those around that.
    hole: Vec<[i32; 2]>,
    ring: Vec<[i32; 2]>,
    /// How far the hole goes at most.
    long: f32,
    /// How rough it is around it.
    rough: f32,
}

/// So many of them, spread over all.
fn some(of: Vec<[i32; 2]>, most: usize) -> Vec<[i32; 2]> {
    let step = of.len().div_ceil(most).max(1);
    // not each time the same of each row
    of.into_iter().step_by(if step > 1 { step | 1 } else { 1 }).collect()
}

impl<'a> Search<'a> {
    /// `own` is what of it is to be filled.
    pub fn new(of: &'a Pixels, gone: &'a [bool], own: &[bool]) -> Option<Self> {
        let (w, h) = (of.w, of.h);
        let at = |nth: usize| [(nth % w) as i32, (nth / w) as i32];
        let hole: Vec<[i32; 2]> = (0..w * h).filter(|nth| own[*nth]).map(at).collect();
        let first = *hole.first()?;
        let [a, b] = hole.iter().fold([first; 2], |[a, b], at| {
            [[a[0].min(at[0]), a[1].min(at[1])], [b[0].max(at[0]), b[1].max(at[1])]]
        });
        let long = (b[0] - a[0]).max(b[1] - a[1]) + 1;
        let far = (long / 3).clamp(3, 24);
        // those that are beside it, by looking along the rows and then along the columns
        let near = {
            let held = |v: i32, end: usize| v.clamp(0, end as i32);
            let columns = held(a[0] - far, w) as usize..held(b[0] + far + 1, w) as usize;
            let mut across = vec![false; w * h];
            for [x, y] in &hole {
                let row = *y as usize * w;
                let (from, to) = (held(x - far, w) as usize, held(x + far + 1, w) as usize);
                across[row + from..row + to].fill(true);
            }
            let mut near = vec![false; w * h];
            for y in held(a[1] - far, h)..held(b[1] + far + 1, h) {
                for row in held(y - far, h)..held(y + far + 1, h) {
                    for x in columns.clone() {
                        near[y as usize * w + x] |= across[row as usize * w + x];
                    }
                }
            }
            near
        };
        let is_ring = |nth: &usize| near[*nth] && !gone[*nth] && is_there(of.of[*nth]);
        let ring: Vec<[i32; 2]> = (0..w * h).filter(is_ring).map(at).collect();
        if ring.len() < 8 {
            return None;
        }
        let (ring, hole) = (some(ring, 400), some(hole, 200));
        let mut search = Self { of, gone, hole, ring, long: long as f32, rough: 0.0 };
        search.rough = search.roughness(&search.ring, [0; 2])?;
        Some(search)
    }

    /// What is at a place, if it can be taken.
    fn at(&self, [x, y]: [i32; 2]) -> Option<Light> {
        let is_in = x >= 0 && y >= 0 && x < self.of.w as i32 && y < self.of.h as i32;
        let nth = is_in.then(|| y as usize * self.of.w + x as usize)?;
        (!self.gone[nth] && is_there(self.of.of[nth])).then(|| lights(self.of.of[nth]))
    }

    /// How far apart those places are in their light, so far beside where they are.
    fn roughness(&self, places: &[[i32; 2]], by: [i32; 2]) -> Option<f32> {
        let (mut sum, mut squares) = ([0.0; 3], 0.0);
        for at in places {
            let of = self.at([at[0] + by[0], at[1] + by[1]])?;
            sum = [0, 1, 2].map(|part| sum[part] + of[part]);
            squares += of.iter().map(|v| v * v).sum::<f32>();
        }
        let many = places.len() as f32;
        Some(squares / many - sum.iter().map(|sum| (sum / many).powi(2)).sum::<f32>())
    }

    /// How badly what is that far beside it would stand there. `None` where it can't be taken.
    fn apart(&self, by: [i32; 2]) -> Option<f32> {
        // what is in it is to be no rougher than what will be around it
        let rough = self.roughness(&self.hole, by)?;
        let (mut sum, mut squares, mut many) = ([0.0; 3], 0.0, 0.0);
        for at in &self.ring {
            let Some(from) = self.at([at[0] + by[0], at[1] + by[1]]) else { continue };
            let own = lights(self.of.of[at[1] as usize * self.of.w + at[0] as usize]);
            let off: Light = std::array::from_fn(|part| own[part] - from[part]);
            sum = [0, 1, 2].map(|part| sum[part] + off[part]);
            squares += off.iter().map(|v| v * v).sum::<f32>();
            many += 1.0;
        }
        if many < self.ring.len() as f32 * 0.6 {
            return None;
        }
        // that all of it is lighter or darker is made up for, and yet what is like it is better
        let mean: f32 = sum.iter().map(|sum| (sum / many).powi(2)).sum();
        let far = (by[0] as f32).hypot(by[1] as f32) / self.long;
        Some(squares / many - 0.85 * mean + 0.5 * (rough - self.rough).max(0.0) + far * 2.0)
    }

    /// The best of all that are no further than so many times as far as it is long: a few of them, the
    /// best first.
    pub fn all(&self, times: f32, step: i32) -> Vec<[i32; 2]> {
        let far = ((self.long * times) as i32 / step).max(1);
        let side = (2 * far + 1) as usize;
        let mut apart = vec![f32::MAX; side * side];
        in_rows(&mut apart, side, |first, part| {
            for (nth, apart) in part.iter_mut().enumerate() {
                let at = [nth % side, first + nth / side].map(|v| (v as i32 - far) * step);
                *apart = self.apart(at).unwrap_or(f32::MAX);
            }
        });
        let mut found: Vec<([i32; 2], f32)> = apart
            .iter()
            .enumerate()
            .filter(|(_, apart)| **apart < f32::MAX)
            .map(|(nth, apart)| ([nth % side, nth / side].map(|v| (v as i32 - far) * step), *apart))
            .collect();
        found.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut best: Vec<[i32; 2]> = Vec::new();
        for (at, _) in found {
            let is_new = |was: &[i32; 2]| (was[0] - at[0]).abs().max((was[1] - at[1]).abs()) > step;
            if best.iter().all(is_new) {
                best.push(at);
            }
            if best.len() == 4 {
                break;
            }
        }
        best
    }

    /// The best of those that are no more than `far` beside any of some.
    pub fn near(&self, some: &[[i32; 2]], far: i32) -> Option<[i32; 2]> {
        let around = some.iter().flat_map(|at| {
            (-far..=far).flat_map(move |y| (-far..=far).map(move |x| [at[0] + x, at[1] + y]))
        });
        let apart = around.filter_map(|at| Some((at, self.apart(at)?)));
        apart.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at)
    }
}

/// The piece of a picture so large in which one looks for it, where `long` pixels of it are to be seen
/// of what is healed: the sheet, and how it is seen there.
pub fn window(area: [At; 2], all: At, long: f32, times: f32) -> Option<([usize; 2], View)> {
    let side = sides(area).into_iter().fold(1.0, f32::max);
    let scale = (long / side).min(1.0);
    let more = side * (times + 1.0);
    let a = [0, 1].map(|nth| (area[0][nth] - more).floor().clamp(0.0, all[nth]));
    let b = [0, 1].map(|nth| (area[1][nth] + more).ceil().clamp(0.0, all[nth]));
    let size = [0, 1].map(|nth| ((b[nth] - a[nth]) * scale).round() as usize);
    (size[0] > 0 && size[1] > 0).then_some((size, View { scale, at: a }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    fn picture(w: usize, h: usize, of: impl Fn(usize, usize) -> u8) -> Pixels {
        let of = (0..w * h).map(|nth| word([of(nth % w, nth / w); 3], 255)).collect();
        Pixels { w, h, of }
    }

    fn hole(w: usize, h: usize, [a, b]: [[usize; 2]; 2]) -> Vec<bool> {
        (0..w * h)
            .map(|nth| (0..2).all(|n| (a[n]..b[n]).contains(&[nth % w, nth / w][n])))
            .collect()
    }

    #[test]
    fn light_goes_over_from_one_side_to_the_other() {
        let below = picture(60, 40, |x, _| (40 + x * 3) as u8);
        let gone = hole(60, 40, [[15, 10], [45, 30]]);
        let field = Field::of(View::PLAIN, &below, None, &gone).unwrap();
        for x in 16..44 {
            let [r, .., there] = field.at([x as f32 + 0.5, 20.5]);
            assert!((r - (40 + x * 3) as f32).abs() < 4.0 && there == 1.0, "{x}: {r}");
        }
        assert!(Field::of(View::PLAIN, &below, None, &[true; 60 * 40]).is_none());
    }

    #[test]
    fn what_goes_on_beside_it_is_found() {
        // stripes that stand 12 apart, with something over them
        let of = picture(120, 80, |x, _| if x % 12 < 4 { 220 } else { 60 });
        let gone = hole(120, 80, [[50, 30], [66, 44]]);
        let search = Search::new(&of, &gone, &gone).unwrap();
        let best = search.near(&search.all(3.0, 2), 1).unwrap();
        assert!(best[0] % 12 == 0 && best != [0, 0], "{best:?}");
        // never from what is to be gone itself
        assert!(best[0].abs() >= 16 || best[1].abs() >= 14, "{best:?}");
    }

    #[test]
    fn where_nothing_can_be_taken_nothing_is() {
        let of = picture(30, 20, |x, _| x as u8);
        let gone = hole(30, 20, [[2, 2], [28, 18]]);
        let search = Search::new(&of, &gone, &gone).unwrap();
        assert!(search.all(3.0, 1).is_empty());
        let (size, view) = window([[10.0; 2], [20.0; 2]], [400.0, 15.0], 5.0, 2.0).unwrap();
        assert_eq!((size, view.scale, view.at), ([25, 8], 0.5, [0.0, 0.0]));
    }
}
