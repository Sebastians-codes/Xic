//! The border: one line round the bar, the dock, the panels, menus and
//! applets, and round the compositor's windows, set in one place (Settings →
//! Theme). Its colours follow the accent, and that the wallpaper where it is
//! to, frosted as accents are.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use super::Rgba;

pub const STYLES: [&str; 4] = ["Off", "Subtle", "Accent", "Blend"];
pub const OFF: u8 = 0;
/// A faint line of the text's colour.
pub const SUBTLE: u8 = 1;
pub const ACCENT: u8 = 2;
/// Through the accents in use; of one alone, to the colour beside it on the wheel.
pub const BLEND: u8 = 3;
pub const WIDEST: u8 = 6;
/// Which way a blend runs, in degrees: 0 is to the right, 90 down.
pub const ANGLE: i32 = 135;

static STYLE: AtomicU8 = AtomicU8::new(OFF);
static WIDTH: AtomicU8 = AtomicU8::new(1);
/// How large xiq is drawn on the monitor being drawn, in percent.
static SIZE: AtomicU8 = AtomicU8::new(100);

pub fn style() -> u8 {
    STYLE.load(Relaxed)
}
pub fn set_style(style: u8) {
    STYLE.store(style.min(BLEND), Relaxed);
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

/// A line's colours: from one side, over what it passes half way, to the other.
pub type Run = [Rgba; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub run: Run,
    pub width: f32,
}

impl Line {
    /// The one colour it has, if it is no blend.
    pub fn plain(&self) -> Option<Rgba> {
        let [from, middle, to] = self.run;
        (from == middle && middle == to).then_some(from)
    }
}

/// The border of what xiq draws now, in its layout's pixels (`None`: off).
pub fn line() -> Option<Line> {
    line_in(super::accents::solid()).map(|l| at_size(l, SIZE.load(Relaxed)))
}

fn at_size(line: Line, percent: u8) -> Line {
    Line { width: line.width * 100.0 / f32::from(percent), ..line }
}

/// The border with these for the accents in use, in the screen's pixels.
pub fn line_in(accents: [Rgba; 3]) -> Option<Line> {
    line_of(style(), f32::from(width()), accents, super::frosts_accents())
}

fn line_of(style: u8, width: f32, accents: [Rgba; 3], frosted: bool) -> Option<Line> {
    let run = match style {
        OFF => return None,
        SUBTLE => [super::fg_alpha(0.22); 3],
        _ => marks_of(style, accents, frosted),
    };
    Some(Line { run, width })
}

/// What a compositor marks things with (the chosen of its cards): the
/// border's colours, or those it would have where it has no accent.
pub fn marks_in(accents: [Rgba; 3]) -> Run {
    marks_of(style(), accents, super::frosts_accents())
}

/// For what can draw no more than two colours: the first two accents.
pub fn two([first, second, _]: [Rgba; 3]) -> [Rgba; 3] {
    [first, second, first]
}

/// Three go with the first in the middle, where most of a window's line is: two
/// of its corners are in it, and each of the others has one.
fn marks_of(style: u8, [first, second, third]: [Rgba; 3], frosted: bool) -> Run {
    let over = |to: Rgba| [first, std::array::from_fn(|k| first[k].midpoint(to[k])), to];
    let run = match third == first {
        _ if style == ACCENT => [first; 3],
        true if second == first => over(turned(first)),
        true => over(second),
        false => [second, first, third],
    };
    run.map(|c| {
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
            for colour in marks_of(BLEND, [[r, g, b, 0xff]; 3], false) {
                assert!(contrast(colour, 0xff) >= 2.9, "{colour:?} on white");
                assert!(contrast(colour, 0) >= 2.9, "{colour:?} on black");
            }
        }
    }

    const ROSE: Rgba = [0xd8, 0x64, 0x7e, 0xff];
    const BLUE: Rgba = [0x50, 0x80, 0xc0, 0xff];
    const MOSS: Rgba = [0x60, 0x90, 0x50, 0xff];

    #[test]
    fn each_style_has_its_colours_and_all_the_same_width() {
        let line = |style| line_of(style, 3.0, [ROSE; 3], false);
        assert_eq!(line(OFF), None);
        let [subtle, accent, blend] = [SUBTLE, ACCENT, BLEND].map(|style| line(style).unwrap());
        assert!([subtle, accent, blend].iter().all(|l| l.width == 3.0));
        assert!(subtle.plain().is_some_and(|c| c[3] < 80), "as faint all along");
        assert_eq!(accent.plain().unwrap()[..3], ROSE[..3], "in range, it is the accent itself");
        assert_eq!(blend.run[0], accent.run[0]);
        assert!(blend.plain().is_none() && blend.run[2] != blend.run[0]);
    }

    #[test]
    fn a_blend_goes_through_the_accents_in_use() {
        let run = |accents| marks_of(BLEND, accents, false).map(|[r, g, b, _]| [r, g, b]);
        let of = |[r, g, b, _]: Rgba| [r, g, b];
        let three = run([ROSE, BLUE, MOSS]);
        assert_eq!(three, [BLUE, ROSE, MOSS].map(of), "the first in the middle");
        let [from, middle, to] = run([ROSE, BLUE, ROSE]);
        assert_eq!([from, to], [ROSE, BLUE].map(of));
        assert!((0..3).all(|k| middle[k].abs_diff(from[k].midpoint(to[k])) < 12), "{middle:?}");
        assert_eq!(two([ROSE, BLUE, MOSS]), [ROSE, BLUE, ROSE]);
        assert_eq!(marks_of(ACCENT, [ROSE, BLUE, MOSS], false), marks_of(ACCENT, [ROSE; 3], false));
    }

    #[test]
    fn a_frosted_accent_gives_a_frosted_line() {
        let [plain, frosted] = [false, true].map(|f| line_of(ACCENT, 1.0, [ROSE; 3], f).unwrap().run[0]);
        assert!(frosted[3] < plain[3] && frosted[1] > plain[1], "{plain:?} {frosted:?}");
        assert_eq!(line_of(SUBTLE, 1.0, [ROSE; 3], false), line_of(SUBTLE, 1.0, [ROSE; 3], true), "it has no accent in it");
    }

    /// The windows' is not drawn larger with xiq, so xiq's is not either.
    #[test]
    fn a_larger_xiq_has_no_wider_line() {
        let line = line_of(ACCENT, 2.0, [[255; 4]; 3], false).unwrap();
        for percent in [80, 100, 125, 150] {
            let drawn = at_size(line, percent).width * f32::from(percent) / 100.0;
            assert!((drawn - 2.0).abs() < 0.001, "{drawn} at {percent}%");
        }
    }

    #[test]
    fn without_a_border_things_are_marked_in_a_blend() {
        for accents in [[ROSE; 3], [ROSE, BLUE, MOSS]] {
            assert_eq!(marks_of(OFF, accents, false), marks_of(BLEND, accents, false));
            assert_eq!(marks_of(SUBTLE, accents, false), marks_of(BLEND, accents, false));
        }
    }
}
