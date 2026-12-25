//! The border: one line round the bar, the dock, the panels, menus and
//! applets, and round the compositor's windows, set in one place (Settings →
//! Theme). Its colours follow the accent, and that the wallpaper where it is
//! to, frosted as accents are.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use super::Rgba;

pub const STYLES: [&str; 4] = ["Off", "Subtle", "Accent", "Two colours"];
pub const OFF: u8 = 0;
/// A faint line of the text's colour.
pub const SUBTLE: u8 = 1;
pub const ACCENT: u8 = 2;
/// From the accent to the colour beside it on the wheel.
pub const TWO: u8 = 3;
pub const WIDEST: u8 = 6;
/// Which way two colours run, in degrees: 0 is to the right, 90 down.
pub const ANGLE: i32 = 135;

static STYLE: AtomicU8 = AtomicU8::new(OFF);
static WIDTH: AtomicU8 = AtomicU8::new(1);
/// How large xiq is drawn on the monitor being drawn, in percent.
static SIZE: AtomicU8 = AtomicU8::new(100);

pub fn style() -> u8 {
    STYLE.load(Relaxed)
}
pub fn set_style(style: u8) {
    STYLE.store(style.min(TWO), Relaxed);
}

/// In the screen's pixels, 1 to [`WIDEST`].
pub fn width() -> u8 {
    WIDTH.load(Relaxed)
}
pub fn set_width(width: u8) {
    WIDTH.store(width.clamp(1, WIDEST), Relaxed);
}

/// A monitor's surfaces are drawn this large until told otherwise: the line
/// on them stays as wide as the windows', which that size is not for.
pub fn set_size(scale: f32) {
    SIZE.store((scale * 100.0).round().clamp(50.0, 250.0) as u8, Relaxed);
}

/// A line's colours, from one side to the other, and its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub from: Rgba,
    pub to: Rgba,
    pub width: f32,
}

/// The border of what xiq draws now, in its layout's pixels (`None`: off).
pub fn line() -> Option<Line> {
    line_in(super::accent_solid()).map(|l| at_size(l, SIZE.load(Relaxed)))
}

fn at_size(line: Line, percent: u8) -> Line {
    Line { width: line.width * 100.0 / f32::from(percent), ..line }
}

/// The border with `accent` for the theme's, in the screen's pixels.
pub fn line_in(accent: Rgba) -> Option<Line> {
    line_of(style(), f32::from(width()), accent, super::frosts_accents())
}

fn line_of(style: u8, width: f32, accent: Rgba, frosted: bool) -> Option<Line> {
    let [from, to] = match style {
        OFF => return None,
        SUBTLE => [super::fg_alpha(0.22); 2],
        _ => marks_of(style, accent, frosted),
    };
    Some(Line { from, to, width })
}

/// What a compositor marks things with (the chosen of its cards): the
/// border's two ends, or those it would have where it has no accent.
pub fn marks_in(accent: Rgba) -> [Rgba; 2] {
    marks_of(style(), accent, super::frosts_accents())
}

fn marks_of(style: u8, accent: Rgba, frosted: bool) -> [Rgba; 2] {
    let beside = if style == ACCENT { accent } else { turned(accent) };
    [accent, beside].map(|c| {
        let c = legible(c);
        let [r, g, b, a] = if frosted { super::frosted(c) } else { c };
        [r, g, b, (f32::from(a) * 0.9) as u8]
    })
}

/// How far round the wheel the other colour is.
const TURN: f32 = 40.0 / 360.0;

fn turned(accent: Rgba) -> Rgba {
    let (h, s, v) = super::to_hsv(accent);
    super::hsv(h + TURN, s, v)
}

/// What the line keeps its relative luminance within, so that it stands out
/// from a white wallpaper and from a black one by 3 to 1.
const DARKEST: f32 = 0.1;
const LIGHTEST: f32 = 0.3;

fn linear(channel: u8) -> f32 {
    let c = f32::from(channel) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn encoded(linear: f32) -> u8 {
    let c = if linear <= 0.003_130_8 { linear * 12.92 } else { 1.055 * linear.powf(1.0 / 2.4) - 0.055 };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The colour, darkened or lightened until it can be seen on light and dark.
fn legible(c: Rgba) -> Rgba {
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
    let [r, g, b] = lin.map(encoded);
    [r, g, b, 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast of a colour against a wallpaper of one grey.
    fn contrast([r, g, b, _]: Rgba, grey: u8) -> f32 {
        let own = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
        let other = linear(grey);
        (own.max(other) + 0.05) / (own.min(other) + 0.05)
    }

    #[test]
    fn any_accent_gives_a_line_seen_on_white_and_on_black() {
        for [r, g, b] in [[0xff, 0xff, 0xff], [0, 0, 0], [0, 0, 0xff], [0xf3, 0xbe, 0x7c], [0x6e, 0x94, 0xb2]] {
            for end in marks_of(TWO, [r, g, b, 0xff], false) {
                assert!(contrast(end, 0xff) >= 2.9, "{end:?} on white");
                assert!(contrast(end, 0) >= 2.9, "{end:?} on black");
            }
        }
    }

    #[test]
    fn each_style_has_its_colours_and_all_the_same_width() {
        const ROSE: Rgba = [0xd8, 0x64, 0x7e, 0xff];
        let line = |style| line_of(style, 3.0, ROSE, false);
        assert_eq!(line(OFF), None);
        let [subtle, accent, two] = [SUBTLE, ACCENT, TWO].map(|style| line(style).unwrap());
        assert!([subtle, accent, two].iter().all(|l| l.width == 3.0));
        assert!(subtle.from == subtle.to && subtle.from[3] < 80, "as faint at both ends");
        assert_eq!(accent.from, accent.to);
        assert_eq!(accent.from[..3], ROSE[..3], "in range, it is the accent itself");
        assert_eq!(two.from, accent.from);
        assert_ne!(two.to, two.from);
    }

    #[test]
    fn a_frosted_accent_gives_a_frosted_line() {
        const ROSE: Rgba = [0xd8, 0x64, 0x7e, 0xff];
        let [plain, frosted] = [false, true].map(|f| line_of(ACCENT, 1.0, ROSE, f).unwrap().from);
        assert!(frosted[3] < plain[3] && frosted[1] > plain[1], "{plain:?} {frosted:?}");
        assert_eq!(line_of(SUBTLE, 1.0, ROSE, false), line_of(SUBTLE, 1.0, ROSE, true), "it has no accent in it");
    }

    /// The windows' is not drawn larger with xiq, so xiq's is not either.
    #[test]
    fn a_larger_xiq_has_no_wider_line() {
        let line = line_of(ACCENT, 2.0, [255; 4], false).unwrap();
        for percent in [80, 100, 125, 150] {
            let drawn = at_size(line, percent).width * f32::from(percent) / 100.0;
            assert!((drawn - 2.0).abs() < 0.001, "{drawn} at {percent}%");
        }
    }

    #[test]
    fn without_a_border_things_are_marked_in_two_colours() {
        const ROSE: Rgba = [0xd8, 0x64, 0x7e, 0xff];
        assert_eq!(marks_of(OFF, ROSE, false), marks_of(TWO, ROSE, false));
        assert_eq!(marks_of(SUBTLE, ROSE, false), marks_of(TWO, ROSE, false));
    }
}
