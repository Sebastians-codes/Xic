//! What xiq's theme sets on xic: the border of its windows, what it marks
//! things with, and its shadows' colour. Pure.

use super::super::Theme;
use crate::config::{border, Rgba};

/// The one border's, for the windows: set in Settings → Theme for all of the
/// desktop, so nothing else sets or saves them.
pub const BORDER: [&str; 6] = ["focus-ring", "focus-ring-end", "focus-ring-angle", "focus-ring-opacity", "client-ring", "client-ring-width"];
/// How long a change of the colours takes, as long as xiq's own does.
pub const FADE: &str = "colour-fade-ms";
/// This one can be set by hand over the theme's.
pub const SHADOW: &str = "shadow-colour";

/// A shadow is the background's colour, but never lighter than this.
const SHADE: f32 = 0.35;
const LIGHTEST_SHADE: f32 = 32.0;

fn hex([r, g, b, _]: Rgba) -> String {
    format!("{r:02x}{g:02x}{b:02x}")
}

fn shadow([r, g, b, _]: Rgba) -> Rgba {
    let brightest = f32::from(r.max(g).max(b).max(1));
    let shade = SHADE.min(LIGHTEST_SHADE / brightest);
    let [r, g, b] = [r, g, b].map(|c| (f32::from(c) * shade).round() as u8);
    [r, g, b, 255]
}

/// Each setting and what it is to be, in the order they are to be sent:
/// `focus-ring` is both ends of the ring until the other is set.
pub fn settings(theme: &Theme) -> [(&'static str, String); 7] {
    let [from, to] = theme.marks;
    let [ring, end, angle, opacity, own, width] = BORDER;
    // A faint border has a colour of its own: what is marked is to be seen.
    let line = theme.border.filter(|l| [l.from, l.to] != theme.marks);
    [
        (ring, hex(from)),
        (end, hex(to)),
        (angle, border::ANGLE.to_string()),
        (opacity, format!("{:.3}", (f32::from(from[3]) / 255.0).max(0.01))),
        (own, line.map_or("auto".into(), |l| format!("{}{:02x}", hex(l.from), l.from[3]))),
        (width, theme.border.map_or(0, |l| l.width as u8).to_string()),
        (SHADOW, hex(shadow(theme.background))),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::border::Line;

    const MARKS: [Rgba; 2] = [[0xd8, 0x64, 0x7e, 0x80], [0xd8, 0x86, 0x64, 0x80]];

    fn told(border: Option<Line>) -> Vec<String> {
        let theme = Theme { border, marks: MARKS, background: [0, 0, 0, 255] };
        settings(&theme).map(|(_, value)| value).to_vec()
    }

    #[test]
    fn a_border_in_the_accent_is_the_ring_itself() {
        let line = Line { from: MARKS[0], to: MARKS[1], width: 3.0 };
        assert_eq!(told(Some(line)), ["d8647e", "d88664", "135", "0.502", "auto", "3", "000000"]);
    }

    #[test]
    fn a_faint_border_leaves_what_is_marked_as_clear_as_it_was() {
        let faint = [0xe1, 0xe1, 0xe1, 0x38];
        let line = Line { from: faint, to: faint, width: 1.0 };
        assert_eq!(told(Some(line)), ["d8647e", "d88664", "135", "0.502", "e1e1e138", "1", "000000"]);
        assert_eq!(told(None)[..5], told(Some(Line { from: MARKS[0], to: MARKS[1], width: 1.0 }))[..5]);
        assert_eq!(told(None)[5], "0", "off has no width");
    }

    #[test]
    fn a_shadow_is_dark_whatever_the_background() {
        for background in [[0xff, 0xff, 0xff, 0xff], [0x1c, 0x1c, 0x24, 0xff], [0, 0, 0, 0xff]] {
            let shadow = shadow(background);
            assert!(shadow[..3].iter().all(|&c| c <= 32), "{shadow:?}");
        }
    }
}
