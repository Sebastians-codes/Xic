//! What can be made of all that lies below a layer, or of a piece of it. How far something reaches is
//! told in parts of the picture's size, so that it looks the same at any. Pure.

use std::f32::consts::TAU;

use crate::draw::{Sheet, in_rows};
use crate::pixels::Pixels;
use crate::view::{Area, View, sides};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Blur,
    Motion,
    Tilt,
    Glow,
    Sharpen,
    Grain,
    Mosaic,
    Dots,
    Sketch,
    Poster,
    Hue,
    Tones,
    Split,
    Invert,
}

/// What of a filter can be slid: its name, its least, its most and where it rests.
pub type Slide = (&'static str, [i16; 3]);

/// What it is set to, in the order of its slides.
pub type Set = [i16; 2];

pub const FILTERS: [(Filter, &str, &[Slide]); 14] = [
    (Filter::Blur, "blur", &[("size", [0, 100, 30])]),
    (Filter::Motion, "motion", &[("length", [0, 100, 40]), ("angle", [-90, 90, 0])]),
    (Filter::Tilt, "tilt", &[("size", [0, 100, 40]), ("middle", [0, 100, 55])]),
    (Filter::Glow, "glow", &[("much", [0, 100, 55]), ("size", [0, 100, 45])]),
    (Filter::Sharpen, "sharpen", &[("much", [0, 100, 50]), ("size", [0, 100, 14])]),
    (Filter::Grain, "grain", &[("much", [0, 100, 35]), ("size", [0, 100, 12])]),
    (Filter::Mosaic, "mosaic", &[("size", [1, 100, 38])]),
    (Filter::Dots, "dots", &[("size", [5, 100, 30])]),
    (Filter::Sketch, "sketch", &[("much", [0, 100, 60])]),
    (Filter::Poster, "poster", &[("steps", [2, 12, 5])]),
    (Filter::Hue, "hue", &[("turn", [-180, 180, 40]), ("full", [-100, 100, 0])]),
    (Filter::Tones, "duotone", &[("dark", [0, 359, 236]), ("light", [0, 359, 42])]),
    (Filter::Split, "split", &[("much", [0, 100, 30])]),
    (Filter::Invert, "invert", &[]),
];

/// A colour of the rainbow, so full and so light, each part 0 to 1.
fn hue(angle: f32, full: f32, light: f32) -> [f32; 3] {
    let part = |by: f32| {
        let off = (angle / 360.0 + by).rem_euclid(1.0) * 6.0;
        ((off - 3.0).abs() - 1.0).clamp(0.0, 1.0)
    };
    let reach = full * light.min(1.0 - light);
    [0.0, 2.0 / 3.0, 1.0 / 3.0].map(|by| light + (part(by) * 2.0 - 1.0) * reach)
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

fn parts(pixel: u32) -> [f32; 3] {
    let [_, rgb @ ..] = pixel.to_be_bytes();
    rgb.map(f32::from)
}

/// The same pixel in another colour.
fn inked(pixel: u32, of: [f32; 3]) -> u32 {
    let [r, g, b] = of.map(|part| (part + 0.5).clamp(0.0, 255.0) as u8);
    u32::from_be_bytes([(pixel >> 24) as u8, r, g, b])
}

/// Something that looks like chance and is the same at the same place, -1 to 1.
fn chance(x: i32, y: i32) -> f32 {
    let mut of = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    of = (of ^ of >> 15).wrapping_mul(0x2c1b_3c6d);
    of = (of ^ of >> 12).wrapping_mul(0x297a_2d39);
    ((of ^ of >> 15) & 0xffff) as f32 / 32767.5 - 1.0
}

impl Filter {
    pub fn name(self) -> &'static str {
        FILTERS[self as usize].1
    }

    pub fn slides(self) -> &'static [Slide] {
        FILTERS[self as usize].2
    }

    /// How it is set to begin with.
    pub fn rest(self) -> Set {
        [0, 1].map(|nth| self.slides().get(nth).map_or(0, |(_, [.., rest])| *rest))
    }

    /// The pixels of a picture `all` that large that a size of 100 parts is.
    fn size(all: Area, set: i16) -> f32 {
        let [w, h] = sides(all);
        // the first steps are fine ones
        (f32::from(set) / 100.0).powf(1.7) * w.max(h) * 0.05
    }

    /// How far beside a pixel what it becomes depends on, in pixels of the picture.
    pub fn reach(self, set: Set, all: Area) -> f32 {
        let size = Self::size(all, set[0]);
        match self {
            Filter::Blur | Filter::Tilt => size * 2.5,
            Filter::Motion => size * 1.5,
            Filter::Glow | Filter::Sharpen => Self::size(all, set[1]) * 2.5,
            Filter::Mosaic | Filter::Dots => size * 2.0,
            Filter::Split => size * 0.5,
            Filter::Sketch => 3.0,
            _ => 0.0,
        }
    }

    /// Makes it of all that is in a sheet, where a picture `all` that large lies as `view` has it.
    pub fn lay(self, set: Set, sheet: &mut Sheet<'_>, view: View, all: Area) {
        let (w, h) = (sheet.w, sheet.h);
        let size = Self::size(all, set[0]) * view.scale;
        let much = f32::from(set[0]) / 100.0;
        let place = move |x: usize, y: usize| view.place([x as f32 + 0.5, y as f32 + 0.5]);
        // what each pixel becomes by itself
        let each = |sheet: &mut Sheet<'_>, does: &(dyn Fn(u32, usize, usize) -> u32 + Sync)| {
            sheet.in_rows(|first, part| {
                for (nth, pixel) in part.iter_mut().enumerate() {
                    if *pixel >> 24 > 0 {
                        *pixel = does(*pixel, nth % w, first + nth / w);
                    }
                }
            });
        };
        let copy = |sheet: &Sheet<'_>| Pixels { w, h, of: sheet.of.to_vec() };
        match self {
            Filter::Blur => {
                let soft = Soft::of(copy(sheet), size);
                each(sheet, &|pixel, x, y| inked(pixel, parts(soft.at(x, y))));
            }
            Filter::Tilt => {
                let [near, far] = [0.45, 1.0].map(|part| Soft::of(copy(sheet), size * part));
                let middle = f32::from(set[1]) / 100.0;
                let long = sides(all)[1];
                each(sheet, &|pixel, x, y| {
                    let off = ((place(x, y)[1] - all[0][1]) / long - middle).abs();
                    let off = ((off - 0.10) / 0.28).clamp(0.0, 1.0);
                    let off = off * off * (3.0 - 2.0 * off) * 2.0;
                    let [sharp, near, far] = [pixel, near.at(x, y), far.at(x, y)].map(parts);
                    let (a, b, part) =
                        if off < 1.0 { (sharp, near, off) } else { (near, far, off - 1.0) };
                    inked(pixel, [0, 1, 2].map(|nth| a[nth] + (b[nth] - a[nth]) * part))
                });
            }
            Filter::Motion => {
                let from = copy(sheet);
                let (sin, cos) = f32::from(set[1]).to_radians().sin_cos();
                let steps = (size * 2.4).ceil().clamp(1.0, 96.0) as i32;
                let by = size * 2.4 / steps as f32;
                each(sheet, &|pixel, x, y| {
                    let (mut sums, mut all) = ([0f32; 3], 0f32);
                    for step in -steps / 2..=steps / 2 {
                        let far = step as f32 * by;
                        let at = from.nearest(
                            (x as f32 + 0.5 + cos * far).clamp(0.0, w as f32 - 0.5),
                            (y as f32 + 0.5 + sin * far).clamp(0.0, h as f32 - 0.5),
                        );
                        let seen = (at >> 24) as f32;
                        all += seen;
                        sums.iter_mut().zip(parts(at)).for_each(|(sum, part)| *sum += part * seen);
                    }
                    inked(pixel, sums.map(|sum| sum / all.max(1.0)))
                });
            }
            Filter::Glow => {
                let mut bright = copy(sheet);
                in_rows(&mut bright.of, w, |_, part| {
                    for pixel in part {
                        let of = parts(*pixel);
                        let light = ((luma(of) - 96.0) / 159.0).clamp(0.0, 1.0);
                        *pixel = inked(*pixel, of.map(|part| part * light));
                    }
                });
                let soft = Soft::of(bright, Self::size(all, set[1]) * view.scale);
                each(sheet, &|pixel, x, y| {
                    let (of, more) = (parts(pixel), parts(soft.at(x, y)));
                    inked(
                        pixel,
                        [0, 1, 2].map(|nth| {
                            let more = more[nth] * much * 1.3;
                            of[nth] + more - of[nth] * more / 255.0
                        }),
                    )
                });
            }
            Filter::Sharpen => {
                let soft = Soft::of(copy(sheet), (Self::size(all, set[1]) * view.scale).max(0.7));
                each(sheet, &|pixel, x, y| {
                    let (of, around) = (parts(pixel), parts(soft.at(x, y)));
                    let more = (luma(of) - luma(around)) * much * 2.0;
                    inked(pixel, of.map(|part| part + more))
                });
            }
            Filter::Grain => {
                let cell = Self::size(all, set[1]).max(1.0);
                // from afar many of them become one pixel, and even each other out
                let strong = much * 74.0 * (cell * view.scale).clamp(0.12, 1.0);
                each(sheet, &|pixel, x, y| {
                    let at = place(x, y).map(|v| (v / cell).floor() as i32);
                    let of = parts(pixel);
                    // least where it is white or black
                    let light = luma(of) / 255.0;
                    let by = chance(at[0], at[1]) * strong * (0.35 + 2.6 * light * (1.0 - light));
                    inked(pixel, of.map(|part| part + by))
                });
            }
            Filter::Mosaic => {
                let cell = Self::size(all, set[0]).max(1.0) * 1.6;
                if cell * view.scale <= 1.0 {
                    return;
                }
                let squares = Squares::of(sheet, view, cell);
                each(sheet, &|pixel, x, y| inked(pixel, squares.at(place(x, y))));
            }
            Filter::Dots => {
                let cell = (Self::size(all, set[0]) * 0.8).max(2.0);
                let from = Soft::of(copy(sheet), cell * view.scale * 0.3);
                let (sin, cos) = 0.45f32.sin_cos();
                let fine = (view.scale * cell).max(0.01);
                each(sheet, &|pixel, x, y| {
                    let [x, y] = place(x, y);
                    let [u, v] = [(x * cos + y * sin) / cell, (y * cos - x * sin) / cell];
                    let middle = [u.floor() + 0.5, v.floor() + 0.5].map(|v| v * cell);
                    let at = view.shown([
                        middle[0] * cos - middle[1] * sin,
                        middle[0] * sin + middle[1] * cos,
                    ]);
                    let held = |v: f32, end: usize| v.clamp(0.0, (end - 1) as f32) as usize;
                    let of = parts(from.at(held(at[0], w), held(at[1], h)));
                    let light = luma(of) / 255.0;
                    let round = (1.0 - light).sqrt() * 0.68;
                    let far = (u - u.floor() - 0.5).hypot(v - v.floor() - 0.5);
                    let ink = ((round - far) * fine + 0.5).clamp(0.0, 1.0);
                    // the ink is the same colour, darker: how light it is is told by its size
                    let of = of.map(|part| part * (0.35 + 0.4 * light));
                    inked(pixel, of.map(|part| 250.0 + (part - 250.0) * ink))
                });
            }
            Filter::Sketch => {
                let step = (sides(all)[0].max(sides(all)[1]) / 1800.0 * view.scale).max(1.0);
                let from = Soft::of(copy(sheet), step * 0.7);
                let held = |v: f32, end: usize| v.clamp(0.0, (end - 1) as f32) as usize;
                each(sheet, &|pixel, x, y| {
                    let at = |dx: f32, dy: f32| {
                        luma(parts(
                            from.at(held(x as f32 + dx * step, w), held(y as f32 + dy * step, h)),
                        ))
                    };
                    let (left, right) = (at(-1.0, 0.0), at(1.0, 0.0));
                    let (top, foot) = (at(0.0, -1.0), at(0.0, 1.0));
                    let edge = (right - left).hypot(foot - top);
                    let dark = (edge * (0.6 + much * 5.0) / 255.0).min(1.0);
                    let light = luma(parts(pixel)) / 255.0;
                    let paper = 250.0 - (1.0 - light) * 46.0;
                    inked(pixel, [paper * (1.0 - dark) + 28.0 * dark; 3])
                });
            }
            Filter::Poster => {
                let steps = f32::from(set[0].max(2) - 1);
                each(sheet, &|pixel, _, _| {
                    inked(pixel, parts(pixel).map(|v| (v / 255.0 * steps).round() / steps * 255.0))
                });
            }
            Filter::Hue => {
                // around the line from black to white, which keeps how light it is
                let (sin, cos) = (f32::from(set[0]) / 360.0 * TAU).sin_cos();
                let full = 1.0 + f32::from(set[1]) / 100.0;
                let [r, g, b] = [0.2126, 0.7152, 0.0722];
                let way = [
                    [
                        r + cos * (1.0 - r) - sin * r,
                        g - cos * g - sin * g,
                        b - cos * b + sin * (1.0 - b),
                    ],
                    [
                        r - cos * r + sin * 0.143,
                        g + cos * (1.0 - g) + sin * 0.140,
                        b - cos * b - sin * 0.283,
                    ],
                    [
                        r - cos * r - sin * (1.0 - r),
                        g - cos * g + sin * g,
                        b + cos * (1.0 - b) + sin * b,
                    ],
                ];
                each(sheet, &|pixel, _, _| {
                    let of = parts(pixel);
                    let light = luma(of);
                    inked(
                        pixel,
                        way.map(|way| {
                            let part = way[0] * of[0] + way[1] * of[1] + way[2] * of[2];
                            light + (part - light) * full
                        }),
                    )
                });
            }
            Filter::Tones => {
                let dark = hue(f32::from(set[0]), 0.75, 0.17);
                let light = hue(f32::from(set[1]), 0.85, 0.84);
                each(sheet, &|pixel, _, _| {
                    let part = luma(parts(pixel)) / 255.0;
                    let part = part * part * (3.0 - 2.0 * part);
                    inked(
                        pixel,
                        [0, 1, 2].map(|nth| (dark[nth] + (light[nth] - dark[nth]) * part) * 255.0),
                    )
                });
            }
            Filter::Split => {
                let from = copy(sheet);
                let by = size * 0.35;
                each(sheet, &|pixel, x, y| {
                    let at = |by: f32| {
                        let x = (x as f32 + 0.5 + by).clamp(0.0, w as f32 - 0.5);
                        let of = from.between(x, y as f32 + 0.5);
                        // beyond the picture's edge there is no colour to take
                        parts(if of >> 24 > 0 { of } else { pixel })
                    };
                    inked(pixel, [at(-by)[0], parts(pixel)[1], at(by)[2]])
                });
            }
            Filter::Invert => {
                each(sheet, &|pixel, _, _| pixel ^ 0x00ff_ffff);
            }
        }
    }
}

/// A picture of which each pixel is the mean of those around it. Where that is many it is smaller
/// than it was, which nobody can see.
struct Soft {
    of: Pixels,
    wide: f32,
}

impl Soft {
    fn of(mut picture: Pixels, mut size: f32) -> Self {
        let mut wide = 1.0;
        while size > 6.0 && picture.w.min(picture.h) > 8 {
            picture = picture.halved();
            (size, wide) = (size / 2.0, wide * 2.0);
        }
        // three times the mean of a row is nearly as even as the eye wants it
        let far = (size + 0.35) as usize;
        if far > 0 {
            let (w, h) = (picture.w, picture.h);
            let mut of: Vec<[u16; 4]> = picture.of.iter().map(|pixel| multiplied(*pixel)).collect();
            for _ in 0..3 {
                of = spread(&of, [w, h], far);
                of = spread(&of, [h, w], far);
            }
            picture.of = of.into_iter().map(shared).collect();
        }
        Self { of: picture, wide }
    }

    fn at(&self, x: usize, y: usize) -> u32 {
        if self.wide == 1.0 {
            return self.of.of[y * self.of.w + x];
        }
        self.of.between((x as f32 + 0.5) / self.wide, (y as f32 + 0.5) / self.wide)
    }
}

/// Its colours times how much of it is seen, so that what is not seen has no say.
fn multiplied(pixel: u32) -> [u16; 4] {
    let [alpha, rgb @ ..] = pixel.to_be_bytes().map(u16::from);
    let [r, g, b] = rgb.map(|part| part * alpha);
    [alpha * 255, r, g, b]
}

fn shared([alpha, rgb @ ..]: [u16; 4]) -> u32 {
    if alpha == 0 {
        return 0;
    }
    let of = |part: u16| ((u32::from(part) * 255 + u32::from(alpha) / 2) / u32::from(alpha)) as u8;
    let [r, g, b] = rgb.map(of);
    u32::from_be_bytes([(alpha / 255).max(1) as u8, r, g, b])
}

/// Each the mean of those up to `far` beside it in its row. It lies on its side then, so that the
/// same once more does the columns.
fn spread(of: &[[u16; 4]], [w, h]: [usize; 2], far: usize) -> Vec<[u16; 4]> {
    let many = (2 * far + 1) as u32;
    let mut out = vec![[0u16; 4]; w * h];
    // what is a row here is a column of it: each thread has some of those, and goes through all rows
    in_rows(&mut out, h, |first, part| {
        let columns = part.len() / h;
        for y in 0..h {
            let row = &of[y * w..][..w];
            let at = |x: isize| row[x.clamp(0, w as isize - 1) as usize];
            let mut sum = [0u32; 4];
            for x in first as isize - far as isize..=(first + far) as isize {
                sum.iter_mut().zip(at(x)).for_each(|(sum, part)| *sum += u32::from(part));
            }
            for nth in 0..columns {
                part[nth * h + y] = sum.map(|sum| ((sum + many / 2) / many) as u16);
                let x = (first + nth) as isize;
                let (next, last) = (at(x + far as isize + 1), at(x - far as isize));
                for (sum, (next, last)) in sum.iter_mut().zip(next.into_iter().zip(last)) {
                    *sum = *sum + u32::from(next) - u32::from(last);
                }
            }
        }
    });
    out
}

/// The means of the squares a picture falls into, which lie where they do wherever one looks.
struct Squares {
    first: [i32; 2],
    w: usize,
    cell: f32,
    of: Vec<[f32; 3]>,
}

impl Squares {
    fn of(sheet: &Sheet<'_>, view: View, cell: f32) -> Self {
        let square = |x: usize, y: usize| {
            view.place([x as f32 + 0.5, y as f32 + 0.5]).map(|v| (v / cell).floor() as i32)
        };
        let (first, last) = (square(0, 0), square(sheet.w - 1, sheet.h - 1));
        let [w, h] = [0, 1].map(|side| (last[side] - first[side] + 1) as usize);
        let mut sums = vec![[0f32; 4]; w * h];
        for (y, row) in sheet.of.chunks_exact(sheet.w).enumerate() {
            for (x, pixel) in row.iter().enumerate() {
                let at = square(x, y);
                let sum = &mut sums[(at[1] - first[1]) as usize * w + (at[0] - first[0]) as usize];
                let seen = (pixel >> 24) as f32;
                let [r, g, b] = parts(*pixel);
                for (sum, part) in sum.iter_mut().zip([r * seen, g * seen, b * seen, seen]) {
                    *sum += part;
                }
            }
        }
        let of = sums.into_iter().map(|[r, g, b, all]| [r, g, b].map(|v| v / all.max(1.0)));
        Self { first, w, cell, of: of.collect() }
    }

    fn at(&self, at: [f32; 2]) -> [f32; 3] {
        let [x, y] = [0, 1].map(|side| (at[side] / self.cell).floor() as i32 - self.first[side]);
        self.of.get(y as usize * self.w + x as usize).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    const ALL: Area = [[0.0; 2], [120.0, 80.0]];

    /// Dark at the left and light at the right, with a red square in it.
    fn picture() -> Pixels {
        let (w, h) = (120, 80);
        let pixel = |nth: usize| match (nth % w, nth / w) {
            (30..60, 20..50) => word([220, 30, 30], 255),
            (x, _) => word([if x < 60 { 40 } else { 210 }; 3], 255),
        };
        Pixels { w, h, of: (0..w * h).map(pixel).collect() }
    }

    fn made(filter: Filter, set: Set, mut of: Pixels) -> Pixels {
        filter.lay(set, &mut Sheet { w: of.w, h: of.h, of: &mut of.of }, View::PLAIN, ALL);
        of
    }

    #[test]
    fn each_is_told_by_its_place_and_makes_something_of_a_picture() {
        for (nth, (filter, name, slides)) in FILTERS.into_iter().enumerate() {
            assert_eq!((filter as usize, filter.name()), (nth, name));
            assert!(slides.iter().all(|(_, [least, most, rest])| least <= rest && rest <= most));
            let of = made(filter, filter.rest(), picture());
            assert!(of != picture(), "{name}");
            assert!(of.of.iter().all(|pixel| pixel >> 24 == 255), "{name} makes no hole");
            // what is clear stays so, at any size
            let clear = made(filter, filter.rest(), Pixels::clear(5, 3));
            assert!(clear.of.iter().all(|pixel| pixel >> 24 == 0), "{name}");
        }
    }

    #[test]
    fn a_blur_goes_over_edges_and_leaves_what_is_even() {
        let of = made(Filter::Blur, [60, 0], picture());
        let at = |x: usize, y: usize| of.of[y * 120 + x] & 0xff;
        assert_eq!((at(2, 78), at(117, 40)), (40, 210));
        assert!((60..190).contains(&at(60, 70)), "{}", at(60, 70));
        // what is not there has no say in it
        let mut half = picture();
        half.of.iter_mut().enumerate().filter(|(nth, _)| nth % 120 < 60).for_each(|(_, p)| *p = 0);
        let of = made(Filter::Blur, [60, 0], half);
        assert_eq!(of.of[70 * 120 + 61] & 0xff, 210, "it gets no darker at its edge");
    }

    #[test]
    fn colours_are_made_others() {
        let red = |of: &Pixels| of.of[30 * 120 + 40].to_be_bytes();
        let [_, r, g, b] = red(&made(Filter::Hue, [120, 0], picture()));
        assert!(g > r && g > b, "{r} {g} {b}");
        let [_, r, g, b] = red(&made(Filter::Hue, [0, -100], picture()));
        assert!(r.abs_diff(g) < 3 && g.abs_diff(b) < 3);
        assert_eq!(red(&made(Filter::Invert, [0; 2], picture())), [255, 35, 225, 225]);
        let of = made(Filter::Poster, [2, 0], picture());
        assert!(of.of.iter().flat_map(|p| p.to_be_bytes()).all(|v| v == 0 || v == 255));
    }

    #[test]
    fn a_mosaic_lies_still_as_one_looks_elsewhere() {
        let of = made(Filter::Mosaic, [70, 0], picture());
        let from = picture();
        let (w, h) = (60, 80);
        let mut part = Pixels::clear(w, h);
        for (nth, pixel) in part.of.iter_mut().enumerate() {
            *pixel = from.of[nth / w * 120 + nth % w + 40];
        }
        let view = View { scale: 1.0, at: [40.0, 0.0] };
        Filter::Mosaic.lay([70, 0], &mut Sheet { w, h, of: &mut part.of }, view, ALL);
        assert_eq!(part.of[40 * w + 30], of.of[40 * 120 + 70]);
    }
}
