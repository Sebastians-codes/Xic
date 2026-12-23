//! Keeps text readable on a see-through background: how much of what is
//! behind it such a background has to cover, and how strong secondary text
//! has to be on it, for the worst that can lie behind.
//!
//! Over dark content the text reads anyway, so the worst is the brightest the
//! backdrop can be: white, or xic's `blur-ceiling` where it blurs. (For dark
//! text on a light background the worst is black; both ends are tried.)

use crate::config::Rgba;

/// WCAG's least contrast for text and for large or secondary text.
pub const MAIN: f32 = 4.5;
pub const SECONDARY: f32 = 3.0;

/// The strongest secondary text is made before the background is made to
/// cover more instead: stronger and it would pass for main text.
const DIM_MOST: f32 = 0.65;

/// How much of the text colour lies over a hovered or chosen row.
const TINT: f32 = 0.08;

/// The least alpha from `alpha` up at which `fg` on `bg` reads over anything
/// no brighter than `brightest` (1 is white). No background (0), an opaque one
/// and a theme whose text no background can save keep their own.
pub fn cover(bg: Rgba, alpha: u8, fg: Rgba, brightest: f32) -> u8 {
    let reads = |a: u8| contrast(bg, a, fg, 1.0, brightest) >= MAIN && contrast(bg, a, fg, DIM_MOST, brightest) >= SECONDARY;
    if alpha == 0 || alpha == 255 || reads(alpha) || !reads(255) {
        return alpha;
    }
    let (mut low, mut high) = (alpha, 255);
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if reads(mid) {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

/// The share of the text colour secondary text has on `bg` at `alpha`: `base`,
/// or as much more as it takes to read. An opaque background and none at all
/// leave it.
pub fn dim_share(bg: Rgba, alpha: u8, fg: Rgba, brightest: f32, base: f32) -> f32 {
    let reads = |share: f32| contrast(bg, alpha, fg, share, brightest) >= SECONDARY;
    if alpha == 0 || alpha == 255 || reads(base) || !reads(1.0) {
        return base;
    }
    let (mut low, mut high) = (base, 1.0f32);
    for _ in 0..8 {
        let mid = (low + high) / 2.0;
        if reads(mid) {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

/// `colour` as text (a warning, a notice): as it is where it reads at `least`
/// to 1, else moved towards the text colour only as far as it takes. An opaque
/// background and none at all leave it.
pub fn ink(bg: Rgba, alpha: u8, fg: Rgba, colour: Rgba, brightest: f32, least: f32) -> Rgba {
    let towards = |t: f32| {
        let mix = |i: usize| (f32::from(colour[i]) * (1.0 - t) + f32::from(fg[i]) * t).round() as u8;
        [mix(0), mix(1), mix(2), colour[3]]
    };
    let reads = |t: f32| worst(bg, alpha, fg, towards(t), f32::from(colour[3]) / 255.0, brightest) >= least;
    if alpha == 0 || alpha == 255 || reads(0.0) || !reads(1.0) {
        return colour;
    }
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..8 {
        let mid = (low + high) / 2.0;
        if reads(mid) {
            high = mid;
        } else {
            low = mid;
        }
    }
    towards(high)
}

/// The worst contrast of `share` of the text colour ([`worst`]).
pub fn contrast(bg: Rgba, alpha: u8, fg: Rgba, share: f32, brightest: f32) -> f32 {
    worst(bg, alpha, fg, fg, f32::from(fg[3]) / 255.0 * share, brightest)
}

/// The worst contrast of `text`, this `strong`, on `bg` at `alpha`: over black
/// or the brightest backdrop, plain or tinted with the text colour. 0 where the text is lighter than the
/// background over one and darker over the other (between them it vanishes).
fn worst(bg: Rgba, alpha: u8, fg: Rgba, text: Rgba, strong: f32, brightest: f32) -> f32 {
    let mix = |over: [f32; 3], a: f32, under: [f32; 3]| [0, 1, 2].map(|i| over[i] * a + under[i] * (1.0 - a));
    let rgb = |c: Rgba| [c[0], c[1], c[2]].map(f32::from);
    let strength = f32::from(fg[3]) / 255.0;
    let (mut worst, mut sides) = (f32::MAX, [false; 2]);
    for behind in [0.0, brightest * 255.0] {
        let panel = mix(rgb(bg), f32::from(alpha) / 255.0, [behind; 3]);
        for tint in [0.0, TINT * strength] {
            let ground = mix(rgb(fg), tint, panel);
            let text = mix(rgb(text), strong, ground);
            let (t, g) = (luminance(text), luminance(ground));
            sides[usize::from(t < g)] = true;
            worst = worst.min((t.max(g) + 0.05) / (t.min(g) + 0.05));
        }
    }
    if sides == [true; 2] { 0.0 } else { worst }
}

/// WCAG's relative luminance.
fn luminance(c: [f32; 3]) -> f32 {
    let linear = |v: f32| {
        let v = v / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
}

#[cfg(test)]
mod tests;
