//! What xiq's theme sets on xic: the border of its windows, what it marks
//! things with, and its shadows' colour. Pure.

use super::super::Theme;
use crate::config::border::{self, Run};
use crate::config::Rgba;

/// The one border's, for the windows: set in Settings → Theme for all of the
/// desktop, so nothing else sets or saves them.
pub const BORDER: [&str; 7] = ["focus-ring", "focus-ring-end", "focus-ring-angle", "focus-ring-opacity", "client-ring", "client-ring-width", EACH];
/// The ring's colours on each monitor, whose wallpapers may differ.
pub const EACH: &str = "ring-colours";
/// The three accents of each monitor, which xic hands on to programs.
pub const ACCENTS: &str = "accents";
/// How long a change of the colours takes, as long as xiq's own does.
pub const FADE: &str = "colour-fade-ms";
/// This one can be set by hand over the theme's.
pub const SHADOW: &str = "shadow-colour";

/// The ground of windows' titlebars is the background's colour.
pub const TITLEBAR: &str = "titlebar-colour";

/// Whether a setting is the theme's alone: nothing else sets or saves it.
pub fn owns(name: &str) -> bool {
    BORDER.contains(&name) || [FADE, TITLEBAR, ACCENTS].contains(&name)
}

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
pub fn settings(theme: &Theme) -> Vec<(&'static str, String)> {
    let [from, _, to] = theme.marks;
    let [ring, end, angle, opacity, own, width, each] = BORDER;
    // A faint border has a colour of its own: what is marked is to be seen.
    let line = theme.border.filter(|l| l.run != theme.marks);
    let mut all = vec![
        (ring, hex(from)),
        (end, hex(to)),
        (angle, border::ANGLE.to_string()),
        (opacity, format!("{:.3}", (f32::from(from[3]) / 255.0).max(0.01))),
        (own, line.map_or("auto".into(), |l| format!("{}{:02x}", hex(l.run[0]), l.run[0][3]))),
        (width, theme.border.map_or(0, |l| l.width as u8).to_string()),
        (SHADOW, hex(shadow(theme.background))),
        (TITLEBAR, hex(theme.background)),
    ];
    if !theme.each.is_empty() {
        let run = |run: &Run| match *run {
            [from, middle, to] if from == middle && middle == to => vec![from, to],
            [from, middle, to] => vec![from, middle, to],
        };
        let rings = theme.each.iter().map(|(name, all)| format!("{name}@{}", run(all).into_iter().map(hex).collect::<Vec<_>>().join(",")));
        all.push((each, rings.collect::<Vec<_>>().join(";")));
    }
    if !theme.accents.is_empty() {
        let accents = theme.accents.iter().map(|(name, all)| format!("{name}@{}", all.map(hex).join(",")));
        all.push((ACCENTS, accents.collect::<Vec<_>>().join(";")));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::border::Line;

    const MARKS: Run = [[0xd8, 0x64, 0x7e, 0x80], [0xd8, 0x75, 0x71, 0x80], [0xd8, 0x86, 0x64, 0x80]];

    fn told(border: Option<Line>) -> Vec<String> {
        let theme = Theme { border, marks: MARKS, each: Vec::new(), accents: Vec::new(), background: [0, 0, 0, 255] };
        settings(&theme).into_iter().map(|(_, value)| value).collect()
    }

    #[test]
    fn a_border_in_the_accent_is_the_ring_itself() {
        let line = Line { run: MARKS, width: 3.0 };
        assert_eq!(told(Some(line)), ["d8647e", "d88664", "135", "0.502", "auto", "3", "000000", "000000"]);
    }

    #[test]
    fn a_faint_border_leaves_what_is_marked_as_clear_as_it_was() {
        let faint = [0xe1, 0xe1, 0xe1, 0x38];
        let line = Line { run: [faint; 3], width: 1.0 };
        assert_eq!(told(Some(line)), ["d8647e", "d88664", "135", "0.502", "e1e1e138", "1", "000000", "000000"]);
        assert_eq!(told(None)[..5], told(Some(Line { run: MARKS, width: 1.0 }))[..5]);
        assert_eq!(told(None)[5], "0", "off has no width");
    }

    #[test]
    fn each_monitor_s_ring_is_told_in_one() {
        let mut theme = Theme { border: None, marks: MARKS, accents: Vec::new(), each: vec![("eDP-2".into(), MARKS), ("HDMI-A-1".into(), [[0, 0, 0xff, 0x80]; 3])], background: [0, 0, 0, 255] };
        assert_eq!(settings(&theme).pop(), Some((EACH, "eDP-2@d8647e,d87571,d88664;HDMI-A-1@0000ff,0000ff".into())));
        let [one, _, two] = MARKS;
        theme.accents = vec![("eDP-2".into(), [one, two, one]), ("HDMI-A-1".into(), [two; 3])];
        assert_eq!(settings(&theme).pop(), Some((ACCENTS, "eDP-2@d8647e,d88664,d8647e;HDMI-A-1@d88664,d88664,d88664".into())));
        assert!(owns(ACCENTS));
    }

    #[test]
    fn a_shadow_is_dark_whatever_the_background() {
        for background in [[0xff, 0xff, 0xff, 0xff], [0x1c, 0x1c, 0x24, 0xff], [0, 0, 0, 0xff]] {
            let shadow = shadow(background);
            assert!(shadow[..3].iter().all(|&c| c <= 32), "{shadow:?}");
        }
    }
}
