//! Colours as the whole app shows them. There is one scale, how hard something works; everything
//! else is a shade of the theme's own grey.

use qxtui::Color;
use qxtui::core::theme::Theme;

use crate::body::{self, MOST, REST, rate};

/// The colour of a rate: near the accent while it is calm, then as metal in a fire. The more an
/// accent looks like fire itself, the less there is of it: a red one is no alarm.
pub fn heat(theme: &Theme, rate: f32) -> Color {
    let part = 0.60 * (1.0 - ((redness(theme.accent) - 40.0) / 140.0).clamp(0.0, 0.9));
    let stops = [
        (REST, Color::rgb(206, 211, 224).mix(theme.accent, part)),
        (body::Zone::Easy.from(), Color::rgb(232, 222, 214).mix(theme.accent, part / 2.0)),
        (body::Zone::Working.from(), Color::rgb(246, 190, 146)),
        (body::Zone::Hard.from(), Color::rgb(250, 132, 92)),
        (MOST, Color::rgb(255, 72, 72)),
    ];
    let above = stops.iter().position(|stop| rate < stop.0).unwrap_or(stops.len() - 1).max(1);
    let ((low, from), (high, to)) = (stops[above - 1], stops[above]);
    from.mix(to, (rate - low) / (high - low))
}

/// The colour of a share of all it could do, 0 to 1.
pub fn warmth(theme: &Theme, share: f32) -> Color {
    heat(theme, rate(share))
}

/// How much more red there is in a colour than anything else.
fn redness(color: Color) -> f32 {
    f32::from(color.r()) - (f32::from(color.g()) + f32::from(color.b())) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_gets_redder_all_the_way_whatever_the_accent() {
        let accents = [0xa9b6de, 0xdfab83, 0xff0000, 0x00ff00, 0x0000ff, 0x000000, 0xffffff];
        for accent in accents {
            let [_, r, g, b] = u32::to_be_bytes(accent);
            let accent = Color::rgb(r, g, b);
            let theme = Theme { accent, ..Theme::very_vague() };
            let red = |rate: f32| redness(heat(&theme, rate));
            let rates: Vec<f32> = (0..=26).map(|step| REST + step as f32 * 5.0).collect();
            assert!(rates.windows(2).all(|pair| red(pair[1]) > red(pair[0]) - 1.0), "{accent:?}");
            assert!(
                red(REST) + 60.0 < red(body::Zone::Hard.from()),
                "calm is no alarm: {accent:?}"
            );
            assert_eq!(heat(&theme, 0.0), heat(&theme, REST));
            assert_eq!(heat(&theme, 500.0), heat(&theme, MOST));
        }
    }
}
