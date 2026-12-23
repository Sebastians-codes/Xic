//! The colours xiq's theme gives xic's focus ring and shadows. Pure.

use crate::config::{self, Rgba};

/// What the ring keeps its relative luminance within, so that it stands out
/// from a white wallpaper and from a black one by 3 to 1.
const DARKEST: f32 = 0.1;
const LIGHTEST: f32 = 0.3;
/// How far round the hues the ring's gradient runs.
const TURN: f32 = 40.0 / 360.0;
/// A shadow is the background's colour, but never lighter than this.
const SHADE: f32 = 0.35;
const LIGHTEST_SHADE: f32 = 32.0;

fn linear(channel: u8) -> f32 {
    let c = f32::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn encoded(linear: f32) -> u8 {
    let c = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

fn packed([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

/// The colour, darkened or lightened until it can be seen on light and dark.
fn legible(c: Rgba) -> u32 {
    let lin = [linear(c[0]), linear(c[1]), linear(c[2])];
    let luminance = 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
    let lin = if luminance > LIGHTEST {
        lin.map(|v| v * LIGHTEST / luminance)
    } else if luminance < DARKEST {
        let white = (DARKEST - luminance) / (1.0 - luminance);
        lin.map(|v| v + (1.0 - v) * white)
    } else {
        lin
    };
    packed(lin.map(encoded))
}

/// The settings the theme sets, in [`colours`]' order.
pub const NAMES: [&str; 3] = ["focus-ring", "focus-ring-end", "shadow-colour"];

/// The ring's two ends and the shadows' colour, each `0xRRGGBB`.
pub fn colours(accent: Rgba, background: Rgba) -> [u32; 3] {
    let (h, s, v) = config::to_hsv(accent);
    let turned = config::hsv(h + TURN, s, v);
    let [r, g, b, _] = background;
    let brightest = f32::from(r.max(g).max(b).max(1));
    let shade = SHADE.min(LIGHTEST_SHADE / brightest);
    let shadow = [r, g, b].map(|c| (f32::from(c) * shade).round() as u8);
    [legible(accent), legible(turned), packed(shadow)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast of `0xRRGGBB` against a wallpaper of one grey.
    fn contrast(colour: u32, grey: u8) -> f32 {
        let [_, r, g, b] = colour.to_be_bytes();
        let own = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
        let other = linear(grey);
        (own.max(other) + 0.05) / (own.min(other) + 0.05)
    }

    #[test]
    fn any_accent_gives_a_ring_seen_on_white_and_on_black() {
        let accents = [
            [0xff, 0xff, 0xff],
            [0, 0, 0],
            [0, 0, 0xff],
            [0xf3, 0xbe, 0x7c],
            [0x6e, 0x94, 0xb2],
        ];
        for [r, g, b] in accents {
            for end in &colours([r, g, b, 0xff], [0, 0, 0, 0xff])[..2] {
                assert!(contrast(*end, 0xff) >= 2.9, "{end:06x} on white");
                assert!(contrast(*end, 0) >= 2.9, "{end:06x} on black");
            }
        }
    }

    #[test]
    fn a_colour_in_range_is_kept_and_its_gradient_turns_the_hue() {
        let [start, end, _] = colours([0x6e, 0x94, 0xb2, 0xff], [0, 0, 0, 0xff]);
        assert_eq!(start, 0x6e94b2);
        assert_ne!(end, start);
    }

    #[test]
    fn a_shadow_is_dark_whatever_the_background() {
        for background in [[0xff, 0xff, 0xff], [0x1c, 0x1c, 0x24], [0, 0, 0]] {
            let [r, g, b] = background;
            let shadow = colours([0; 4], [r, g, b, 0xff])[2];
            assert!(
                shadow.to_be_bytes().iter().all(|&c| c <= 32),
                "{shadow:06x}"
            );
        }
    }
}
