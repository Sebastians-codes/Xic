//! The light and the colours of a picture: what can be changed of them, how each pixel comes out of
//! it, and what would do a picture good. Pure.

use crate::draw::Sheet;
use crate::pixels::Pixels;
use crate::view::{Area, sides};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Knob {
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Warmth,
    Tint,
    Colour,
    Fade,
    Sharpness,
    Vignette,
}

impl Knob {
    pub const ALL: [(Knob, &str); 10] = [
        (Knob::Exposure, "exposure"),
        (Knob::Contrast, "contrast"),
        (Knob::Highlights, "highlights"),
        (Knob::Shadows, "shadows"),
        (Knob::Warmth, "warmth"),
        (Knob::Tint, "tint"),
        (Knob::Colour, "colour"),
        (Knob::Fade, "fade"),
        (Knob::Sharpness, "sharpness"),
        (Knob::Vignette, "vignette"),
    ];

    /// Each goes up to 100, and some begin at nothing.
    pub fn least(self) -> i16 {
        if matches!(self, Knob::Fade | Knob::Sharpness) { 0 } else { -100 }
    }
}

/// How far each of [`Knob::ALL`] is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tune([i16; 10]);

/// What one can begin with, by name. What is called "auto" is made for the picture ([`auto`]).
pub const LOOKS: [(&str, Tune); 8] = [
    ("plain", Tune([0; 10])),
    ("auto", Tune([0; 10])),
    ("clear", Tune([0, 20, -12, 14, 0, 0, 26, 0, 24, 0])),
    ("warm", Tune([6, 6, -8, 6, 40, 6, 10, 8, 0, 0])),
    ("cool", Tune([0, 12, 0, 0, -38, -4, -10, 0, 0, 0])),
    ("film", Tune([2, 18, -14, 8, 18, 12, -22, 40, 0, 28])),
    ("mono", Tune([0, 18, 0, 0, 0, 0, -100, 0, 0, 0])),
    ("noir", Tune([-6, 74, 0, -10, 0, 0, -100, 0, 20, 46])),
];

impl Tune {
    pub fn of(&self, knob: Knob) -> i16 {
        self.0[knob as usize]
    }

    pub fn with(mut self, knob: Knob, to: i16) -> Self {
        self.0[knob as usize] = to.clamp(knob.least(), 100);
        self
    }

    pub fn is_plain(&self) -> bool {
        self.0 == [0; 10]
    }

    /// The same as a part: -1 to 1.
    fn part(&self, knob: Knob) -> f32 {
        f32::from(self.of(knob)) / 100.0
    }
}

/// How many steps of light the table for bright and dark parts has for one of a colour.
const FINE: usize = 4;

/// A tune made ready for many pixels.
pub struct Tuner {
    /// What becomes of each of the three colours by itself.
    curves: [[f32; 256]; 3],
    /// By how much a pixel is lighter after the bright and the dark parts were changed, by its light.
    gains: Vec<f32>,
    colour: f32,
    vignette: f32,
    /// Nothing but the table is needed.
    is_simple: bool,
}

fn light_of(part: f32) -> f32 {
    if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
}

fn part_of(light: f32) -> f32 {
    if light <= 0.0031308 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }
}

/// How light a colour looks.
fn luma([r, g, b]: [f32; 3]) -> f32 {
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

impl Tuner {
    /// `None` where it changes no pixel by itself. How sharp it is depends on its neighbours and is
    /// done elsewhere ([`sharpened`]).
    pub fn new(tune: Tune) -> Option<Self> {
        if tune.with(Knob::Sharpness, 0).is_plain() {
            return None;
        }
        // two stops to either side
        let gain = (tune.part(Knob::Exposure) * 2.0).exp2();
        let contrast = tune.part(Knob::Contrast);
        let (warmth, tint) = (tune.part(Knob::Warmth), tune.part(Knob::Tint));
        let fade = tune.part(Knob::Fade);
        let casts = [
            1.0 + 0.22 * warmth + 0.06 * tint,
            1.0 + 0.03 * warmth - 0.14 * tint,
            1.0 - 0.26 * warmth + 0.06 * tint,
        ];
        let curve = |cast: f32| {
            std::array::from_fn(|from| {
                let light = light_of(from as f32 / 255.0) * gain;
                // what is white stays white, and what is nearly white comes closer to it
                let light = match gain > 1.0 {
                    true => light * (1.0 + light / (gain * gain)) / (1.0 + light),
                    false => light,
                };
                let part = (part_of(light.clamp(0.0, 1.0)) * cast).clamp(0.0, 1.0);
                let part = match contrast >= 0.0 {
                    true => {
                        let steep = part * part * (3.0 - 2.0 * part);
                        let steeper = steep * steep * (3.0 - 2.0 * steep);
                        let to = steep + (steeper - steep) * contrast;
                        part + (to - part) * contrast
                    }
                    false => part + (0.5 - part) * -contrast * 0.6,
                };
                (part * (1.0 - fade * 0.28) + fade * 0.14) * 255.0
            })
        };
        let (bright, dark) = (tune.part(Knob::Highlights), tune.part(Knob::Shadows));
        let gains = (0..=255 * FINE)
            .map(|step| {
                let y = step as f32 / (255 * FINE) as f32;
                let rest = 1.0 - y;
                1.0 + dark * rest.powi(3) * 1.5 + bright * y * y * rest * 1.8
            })
            .collect();
        let colour = tune.part(Knob::Colour);
        let vignette = tune.part(Knob::Vignette);
        let is_simple = bright == 0.0 && dark == 0.0 && colour == 0.0 && vignette == 0.0;
        Some(Self { curves: casts.map(curve), gains, colour, vignette, is_simple })
    }

    /// `shade` is how much of its light is left where it lies.
    fn pixel(&self, pixel: u32, shade: f32) -> u32 {
        let [alpha, rgb @ ..] = pixel.to_be_bytes();
        if alpha == 0 {
            return pixel;
        }
        let of = [0, 1, 2].map(|nth| self.curves[nth][rgb[nth] as usize]);
        if self.is_simple {
            let [r, g, b] = of.map(|part| (part + 0.5) as u8);
            return u32::from_be_bytes([alpha, r, g, b]);
        }
        let light = luma(of);
        let gain = self.gains[((light * FINE as f32) as usize).min(255 * FINE)] * shade;
        let most = of[0].max(of[1]).max(of[2]);
        let least = of[0].min(of[1]).min(of[2]);
        // what is colourful already gets less of it
        let full = if most > 0.0 { (most - least) / most } else { 0.0 };
        let more = if self.colour > 0.0 { self.colour * (1.2 - 0.9 * full) } else { self.colour };
        let [r, g, b] = of.map(|part| {
            ((light + (part - light) * (1.0 + more)) * gain + 0.5).clamp(0.0, 255.0) as u8
        });
        u32::from_be_bytes([alpha, r, g, b])
    }

    /// Changes all of a sheet, on which the picture's edges lie at `area`.
    pub fn lay(&self, sheet: &mut Sheet<'_>, area: Area) {
        let w = sheet.w;
        let [half_w, half_h] = sides(area).map(|side| (side / 2.0).max(1.0));
        let middle = [area[0][0] + half_w, area[0][1] + half_h];
        sheet.in_rows(|first, part| {
            for (row, pixels) in part.chunks_exact_mut(w).enumerate() {
                if self.vignette == 0.0 {
                    pixels.iter_mut().for_each(|pixel| *pixel = self.pixel(*pixel, 1.0));
                    continue;
                }
                let y = ((first + row) as f32 + 0.5 - middle[1]) / half_h;
                for (x, pixel) in pixels.iter_mut().enumerate() {
                    let x = (x as f32 + 0.5 - middle[0]) / half_w;
                    // 1 in the corners
                    let out = ((x * x + y * y) / 2.0).min(1.0);
                    let out = out * out * (3.0 - 2.0 * out);
                    *pixel = self.pixel(*pixel, 1.0 - self.vignette * 0.78 * out);
                }
            }
        });
    }
}

/// The same with more of what sets each pixel off from those around it, `much` of 0 to 100.
pub fn sharpened(picture: &Pixels, much: i16) -> Pixels {
    let much = f32::from(much) / 100.0 * 1.5;
    let (w, h) = (picture.w, picture.h);
    let light = |pixel: u32| {
        let [_, r, g, b] = pixel.to_be_bytes();
        luma([r, g, b].map(f32::from))
    };
    let mut out = Pixels::clear(w, h);
    Sheet { w, h, of: &mut out.of }.in_rows(|first, part| {
        for (row, pixels) in part.chunks_exact_mut(w).enumerate() {
            let y = first + row;
            let line = |y: usize| &picture.of[y * w..][..w];
            let rows = [line(y.saturating_sub(1)), line(y), line((y + 1).min(h - 1))];
            // one column, the middle row twice
            let column = |x: usize| light(rows[0][x]) + 2.0 * light(rows[1][x]) + light(rows[2][x]);
            let mut three = [column(0), column(0), column(1.min(w - 1))];
            for (x, pixel) in pixels.iter_mut().enumerate() {
                let from = rows[1][x];
                let around = (three[0] + 2.0 * three[1] + three[2]) / 16.0;
                let more = (light(from) - around) * much;
                let [alpha, rgb @ ..] = from.to_be_bytes();
                let [r, g, b] =
                    rgb.map(|part| (f32::from(part) + more + 0.5).clamp(0.0, 255.0) as u8);
                *pixel = u32::from_be_bytes([alpha, r, g, b]);
                three = [three[1], three[2], column((x + 2).min(w - 1))];
            }
        }
    });
    out
}

/// What does this picture good, as far as its light and its colours tell. One that is mostly white,
/// as a screenshot is, is not made darker for it.
pub fn auto(picture: &Pixels) -> Tune {
    let mut lights = [0usize; 256];
    let (mut sums, mut full, mut all) = ([0f32; 3], 0f32, 0usize);
    for pixel in &picture.of {
        let [alpha, rgb @ ..] = pixel.to_be_bytes();
        if alpha < 128 {
            continue;
        }
        let of = rgb.map(f32::from);
        lights[luma(of) as usize] += 1;
        sums.iter_mut().zip(of).for_each(|(sum, part)| *sum += part);
        let most = of[0].max(of[1]).max(of[2]);
        full += if most > 0.0 { (most - of[0].min(of[1]).min(of[2])) / most } else { 0.0 };
        all += 1;
    }
    if all == 0 {
        return Tune::default();
    }
    // the light that so much of the picture stays under
    let under = |part: f32| {
        let mut left = (all as f32 * part) as usize;
        let at = lights.iter().position(|&many| {
            let is_there = many > left;
            left = left.saturating_sub(many);
            is_there
        });
        at.unwrap_or(255) as f32 / 255.0
    };
    let (dark, middle, bright) = (under(0.01), under(0.5), under(0.99));
    let whole = |value: f32| value.round() as i16;
    let stops = 2.2 * (0.45 / middle.max(0.05)).log2();
    let exposure = (stops * 22.0).clamp(-6.0, 46.0);
    let contrast = ((0.92 - (bright - dark)) * 90.0).clamp(0.0, 46.0);
    let shadows = ((0.30 - under(0.25)) * 110.0).clamp(0.0, 30.0);
    let highlights = if under(0.92) > 0.97 { -14.0 } else { 0.0 };
    let [r, g, b] = sums.map(|sum| sum / all as f32);
    let cast = |a: f32, b: f32| (b - a) / (a + b).max(1.0);
    // a sunset is to stay one: only a part of the cast is taken away
    let warmth = (cast(r, b) * 150.0).clamp(-16.0, 16.0);
    let tint = (cast((r + b) / 2.0, g) * 150.0).clamp(-12.0, 12.0);
    let colour = ((0.34 - full / all as f32) * 80.0).clamp(0.0, 20.0);
    let is_grey = full / (all as f32) < 0.02;
    let colours = [warmth, tint, colour].map(|value| if is_grey { 0 } else { whole(value) });
    Tune::default()
        .with(Knob::Exposure, whole(exposure))
        .with(Knob::Contrast, whole(contrast))
        .with(Knob::Highlights, whole(highlights))
        .with(Knob::Shadows, whole(shadows))
        .with(Knob::Warmth, colours[0])
        .with(Knob::Tint, colours[1])
        .with(Knob::Colour, colours[2])
        .with(Knob::Sharpness, 12)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    const AREA: Area = [[0.0; 2], [9.0, 9.0]];

    fn tuned(knob: Knob, to: i16, pixel: u32) -> [u8; 4] {
        let mut of = vec![pixel; 81];
        Tuner::new(Tune::default().with(knob, to))
            .unwrap()
            .lay(&mut Sheet { w: 9, h: 9, of: &mut of }, AREA);
        of[40].to_be_bytes()
    }

    #[test]
    fn each_knob_does_what_it_is_called() {
        let grey = word([120; 3], 255);
        assert!(
            tuned(Knob::Exposure, 50, grey)[1] > 140 && tuned(Knob::Exposure, -50, grey)[1] < 95
        );
        let (dark, light) = (word([60; 3], 255), word([200; 3], 255));
        assert!(
            tuned(Knob::Contrast, 60, dark)[1] < 50 && tuned(Knob::Contrast, 60, light)[1] > 210
        );
        assert!(tuned(Knob::Contrast, -60, dark)[1] > 70);
        let [_, r, _, b] = tuned(Knob::Warmth, 60, grey);
        assert!(r > 125 && b < 110);
        assert!(tuned(Knob::Tint, 60, grey)[2] < 115);
        assert!(
            tuned(Knob::Shadows, 100, dark)[1] > 85 && tuned(Knob::Shadows, 100, light)[1] < 205
        );
        assert!(tuned(Knob::Highlights, -100, light)[1] < 170);
        let [_, r, g, b] = tuned(Knob::Colour, -100, word([200, 40, 90], 255));
        assert!(r.abs_diff(g) < 2 && g.abs_diff(b) < 2);
        assert!(tuned(Knob::Fade, 100, word([0; 3], 255))[1] > 30);
        assert!(Tuner::new(Tune::default()).is_none());
        assert!(Tuner::new(Tune::default().with(Knob::Sharpness, 50)).is_none());
    }

    #[test]
    fn white_and_black_stay_and_what_is_clear_does() {
        for to in [-100, 100] {
            for (knob, _) in Knob::ALL {
                assert_eq!(Tune::default().with(knob, to).of(knob), to.max(knob.least()));
            }
            assert_eq!(tuned(Knob::Exposure, to, word([0; 3], 255))[1], 0);
            assert_eq!(tuned(Knob::Shadows, to, word([255; 3], 255))[1], 255);
            assert_eq!(tuned(Knob::Exposure, to, 0), [0; 4]);
        }
        assert_eq!(tuned(Knob::Exposure, 100, word([255; 3], 255))[1], 255);
        assert_eq!(tuned(Knob::Contrast, 100, word([255; 3], 128)), [128, 255, 255, 255]);
    }

    #[test]
    fn a_vignette_takes_from_the_corners_alone() {
        let mut of = vec![word([200; 3], 255); 81];
        let tuner = Tuner::new(Tune::default().with(Knob::Vignette, 80)).unwrap();
        tuner.lay(&mut Sheet { w: 9, h: 9, of: &mut of }, AREA);
        let light = |at: usize| of[at] & 0xff;
        assert!(light(40) > 197 && light(0) < 110 && light(4) > light(0));
    }

    #[test]
    fn an_edge_gets_sharper_and_a_plain_field_stays() {
        let (w, h) = (8, 4);
        let of = (0..w * h).map(|at| word([if at % w < 4 { 80 } else { 160 }; 3], 255)).collect();
        let sharp = sharpened(&Pixels { w, h, of }, 100);
        let row: Vec<u32> = sharp.of[w..2 * w].iter().map(|pixel| pixel & 0xff).collect();
        assert_eq!((row[0], row[7]), (80, 160));
        assert!(row[3] < 70 && row[4] > 170, "{row:?}");
        assert_eq!(sharpened(&Pixels { w: 1, h: 1, of: vec![7] }, 50).of, [7]);
    }

    #[test]
    fn a_dull_picture_is_helped_and_a_white_page_left_as_light() {
        let of = (0..900).map(|at| word([50 + (at % 40) as u8; 3], 255)).collect();
        let dull = auto(&Pixels { w: 30, h: 30, of });
        assert!(dull.of(Knob::Exposure) > 15 && dull.of(Knob::Contrast) > 15, "{dull:?}");
        assert_eq!(dull.of(Knob::Warmth), 0, "a grey one has no colour to set right");
        let page = (0..900).map(|at| word([if at % 9 == 0 { 20 } else { 250 }; 3], 255)).collect();
        let page = auto(&Pixels { w: 30, h: 30, of: page });
        assert!(page.of(Knob::Exposure) >= -6, "{page:?}");
        assert!(auto(&Pixels::clear(3, 3)).is_plain());
    }
}
