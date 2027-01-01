//! The picture with all that was drawn on it, at any size. What is shown while one draws and what is
//! saved in the end come from here alike, so that they are the same. Pure.

use crate::draw::{Ink, Sheet, smooth};
use crate::history::Doc;
use crate::letters::Letters;
use crate::marks::{Mark, What, letters};
use crate::pixels::{Pixels, mean, word};
use crate::view::{Area, At, View, ordered, sides};

/// What a marker lets through.
const MARKER: f32 = 0.42;
/// How many times as wide as a pen it is.
const BROAD: f32 = 4.0;
/// Of what is blurred so many pixels at least become one.
const COARSE: f32 = 14.0;

/// A picture to draw on, and smaller ones of it for when it is seen from far.
pub struct Base {
    /// Each half as large as the one before.
    levels: Vec<Pixels>,
}

/// What is left of a piece that is blurred: a few colours, far apart.
struct Veil {
    area: [[usize; 2]; 2],
    across: usize,
    down: usize,
    of: Vec<u32>,
}

impl Base {
    pub fn new(picture: Pixels) -> Self {
        let mut levels = vec![picture];
        while let Some(last) = levels.last().filter(|last| last.w.max(last.h) > 256) {
            let half = last.halved();
            levels.push(half);
        }
        Self { levels }
    }

    pub fn whole(&self) -> &Pixels {
        &self.levels[0]
    }

    /// All of it, in its own pixels.
    pub fn area(&self) -> Area {
        [[0.0; 2], [self.whole().w as f32, self.whole().h as f32]]
    }

    /// Lays it down as `view` has it. `is_still` takes longer and is as good as can be.
    pub fn lay(&self, sheet: &mut Sheet<'_>, view: View, is_still: bool) {
        let rows = sheet.h.div_ceil(threads(sheet.w * sheet.h));
        let w = sheet.w;
        std::thread::scope(|scope| {
            for (nth, part) in sheet.of.chunks_mut((rows * w).max(1)).enumerate() {
                let lay = move || self.rows(part, w, nth * rows, view, is_still);
                // the last one needs no thread of its own, but it is not worth telling apart
                scope.spawn(lay);
            }
        });
    }

    fn rows(&self, part: &mut [u32], w: usize, first: usize, view: View, is_still: bool) {
        let level = match is_still || view.scale >= 1.0 {
            true => 0,
            false => ((1.0 / view.scale).log2() as usize).min(self.levels.len() - 1),
        };
        let from = &self.levels[level];
        // pixels of that level for one of the sheet
        let step = 1.0 / view.scale / (1 << level) as f32;
        let begin = view.at.map(|v| v / (1 << level) as f32);
        if view.scale < 1.0 && is_still {
            return shrunk(from, part, w, first, (begin, step));
        }
        // near enough to count its pixels, one sees them as they are
        let is_plain = view.scale >= 2.0 || step == 1.0 && begin.iter().all(|v| v.fract() == 0.0);
        for (row, out) in part.chunks_exact_mut(w).enumerate() {
            let y = begin[1] + ((first + row) as f32 + 0.5) * step;
            for (column, out) in out.iter_mut().enumerate() {
                let x = begin[0] + (column as f32 + 0.5) * step;
                *out = if is_plain { from.nearest(x, y) } else { from.between(x, y) };
            }
        }
    }
}

/// How many threads are worth it for so many pixels.
fn threads(pixels: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    (pixels / 120_000 + 1).min(cores).min(6)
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
    /// The pixel a place is in; clear outside.
    fn nearest(&self, x: f32, y: f32) -> u32 {
        let is_in = x >= 0.0 && y >= 0.0 && x < self.w as f32 && y < self.h as f32;
        if is_in { self.of[y as usize * self.w + x as usize] } else { 0 }
    }

    /// What is between the four pixels around a place; clear outside.
    fn between(&self, x: f32, y: f32) -> u32 {
        if x < 0.0 || y < 0.0 || x >= self.w as f32 || y >= self.h as f32 {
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
}

/// So many parts of 256 of `b`, the rest `a`; two of their bytes at a time.
fn blend(a: u32, b: u32, part: u32) -> u32 {
    const TWO: u32 = 0x00ff_00ff;
    let mix = |a: u32, b: u32| (((a & TWO) * (256 - part) + (b & TWO) * part) >> 8) & TWO;
    mix(a, b) | mix(a >> 8, b >> 8) << 8
}

impl Veil {
    fn of(base: &Pixels, area: Area) -> Option<Self> {
        let [a, b] = ordered(area);
        let ends = [base.w, base.h];
        let area = [a, b]
            .map(|at| [0, 1].map(|side| at[side].round().clamp(0.0, ends[side] as f32) as usize));
        let [w, h] = [area[1][0] - area[0][0], area[1][1] - area[0][1]];
        if w == 0 || h == 0 {
            return None;
        }
        // never so fine that a letter could be told by what is left of it
        let coarse = COARSE.max(w.min(h) as f32 / 12.0);
        let [across, down] = [w, h].map(|side| (side as f32 / coarse).ceil().max(1.0) as usize);
        let mut of = Vec::with_capacity(across * down);
        for row in 0..down {
            let y = area[0][1] + row * h / down..area[0][1] + (row + 1) * h / down;
            for column in 0..across {
                let x = area[0][0] + column * w / across..area[0][0] + (column + 1) * w / across;
                let line = |y: usize| base.of[y * base.w..][x.clone()].iter();
                of.push(mean(y.clone().flat_map(line).map(|&pixel| (pixel, 1.0))));
            }
        }
        Some(Self { area, across, down, of })
    }

    fn lay(&self, sheet: &mut Sheet<'_>, view: View) {
        let corners = self.area.map(|at| view.shown(at.map(|v| v as f32)));
        let end = [sheet.w as f32, sheet.h as f32];
        let [x, y] = [0, 1].map(|side| {
            [corners[0][side], corners[1][side]].map(|v| v.round().clamp(0.0, end[side]) as usize)
        });
        let long = sides(corners);
        let grid = Pixels { w: self.across, h: self.down, of: self.of.clone() };
        for row in y[0]..y[1] {
            let down = (row as f32 + 0.5 - corners[0][1]) / long[1] * self.down as f32;
            for column in x[0]..x[1] {
                let across = (column as f32 + 0.5 - corners[0][0]) / long[0] * self.across as f32;
                let [across, down] = [
                    across.clamp(0.0, self.across as f32 - 0.01),
                    down.clamp(0.0, self.down as f32 - 0.01),
                ];
                sheet.of[row * sheet.w + column] = grid.between(across, down);
            }
        }
    }
}

/// Lays down what was drawn. What is blurred lies below all else: one can write on it.
pub fn lay_marks(
    sheet: &mut Sheet<'_>,
    (base, marks): (&Base, &[Mark]),
    fonts: Option<&Letters>,
    view: View,
) {
    for mark in marks {
        if let What::Blur(area) = mark.what
            && let Some(veil) = Veil::of(base.whole(), area)
        {
            veil.lay(sheet, view);
        }
    }
    for mark in marks {
        lay_mark(sheet, mark, fonts, view);
    }
}

fn lay_mark(sheet: &mut Sheet<'_>, mark: &Mark, fonts: Option<&Letters>, view: View) {
    let wide = mark.wide * view.scale;
    let shadow = (1.5 + mark.wide * 0.6) * view.scale;
    let ink = Ink { color: mark.color, cover: 1.0, shadow };
    match &mark.what {
        What::Blur(_) => {}
        What::Arrow(ends) => sheet.arrow(ends.map(|at| view.shown(at)), wide, ink),
        What::Box { corners, is_full } => {
            let area = ordered(*corners).map(|at| view.shown(at));
            sheet.frame(area, (wide, wide * 1.2), *is_full, ink);
        }
        What::Pen { way, is_marker } => {
            let way: Vec<At> = smooth(way).into_iter().map(|at| view.shown(at)).collect();
            match is_marker {
                true => {
                    let ink = Ink { color: mark.color, cover: MARKER, shadow: 0.0 };
                    sheet.line(&way, wide * BROAD, ink);
                }
                false => sheet.line(&way, wide, ink),
            }
        }
        What::Text { at, says, .. } => {
            if let Some(fonts) = fonts {
                let high = letters(mark.wide) * view.scale;
                fonts.lay(sheet, (says, high), view.shown(*at), (mark.color, shadow * 0.7));
            }
        }
    }
}

/// The piece that is kept, on whole pixels and in the picture.
pub fn kept(base: &Base, cut: Option<Area>) -> Area {
    let all = base.area();
    let Some(cut) = cut else { return all };
    let [a, b] =
        ordered(cut).map(|at| [0, 1].map(|side| at[side].round().clamp(0.0, all[1][side])));
    // never nothing
    let a = [0, 1].map(|side| a[side].min(all[1][side] - 1.0));
    [a, [0, 1].map(|side| b[side].max(a[side] + 1.0))]
}

/// What is saved: each pixel as it was, with all that was drawn.
pub fn finished(base: &Base, doc: &Doc, fonts: Option<&Letters>) -> Pixels {
    let area = kept(base, doc.cut);
    let [w, h] = sides(area).map(|side| side as usize);
    let mut out = Pixels::clear(w, h);
    let view = View { scale: 1.0, at: area[0] };
    let mut sheet = Sheet { w, h, of: &mut out.of };
    base.lay(&mut sheet, view, true);
    lay_marks(&mut sheet, (base, &doc.marks), fonts, view);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stripes a pixel wide: nothing in them is the same as its neighbour.
    fn striped(w: usize, h: usize) -> Base {
        let of = (0..w * h)
            .map(|at| if (at % w).is_multiple_of(2) { word([0; 3], 255) } else { u32::MAX });
        Base::new(Pixels { w, h, of: of.collect() })
    }

    fn mark(what: What) -> Mark {
        Mark { what, color: [255, 0, 0], wide: 4.0 }
    }

    #[test]
    fn without_marks_nothing_is_changed() {
        let base = striped(70, 50);
        assert_eq!(&finished(&base, &Doc::default(), None), base.whole());
        let cut = Doc { cut: Some([[10.4, 5.0], [30.0, 15.0]]), marks: Vec::new() };
        let piece = finished(&base, &cut, None);
        assert_eq!((piece.w, piece.h), (20, 10));
        assert_eq!(piece.of[..20], base.whole().of[5 * 70 + 10..][..20]);
        // one that was drawn from its last corner and out of the picture
        let out = Doc { cut: Some([[99.0, 99.0], [60.0, 40.0]]), marks: Vec::new() };
        let piece = finished(&base, &out, None);
        assert_eq!((piece.w, piece.h), (10, 10));
    }

    #[test]
    fn nothing_is_left_of_what_is_blurred() {
        let base = striped(200, 100);
        let blur = mark(What::Blur([[50.0, 20.0], [150.0, 80.0]]));
        let done = finished(&base, &Doc { cut: None, marks: vec![blur] }, None);
        let row = &done.of[50 * 200..][..200];
        assert_eq!(row[..50], base.whole().of[..50]);
        assert!(row[50..149].windows(2).all(|two| two[0].abs_diff(two[1]) & 0xff < 24));
        assert_eq!(row[150..], base.whole().of[150..200]);
    }

    #[test]
    fn one_can_draw_on_what_was_blurred_later() {
        let base = striped(200, 100);
        let line = mark(What::Box { corners: [[60.0, 30.0], [90.0, 60.0]], is_full: true });
        let blur = mark(What::Blur([[50.0, 20.0], [150.0, 80.0]]));
        let done = finished(&base, &Doc { cut: None, marks: vec![line, blur] }, None);
        assert_eq!(done.of[45 * 200 + 75], word([255, 0, 0], 255));
    }

    #[test]
    fn from_far_it_is_the_mean_of_what_is_there() {
        let base = striped(600, 400);
        let view = View::fitting(base.area(), [300.0, 200.0]);
        for is_still in [true, false] {
            let mut of = vec![0; 300 * 200];
            base.lay(&mut Sheet { w: 300, h: 200, of: &mut of }, view, is_still);
            let grey = of[100 * 300 + 150].to_be_bytes();
            assert!(grey[0] == 255 && (120..=136).contains(&grey[1]), "{grey:?}");
        }
        // and where there is no picture there is nothing
        let mut of = vec![1; 300 * 300];
        let view = View::fitting(base.area(), [300.0, 300.0]);
        base.lay(&mut Sheet { w: 300, h: 300, of: &mut of }, view, true);
        assert!(of[..300].iter().all(|pixel| *pixel == 0) && of[150 * 300] != 0);
    }

    #[test]
    fn what_is_shown_is_what_is_saved() {
        let base = striped(120, 90);
        let marks = vec![mark(What::Arrow([[20.0, 20.0], [90.0, 60.0]]))];
        let doc = Doc { cut: None, marks };
        let mut of = vec![0; 120 * 90];
        let mut sheet = Sheet { w: 120, h: 90, of: &mut of };
        base.lay(&mut sheet, View::PLAIN, false);
        lay_marks(&mut sheet, (&base, &doc.marks), None, View::PLAIN);
        assert_eq!(of, finished(&base, &doc, None).of);
    }
}
