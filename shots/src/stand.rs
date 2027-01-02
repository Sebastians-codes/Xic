//! What a picture can stand on: a ground with room around it, its corners round, its shadow below it.
//! Pure.

use crate::draw::{Sheet, from_box};
use crate::pixels::{Pixels, Rgb, mean};
use crate::view::{Area, At, View, sides};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// In the picture's own colours.
    Own,
    Dusk,
    Sea,
    Leaf,
    Night,
    Paper,
    /// Nothing but the shadow is there.
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stand {
    pub ground: Ground,
    /// How much room is around the picture, how round its corners are and how dark its shadow is, each
    /// 0 to 100.
    pub margin: i16,
    pub round: i16,
    pub shadow: i16,
}

/// By name, as they are offered.
pub const GROUNDS: [(&str, Option<Ground>); 8] = [
    ("none", None),
    ("own", Some(Ground::Own)),
    ("dusk", Some(Ground::Dusk)),
    ("sea", Some(Ground::Sea)),
    ("leaf", Some(Ground::Leaf)),
    ("night", Some(Ground::Night)),
    ("paper", Some(Ground::Paper)),
    ("clear", Some(Ground::Clear)),
];

/// The colours from the first corner of a ground to the last.
type Way = [[f32; 3]; 3];

fn way(of: [Rgb; 3]) -> Way {
    of.map(|color| color.map(f32::from))
}

impl Ground {
    /// `small` is a little of the picture.
    fn way(self, small: &Pixels) -> Option<Way> {
        Some(match self {
            Ground::Own => own(small),
            Ground::Dusk => way([[58, 32, 98], [176, 62, 112], [246, 176, 104]]),
            Ground::Sea => way([[12, 50, 84], [28, 122, 158], [146, 222, 206]]),
            Ground::Leaf => way([[18, 62, 52], [64, 142, 98], [218, 228, 132]]),
            Ground::Night => way([[18, 20, 30], [36, 40, 60], [66, 74, 110]]),
            Ground::Paper => way([[250, 247, 240], [236, 231, 221], [218, 211, 197]]),
            Ground::Clear => return None,
        })
    }
}

/// From the darker of the picture's colours to the lighter, and fuller than they are.
fn own(small: &Pixels) -> Way {
    let third = |nth: usize| {
        let rows = small.h * nth / 3..(small.h * (nth + 1) / 3).max(small.h * nth / 3 + 1);
        let of = rows.flat_map(|y| small.of.get(y * small.w..(y + 1) * small.w).unwrap_or(&[]));
        let [_, rgb @ ..] = mean(of.map(|&pixel| (pixel, 1.0))).to_be_bytes();
        let of = rgb.map(f32::from);
        let light = (of[0] + of[1] + of[2]) / 3.0;
        let full = of.map(|part| light + (part - light) * 1.9);
        // neither as light nor as dark as the picture can be, so that it stands out from it
        let to = 46.0 + light * 0.5 + nth as f32 * 22.0;
        full.map(|part| (part * to / light.max(1.0)).clamp(0.0, 235.0))
    };
    [third(0), third(1), third(2)]
}

impl Stand {
    pub fn on(ground: Ground) -> Self {
        Self { ground, margin: 35, round: 30, shadow: 55 }
    }

    /// The room around a picture so large, in pixels of it.
    pub fn margin(&self, [w, h]: At) -> f32 {
        (w.max(h) * 0.22 * f32::from(self.margin) / 100.0).round()
    }

    /// All of it, where the picture lies at `area`.
    pub fn outer(&self, area: Area) -> Area {
        let by = self.margin(sides(area));
        [area[0].map(|at| at - by), area[1].map(|at| at + by)]
    }

    /// Puts itself below the picture that is in the sheet and lies at `area` of it. What is outside
    /// the picture, and what its round corners take away, goes.
    pub fn lay(&self, sheet: &mut Sheet<'_>, area: Area, view: View, small: &Pixels) {
        let [w, h] = sides(area);
        let (inner, outer) = (area, self.outer(area));
        let [inner, outer] = [inner, outer].map(|area| area.map(|at| view.shown(at)));
        let round = w.min(h) * 0.09 * f32::from(self.round) / 100.0 * view.scale;
        let deep = f32::from(self.shadow) / 100.0;
        let reach = (w.max(h) * 0.055).max(1.0) * view.scale * (0.4 + deep * 0.6);
        let way = self.ground.way(small);
        let (wide, long) = (sheet.w, sides(outer));
        let shaded = inner.map(|[x, y]| [x, y + reach * 0.35]);
        let edges = [0, 1].map(|side| {
            let end = [sheet.w, sheet.h][side] as f32;
            [outer[0][side], outer[1][side]].map(|v| v.round().clamp(0.0, end) as usize)
        });
        sheet.in_rows(|first, part| {
            for (row, pixels) in part.chunks_exact_mut(wide).enumerate() {
                let y = first + row;
                if !(edges[1][0]..edges[1][1]).contains(&y) {
                    pixels.fill(0);
                    continue;
                }
                pixels[..edges[0][0]].fill(0);
                pixels[edges[0][1]..].fill(0);
                for (x, pixel) in pixels[edges[0][0]..edges[0][1]].iter_mut().enumerate() {
                    let at = [edges[0][0] + x, y].map(|v| v as f32 + 0.5);
                    let seen = (0.5 - from_box(at, inner, round)).clamp(0.0, 1.0);
                    let [alpha, rgb @ ..] = pixel.to_be_bytes();
                    let over = f32::from(alpha) / 255.0 * seen;
                    if over >= 1.0 {
                        continue;
                    }
                    let far = from_box(at, shaded, round + reach * 0.3).max(0.0) / reach;
                    let dark = deep * 0.62 * (1.0 - far).max(0.0).powi(2);
                    let below = way.map(|way| {
                        let along = [0, 1].map(|side| (at[side] - outer[0][side]) / long[side]);
                        let along = (along[0] * 0.45 + along[1] * 0.55) * 2.0;
                        let nth = (along as usize).min(1);
                        let part = along - nth as f32;
                        [0, 1, 2].map(|c| way[nth][c] + (way[nth + 1][c] - way[nth][c]) * part)
                    });
                    *pixel = match below {
                        Some(below) => {
                            let [r, g, b] = [0, 1, 2].map(|nth| {
                                let below = below[nth] * (1.0 - dark);
                                let top = f32::from(rgb[nth]);
                                (below + (top - below) * over + 0.5) as u8
                            });
                            u32::from_be_bytes([255, r, g, b])
                        }
                        None => {
                            let all = over + dark * (1.0 - over);
                            let [r, g, b] = rgb.map(|part| match all > 0.0 {
                                true => (f32::from(part) * over / all + 0.5) as u8,
                                false => 0,
                            });
                            u32::from_be_bytes([(all * 255.0 + 0.5) as u8, r, g, b])
                        }
                    };
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    #[test]
    fn a_picture_stands_on_it_with_round_corners_and_a_shadow() {
        let area = [[0.0; 2], [100.0, 60.0]];
        let small = Pixels { w: 2, h: 2, of: vec![word([200, 80, 20], 255); 4] };
        let laid = |ground: Ground| {
            let stand = Stand::on(ground);
            assert_eq!(stand.outer(area), [[-8.0; 2], [108.0, 68.0]]);
            let (w, h) = (120, 80);
            let mut of = vec![word([1, 2, 3], 255); w * h];
            let view = View { scale: 1.0, at: [-10.0; 2] };
            stand.lay(&mut Sheet { w, h, of: &mut of }, area, view, &small);
            of
        };
        for (_, ground) in GROUNDS {
            let Some(ground) = ground else { continue };
            let of = laid(ground);
            let at = |x: usize, y: usize| of[y * 120 + x].to_be_bytes();
            assert_eq!(at(60, 40), [255, 1, 2, 3], "the picture is as it was");
            assert_eq!(at(0, 0), [0; 4], "outside there is nothing");
            assert_eq!(at(3, 40)[0] == 255, ground != Ground::Clear);
            assert_ne!(at(10, 10), [255, 1, 2, 3], "its corner is round");
            let light = |[_, r, g, b]: [u8; 4]| [r, g, b].into_iter().map(u32::from).sum::<u32>();
            if ground != Ground::Clear {
                assert!(light(at(60, 72)) < light(at(117, 72)), "{ground:?}: darker below it");
            }
        }
    }
}
