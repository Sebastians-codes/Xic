//! A picture to work on: seen at any size, and made over as it lies. Pure.

use std::sync::Arc;

use crate::about::About;
use crate::draw::Sheet;
use crate::pixels::{Pixels, word};
use crate::shape::Shape;
use crate::tune::sharpened;
use crate::view::{Area, At, View};

/// A picture, and smaller ones of it for when it is seen from far.
pub struct Base {
    /// Each half as large as the one before.
    levels: Vec<Pixels>,
    /// How often the first of them was halved already: one that is only looked at while something
    /// moves does without the largest.
    halved: usize,
    size: At,
    /// What its file tells beside the pixels, and that file where it can be had again from there.
    pub about: About,
    from: Option<Arc<[u8]>>,
    /// It is a photo, and what is made of it is saved as one.
    pub is_photo: bool,
}

/// How good it has to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    /// It moves.
    Quick,
    Still,
    /// For a file: one that is made larger is smooth, where on the screen one wants to count pixels.
    Done,
}

impl std::fmt::Debug for Base {
    /// As large as it is, and not each of its pixels.
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [w, h] = self.size();
        write!(to, "Base({w} × {h})")
    }
}

impl Base {
    pub fn new(picture: Pixels) -> Self {
        let size = [picture.w as f32, picture.h as f32];
        Self::of(picture, 0, size)
    }

    fn of(picture: Pixels, halved: usize, size: At) -> Self {
        let mut levels = vec![picture];
        while let Some(last) = levels.last().filter(|last| last.w.max(last.h) > 256) {
            let half = last.halved();
            levels.push(half);
        }
        Self { levels, halved, size, about: About::default(), from: None, is_photo: false }
    }

    /// A picture as it was read from a file with those bytes.
    pub fn read(picture: Pixels, bytes: Vec<u8>, is_photo: bool) -> Self {
        let about = About::of(&bytes);
        // the others can only be read where they lie
        let heads: [&[u8]; 3] = [b"\x89PNG", &[0xff, 0xd8], b"RIFF"];
        let from = heads.iter().any(|head| bytes.starts_with(head)).then(|| bytes.into());
        Self { about, from, is_photo, ..Self::new(picture) }
    }

    /// A file of it from which the same can be had again.
    pub fn file(&self) -> Option<Arc<[u8]>> {
        let made = || Some(self.about.into_png(self.levels[0].png()?).into());
        self.from.clone().or_else(made)
    }

    pub fn size(&self) -> At {
        self.size
    }

    /// All of it, in its own pixels.
    pub fn area(&self) -> Area {
        [[0.0; 2], self.size]
    }

    /// The largest there is of it, and how many pixels of the picture one of its is wide.
    pub fn whole(&self) -> (&Pixels, f32) {
        (&self.levels[0], (1 << self.halved) as f32)
    }

    /// A very small one, which tells what it is like.
    pub fn small(&self) -> &Pixels {
        &self.levels[self.levels.len() - 1]
    }

    /// The largest there is of it of which no side is longer than `most`, and how many pixels of the
    /// picture one of its is wide.
    pub fn up_to(&self, most: usize) -> (&Pixels, f32) {
        let fits = |level: &Pixels| level.w.max(level.h) <= most;
        let nth = self.levels.iter().position(fits).unwrap_or(self.levels.len() - 1);
        (&self.levels[nth], (1 << (self.halved + nth)) as f32)
    }

    /// The pixel at a place.
    pub fn pixel(&self, at: At) -> u32 {
        let (whole, wide) = self.whole();
        whole.nearest(at[0] / wide, at[1] / wide)
    }

    /// What is seen at a place where a pixel of the picture is `scale` wide.
    pub fn seen(&self, at: At, scale: f32, care: Care) -> u32 {
        let level = self.level(scale);
        let wide = (1 << (self.halved + level)) as f32;
        let (from, [x, y]) = (&self.levels[level], at.map(|v| v / wide));
        match care {
            Care::Done if scale >= 1.0 => from.curved(x, y),
            _ => from.between(x, y),
        }
    }

    /// The same as it lies in `shape`, and so much sharper. Where it is seen at `scale` while it is
    /// turned, it is made no larger than that takes.
    pub fn made_over(&self, shape: Shape, sharp: i16, scale: Option<f32>) -> Self {
        let level = scale.map_or(0, |scale| self.level(scale));
        let from = &self.levels[level];
        let wide = (1 << (self.halved + level)) as f32;
        let size = shape.size(self.size);
        let [w, h] = size.map(|side| (side / wide).ceil().max(1.0) as usize);
        let (is_rough, lies) = (scale.is_some(), shape.lies(self.size));
        let mut out = Pixels::clear(w, h);
        if shape.is_plain() {
            out.of.clone_from(&from.of);
        } else {
            Sheet { w, h, of: &mut out.of }.in_rows(|first, part| {
                for (row, pixels) in part.chunks_exact_mut(w).enumerate() {
                    for (column, pixel) in pixels.iter_mut().enumerate() {
                        let at = [column, first + row].map(|at| (at as f32 + 0.5) * wide);
                        let [x, y] = lies.back.at(at).map(|at| at / wide);
                        *pixel = match () {
                            // each of its pixels is one of those
                            () if shape.is_even() => from.held(x, y),
                            () if is_rough => from.between(x, y),
                            () => from.curved(x, y),
                        };
                    }
                }
            });
        }
        if sharp != 0 {
            out = sharpened(&out, sharp);
        }
        Self::of(out, self.halved + level, size)
    }

    fn level(&self, scale: f32) -> usize {
        let halved = (1.0 / scale.min(1.0)).log2() as usize;
        halved.saturating_sub(self.halved).min(self.levels.len() - 1)
    }

    /// Lays it down as `view` has it.
    pub fn lay(&self, sheet: &mut Sheet<'_>, view: View, care: Care) {
        let w = sheet.w;
        sheet.in_rows(|first, part| self.rows(part, w, first, view, care));
    }

    fn rows(&self, part: &mut [u32], w: usize, first: usize, view: View, care: Care) {
        let level = if care == Care::Quick { self.level(view.scale) } else { 0 };
        let from = &self.levels[level];
        let wide = (1 << (self.halved + level)) as f32;
        // pixels of that level for one of the sheet
        let step = 1.0 / view.scale / wide;
        let begin = view.at.map(|v| v / wide);
        if step > 1.0 && care != Care::Quick {
            return shrunk(from, part, w, first, (begin, step));
        }
        let is_even = step == 1.0 && begin.iter().all(|v| v.fract() == 0.0);
        // near enough to count its pixels, one sees them as they are
        let is_plain = is_even || view.scale >= 2.0 && care != Care::Done;
        for (row, out) in part.chunks_exact_mut(w).enumerate() {
            let y = begin[1] + ((first + row) as f32 + 0.5) * step;
            for (column, out) in out.iter_mut().enumerate() {
                let x = begin[0] + (column as f32 + 0.5) * step;
                *out = match is_plain {
                    true => from.nearest(x, y),
                    false if care == Care::Done => from.curved(x, y),
                    false => from.between(x, y),
                };
            }
        }
    }
}

/// Each pixel the mean of all those it stands for.
fn shrunk(from: &Pixels, part: &mut [u32], w: usize, first: usize, (begin, step): (At, f32)) {
    // for a place of the sheet, the pixels it stands for and how much of each
    let share = |place: usize, begin: f32, end: usize| {
        let a = begin + place as f32 * step;
        let (a, b) = (a.max(0.0), (a + step).min(end as f32));
        let (from, to) = (a.floor().max(0.0) as usize, b.ceil().max(0.0) as usize);
        (from..to.min(end))
            .map(|at| (at, (b.min(at as f32 + 1.0) - a.max(at as f32)).max(0.0) / step))
            .collect::<Vec<_>>()
    };
    let columns: Vec<_> = (0..w).map(|x| share(x, begin[0], from.w)).collect();
    for (row, out) in part.chunks_exact_mut(w).enumerate() {
        let rows = share(first + row, begin[1], from.h);
        for (out, columns) in out.iter_mut().zip(&columns) {
            let mut sums = [0f32; 4];
            for &(y, high) in &rows {
                let line = &from.of[y * from.w..][..from.w];
                for &(x, wide) in columns {
                    let [alpha, r, g, b] = line[x].to_be_bytes().map(f32::from);
                    let seen = alpha * high * wide;
                    sums[0] += seen;
                    sums[1] += r * seen;
                    sums[2] += g * seen;
                    sums[3] += b * seen;
                }
            }
            let [alpha, rgb @ ..] = sums;
            // at its edge a pixel stands for less than all of one: that much is seen through it
            *out = match alpha > 0.0 {
                true => {
                    word(rgb.map(|sum| (sum / alpha + 0.5) as u8), (alpha + 0.5).min(255.0) as u8)
                }
                false => 0,
            };
        }
    }
}

impl Pixels {
    fn has(&self, x: f32, y: f32) -> bool {
        x >= 0.0 && y >= 0.0 && x < self.w as f32 && y < self.h as f32
    }

    /// The pixel a place is in; clear outside.
    pub fn nearest(&self, x: f32, y: f32) -> u32 {
        if self.has(x, y) { self.of[y as usize * self.w + x as usize] } else { 0 }
    }

    /// The pixel a place is in, or the nearest at the edge.
    fn held(&self, x: f32, y: f32) -> u32 {
        let at = |v: f32, end: usize| (v.max(0.0) as usize).min(end - 1);
        self.of[at(y, self.h) * self.w + at(x, self.w)]
    }

    /// What is between the four pixels around a place; clear outside.
    pub fn between(&self, x: f32, y: f32) -> u32 {
        if !self.has(x, y) {
            return 0;
        }
        let side = |at: f32, end: usize| {
            let at = (at - 0.5).clamp(0.0, (end - 1) as f32);
            let first = at as usize;
            (first, (first + 1).min(end - 1), ((at - first as f32) * 256.0) as u32)
        };
        let ((left, right, over), (top, foot, down)) = (side(x, self.w), side(y, self.h));
        let at = |x: usize, y: usize| self.of[y * self.w + x];
        let head = blend(at(left, top), at(right, top), over);
        blend(head, blend(at(left, foot), at(right, foot), over), down)
    }

    /// The same through sixteen pixels: as sharp as it was, where [`Pixels::between`] is a little
    /// softer. At the edge it goes on as it ends.
    fn curved(&self, x: f32, y: f32) -> u32 {
        // how much each of four in a row counts for a place `t` behind the second
        let shares = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            [
                -0.5 * t3 + t2 - 0.5 * t,
                1.5 * t3 - 2.5 * t2 + 1.0,
                -1.5 * t3 + 2.0 * t2 + 0.5 * t,
                0.5 * t3 - 0.5 * t2,
            ]
        };
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (across, down) = (shares(x - left), shares(y - top));
        let held = |at: f32, end: usize| at.clamp(0.0, (end - 1) as f32) as usize;
        let columns = [0, 1, 2, 3].map(|nth| held(left + nth as f32 - 1.0, self.w));
        let (mut sums, mut all) = ([0f32; 3], 0f32);
        for (nth, high) in down.into_iter().enumerate() {
            let line = &self.of[held(top + nth as f32 - 1.0, self.h) * self.w..][..self.w];
            for (column, wide) in columns.into_iter().zip(across) {
                let [alpha, rgb @ ..] = line[column].to_be_bytes().map(f32::from);
                let seen = alpha * high * wide;
                all += seen;
                sums.iter_mut().zip(rgb).for_each(|(sum, part)| *sum += part * seen);
            }
        }
        if all < 0.5 {
            return 0;
        }
        word(
            sums.map(|sum| (sum / all + 0.5).clamp(0.0, 255.0) as u8),
            (all + 0.5).min(255.0) as u8,
        )
    }
}

/// So many parts of 256 of `b`, the rest `a`; two of their bytes at a time.
fn blend(a: u32, b: u32, part: u32) -> u32 {
    const TWO: u32 = 0x00ff_00ff;
    let mix = |a: u32, b: u32| (((a & TWO) * (256 - part) + (b & TWO) * part) >> 8) & TWO;
    mix(a, b) | mix(a >> 8, b >> 8) << 8
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::shape::Turn;

    /// Stripes a pixel wide: nothing in them is the same as its neighbour.
    pub fn striped(w: usize, h: usize) -> Base {
        let of = (0..w * h)
            .map(|at| if (at % w).is_multiple_of(2) { word([0; 3], 255) } else { u32::MAX });
        Base::new(Pixels { w, h, of: of.collect() })
    }

    #[test]
    fn from_far_it_is_the_mean_of_what_is_there() {
        let base = striped(600, 400);
        let view = View::fitting(base.area(), [300.0, 200.0]);
        for care in [Care::Quick, Care::Still, Care::Done] {
            let mut of = vec![0; 300 * 200];
            base.lay(&mut Sheet { w: 300, h: 200, of: &mut of }, view, care);
            let grey = of[100 * 300 + 150].to_be_bytes();
            assert!(grey[0] == 255 && (120..=136).contains(&grey[1]), "{grey:?}");
        }
        // and where there is no picture there is nothing
        let mut of = vec![1; 300 * 300];
        let view = View::fitting(base.area(), [300.0, 300.0]);
        base.lay(&mut Sheet { w: 300, h: 300, of: &mut of }, view, Care::Still);
        assert!(of[..300].iter().all(|pixel| *pixel == 0) && of[150 * 300] != 0);
    }

    #[test]
    fn a_quarter_loses_no_pixel() {
        let of = (0..35).map(|at| word([at as u8; 3], 255)).collect();
        let base = Base::new(Pixels { w: 7, h: 5, of });
        let right = Shape::default().turned(Turn::Right);
        let turned = base.made_over(right, 0, None);
        let (whole, _) = turned.whole();
        assert_eq!((whole.w, whole.h), (5, 7));
        assert_eq!(
            whole.of[..5].iter().map(|pixel| pixel & 0xff).collect::<Vec<_>>(),
            [28, 21, 14, 7, 0]
        );
        let back = turned.made_over(right.turned(Turn::Right).turned(Turn::Right), 0, None);
        assert_eq!(back.whole().0, base.whole().0);
    }

    #[test]
    fn one_made_over_for_a_look_lies_where_the_whole_one_does() {
        // dark above, light below, with the edge in the middle
        let of = (0..800 * 600).map(|at| word([if at < 800 * 300 { 20 } else { 220 }; 3], 255));
        let base = Base::new(Pixels { w: 800, h: 600, of: of.collect() });
        let shape = Shape { lean: 100, ..Shape::default() };
        let view = View::fitting([[0.0; 2], shape.size(base.size())], [200.0, 150.0]);
        let laid = |scale: Option<f32>| {
            let over = base.made_over(shape, 0, scale);
            assert_eq!(over.area()[1], shape.size(base.size()));
            let mut of = vec![0; 200 * 150];
            over.lay(&mut Sheet { w: 200, h: 150, of: &mut of }, view, Care::Still);
            of
        };
        let (rough, whole) = (laid(Some(view.scale)), laid(None));
        let off = |(a, b): (&u32, &u32)| (a & 0xff).abs_diff(b & 0xff) > 60;
        assert!(rough.iter().zip(&whole).filter(|two| off(*two)).count() < 250);
        let at = |x: usize, y: usize| whole[y * 200 + x] & 0xff;
        // leaned to the right, the edge falls from left to right
        assert!(at(100, 60) < 30 && at(100, 90) > 210 && at(20, 72) > 210 && at(180, 78) < 30);
    }

    #[test]
    fn a_larger_one_for_a_file_is_smooth() {
        let base = striped(8, 2);
        let laid = |care| {
            let mut of = vec![0; 32 * 8];
            let view = View { scale: 4.0, at: [0.0; 2] };
            base.lay(&mut Sheet { w: 32, h: 8, of: &mut of }, view, care);
            of[..32].iter().filter(|pixel| !matches!(*pixel & 0xff, 0 | 255)).count()
        };
        assert!(laid(Care::Still) == 0 && laid(Care::Done) > 8);
    }
}
