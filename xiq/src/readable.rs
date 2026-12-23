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
/// What small, thin secondary text is lifted to: the picture's rounding takes
/// a little from it, and it is to read at [`SECONDARY`] as drawn.
pub const SMALL: f32 = 3.15;
/// The same margin for small main text, to read at [`MAIN`] as drawn.
pub const SMALL_MAIN: f32 = 4.65;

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

/// `colour` as text on the panel, plain or tinted: [`lift`].
pub fn ink(bg: Rgba, alpha: u8, fg: Rgba, colour: Rgba, brightest: f32, least: f32) -> Rgba {
    lift(bg, alpha, fg, &[&[], &[tint(fg)]], colour, brightest, least)
}

/// `colour` as text on any of `grounds` (each the fills lying on the panel,
/// bottom first): as it is where it reads at `least` to 1, else moved towards
/// the text colour, and past it towards white (black, for dark text), only as
/// far as it takes. An opaque background and none at all leave it.
pub fn lift(bg: Rgba, alpha: u8, fg: Rgba, grounds: &[&[Rgba]], colour: Rgba, brightest: f32, least: f32) -> Rgba {
    let reads = |c: Rgba| worst(bg, alpha, grounds, c, brightest) >= least;
    if alpha == 0 || alpha == 255 || reads(colour) {
        return colour;
    }
    let lighter = luminance(rgb(fg)) > luminance(rgb(bg));
    let end = if lighter { [255; 4] } else { [0, 0, 0, 255] };
    let (from, to) = if reads(fg) { (colour, fg) } else { (fg, end) };
    let towards = |t: f32| [0, 1, 2, 3].map(|i| (f32::from(from[i]) * (1.0 - t) + f32::from(to[i]) * t).round() as u8);
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..8 {
        let mid = (low + high) / 2.0;
        if reads(towards(mid)) {
            high = mid;
        } else {
            low = mid;
        }
    }
    towards(high)
}

/// The tint of a hovered or chosen row.
fn tint(fg: Rgba) -> Rgba {
    [fg[0], fg[1], fg[2], (f32::from(fg[3]) * TINT).round() as u8]
}

/// The worst contrast of `share` of the text colour on the panel, plain or
/// tinted.
pub fn contrast(bg: Rgba, alpha: u8, fg: Rgba, share: f32, brightest: f32) -> f32 {
    let text = [fg[0], fg[1], fg[2], (f32::from(fg[3]) * share).round() as u8];
    worst(bg, alpha, &[&[], &[tint(fg)]], text, brightest)
}

fn rgb(c: Rgba) -> [f32; 3] {
    [c[0], c[1], c[2]].map(f32::from)
}

/// `over`, this strong, on `under`.
fn mix(over: Rgba, under: [f32; 3]) -> [f32; 3] {
    let a = f32::from(over[3]) / 255.0;
    [0, 1, 2].map(|i| f32::from(over[i]) * a + under[i] * (1.0 - a))
}

/// The worst contrast of `text` on any of `grounds`, over black or the
/// brightest backdrop. 0 where the text is lighter than its ground over one
/// and darker over the other (between them it vanishes).
pub fn worst(bg: Rgba, alpha: u8, grounds: &[&[Rgba]], text: Rgba, brightest: f32) -> f32 {
    let (mut worst, mut sides) = (f32::MAX, [false; 2]);
    for behind in [0.0, brightest * 255.0] {
        let panel = mix([bg[0], bg[1], bg[2], alpha], [behind; 3]);
        for fills in grounds {
            let ground = fills.iter().fold(panel, |under, &f| mix(f, under));
            let (t, g) = (luminance(mix(text, ground)), luminance(ground));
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
