//! A picture in memory. Pure.

use std::sync::Arc;

use qxtui::Size;
use qxtui::terminal::pictures::{Format, Still};

use crate::draw::Sheet;

/// Rows of pixels from the top, each a word of alpha, red, green and blue. The colours are not
/// multiplied with the alpha.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pixels {
    pub w: usize,
    pub h: usize,
    pub of: Vec<u32>,
}

pub type Rgb = [u8; 3];

/// A pixel of that colour, `alpha` of 255 opaque.
pub fn word([r, g, b]: Rgb, alpha: u8) -> u32 {
    u32::from_be_bytes([alpha, r, g, b])
}

/// Lays a colour over a pixel, `cover` of 1 opaque.
pub fn over(pixel: &mut u32, color: Rgb, cover: f32) {
    let cover = (cover.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
    // also where it only comes to nothing: with nothing below, there would be nothing to share out
    if cover == 0 {
        return;
    }
    let [alpha, rgb @ ..] = pixel.to_be_bytes();
    if alpha == 255 {
        let mix = |at: usize| {
            ((u32::from(rgb[at]) * (256 - cover) + u32::from(color[at]) * cover + 128) >> 8) as u8
        };
        *pixel = u32::from_be_bytes([255, mix(0), mix(1), mix(2)]);
        return;
    }
    // what is seen of the pixel below, and of both
    let below = u32::from(alpha) * (256 - cover);
    let all = below + 255 * cover;
    let mix = |at: usize| {
        ((u32::from(rgb[at]) * below + u32::from(color[at]) * 255 * cover + all / 2) / all) as u8
    };
    *pixel = u32::from_be_bytes([((all + 128) >> 8) as u8, mix(0), mix(1), mix(2)]);
}

impl Pixels {
    pub fn clear(w: usize, h: usize) -> Self {
        Self { w, h, of: vec![0; w * h] }
    }

    /// Takes its time. `None` where it is no PNG, or a damaged one.
    pub fn of_png(png: Vec<u8>) -> Option<Self> {
        let Still::Pixels { size, format, bytes } = Still::png(Arc::<[u8]>::from(png)).decoded()?
        else {
            return None;
        };
        let (pixels, _) = bytes.as_chunks::<4>();
        let word: fn(&[u8; 4]) -> u32 = match format {
            Format::Rgba => |&[r, g, b, a]| u32::from_be_bytes([a, r, g, b]),
            Format::Rgbx => |&[r, g, b, _]| u32::from_be_bytes([255, r, g, b]),
            Format::Bgra => |&[b, g, r, a]| u32::from_be_bytes([a, r, g, b]),
            Format::Bgrx => |&[b, g, r, _]| u32::from_be_bytes([255, r, g, b]),
        };
        let size @ Size { w, h } = size;
        if size.w <= 0 || size.h <= 0 {
            return None;
        }
        Some(Self { w: w as usize, h: h as usize, of: pixels.iter().map(word).collect() })
    }

    /// Set upright, by the way it lies as cameras count them.
    pub fn upright(self, way: usize) -> Self {
        let Self { w, h, .. } = self;
        let from: fn([usize; 2], [usize; 2]) -> [usize; 2] = match way {
            2 => |[x, y], [w, _]| [w - x, y],
            3 => |[x, y], [w, h]| [w - x, h - y],
            4 => |[x, y], [_, h]| [x, h - y],
            5 => |[x, y], _| [y, x],
            6 => |[x, y], [_, h]| [y, h - x],
            7 => |[x, y], [w, h]| [w - y, h - x],
            8 => |[x, y], [w, _]| [w - y, x],
            _ => return self,
        };
        let [wide, high] = if way > 4 { [h, w] } else { [w, h] };
        let all = (0..wide * high).map(|at| from([at % wide, at / wide], [w - 1, h - 1]));
        Self { w: wide, h: high, of: all.map(|[x, y]| self.of[y * w + x]).collect() }
    }

    /// The file of it, packed as xic packs its screenshots.
    pub fn png(&self) -> Option<Vec<u8>> {
        if self.of.iter().all(|pixel| pixel >> 24 == 255) {
            return png::encode(&self.of, self.w, false);
        }
        let multiplied = |&pixel: &u32| {
            let [alpha, rgb @ ..] = pixel.to_be_bytes();
            let [r, g, b] = rgb.map(|v| ((u32::from(v) * u32::from(alpha) + 127) / 255) as u8);
            u32::from_be_bytes([alpha, r, g, b])
        };
        let words: Vec<u32> = self.of.iter().map(multiplied).collect();
        png::encode(&words, self.w, true)
    }

    /// The same at half the size, each pixel the mean of four.
    pub fn halved(&self) -> Self {
        let (w, h) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let mut out = Self::clear(w, h);
        Sheet { w, h, of: &mut out.of }.in_rows(|first, part| {
            for (row, pixels) in part.chunks_exact_mut(w).enumerate() {
                let y = (first + row) * 2;
                let line = |y: usize| &self.of[y.min(self.h - 1) * self.w..][..self.w];
                let (top, foot) = (line(y), line(y + 1));
                for (x, pixel) in pixels.iter_mut().enumerate() {
                    let right = (x * 2 + 1).min(self.w - 1);
                    let four = [top[x * 2], top[right], foot[x * 2], foot[right]];
                    *pixel = match four.iter().all(|pixel| pixel >> 24 == 255) {
                        true => mean_of(four),
                        false => mean(four.into_iter().map(|pixel| (pixel, 1.0))),
                    };
                }
            }
        });
        out
    }
}

/// The mean of four pixels of which all is seen, two of their bytes at a time.
fn mean_of(four: [u32; 4]) -> u32 {
    const TWO: u32 = 0x00ff_00ff;
    let sum = |by: u32| four.iter().map(|pixel| pixel >> by & TWO).sum::<u32>() + 0x0002_0002;
    (sum(0) >> 2 & TWO) | (sum(8) >> 2 & TWO) << 8
}

/// The mean of pixels, each with its weight. One that is not seen has no say in the colour.
pub fn mean(of: impl Iterator<Item = (u32, f32)>) -> u32 {
    let (mut sums, mut weights) = ([0f32; 4], 0f32);
    for (pixel, weight) in of {
        let [alpha, rgb @ ..] = pixel.to_be_bytes();
        let seen = f32::from(alpha) * weight;
        for (sum, color) in sums.iter_mut().zip(rgb) {
            *sum += f32::from(color) * seen;
        }
        sums[3] += seen;
        weights += weight;
    }
    let [r, g, b, alpha] = sums;
    if alpha <= 0.0 || weights <= 0.0 {
        return 0;
    }
    let color = |sum: f32| (sum / alpha + 0.5) as u8;
    word([color(r), color(g), color(b)], (alpha / weights + 0.5) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_lies_over_what_is_there() {
        let mut pixel = word([0, 0, 0], 255);
        over(&mut pixel, [200, 100, 0], 0.5);
        assert_eq!(pixel, word([100, 50, 0], 255));
        let mut clear = 0;
        over(&mut clear, [200, 100, 0], 0.5);
        assert_eq!(clear, word([200, 100, 0], 128), "half of it lets through what is behind");
        over(&mut clear, [1, 2, 3], 1.0);
        assert_eq!(clear, word([1, 2, 3], 255));
    }

    #[test]
    fn hardly_anything_over_nothing_is_nothing() {
        for cover in [0.0, 0.0001, 0.0019, 0.002, 0.01, f32::NAN] {
            let mut pixel = 0;
            over(&mut pixel, [255, 0, 0], cover);
            assert!(pixel >> 24 <= 3, "{cover}: {pixel:08x}");
        }
    }

    #[test]
    fn a_file_has_the_same_pixels() {
        let solid = Pixels { w: 2, h: 1, of: vec![word([1, 2, 3], 255), word([9, 8, 7], 255)] };
        assert_eq!(Pixels::of_png(solid.png().unwrap()).unwrap(), solid);
        let clear = Pixels { w: 1, h: 2, of: vec![word([200, 100, 50], 255), 0] };
        assert_eq!(Pixels::of_png(clear.png().unwrap()).unwrap(), clear);
        assert!(Pixels::of_png(b"no picture".to_vec()).is_none());
    }

    #[test]
    fn half_the_size_has_the_means() {
        let (a, b) = (word([0, 0, 0], 255), word([100, 200, 40], 255));
        let all = Pixels { w: 3, h: 2, of: vec![a, b, b, a, b, 0] };
        let half = all.halved();
        assert_eq!((half.w, half.h), (2, 1));
        assert_eq!(half.of, [word([50, 100, 20], 255), word([100, 200, 40], 128)]);
    }
}
