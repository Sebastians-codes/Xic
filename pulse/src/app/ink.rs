//! Colours as the whole app shows them. There is one scale, how hard something works, and it
//! begins at the accent. The desktop's two others are for what is no work: memory has the second,
//! and what goes in and out the third. Everything else is a shade of the theme's own grey.

use desk::shade;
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

/// How much of the text's colour there is in the greys that stand for the two.
const GREYS: [f32; 2] = [0.9, 0.35];

/// The desktop's two others, or these greys. One that looks like fire is none, as that is how hard
/// something works, and neither is the accent itself, which a desktop says again where fewer are in
/// use. None of them marks what is chosen or says how much there is.
fn others(theme: &Theme, greys: [f32; 2]) -> [Color; 2] {
    let greys = greys.map(|part| theme.dim.mix(theme.text, part));
    let others = shade::of(theme).1.unwrap_or(greys);
    std::array::from_fn(|nth| {
        let [grey, color] = [greys[nth], others[nth]];
        // little by little, so that it does not jump as the one turns into the other
        let differs = ((apart(color, theme.accent) - 4.0) / 24.0).clamp(0.0, 1.0);
        if burns(color) { grey } else { grey.mix(color, differs) }
    })
}

/// What tells one game from another, the first the lighter one where both are greys.
pub fn pair(theme: &Theme) -> [Color; 2] {
    others(theme, GREYS)
}

/// All that is said of memory.
pub fn memory(theme: &Theme) -> Color {
    others(theme, [1.0; 2])[0]
}

/// What comes in and what goes out, of the network and the disk: one colour, and a paler one of it.
pub fn flows(theme: &Theme) -> [Color; 2] {
    let [_, into] = others(theme, [GREYS[0]; 2]);
    let out = match into == theme.dim.mix(theme.text, GREYS[0]) {
        true => theme.dim.mix(theme.text, GREYS[1]),
        false => into.mix(theme.text, 0.55),
    };
    [into, out]
}

/// How far apart two colours are, in what they differ in most.
fn apart(one: Color, two: Color) -> f32 {
    let channels = |color: Color| [color.r(), color.g(), color.b()];
    let differ = channels(one).into_iter().zip(channels(two)).map(|(a, b)| a.abs_diff(b));
    f32::from(differ.max().unwrap_or(0))
}

/// Whether a colour could be one of the scale: from pink over red and orange to yellow.
fn burns(color: Color) -> bool {
    let [r, g, b] = [color.r(), color.g(), color.b()].map(f32::from);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    // red leads, and what is left has little blue: else it is a violet
    r >= most && most - least > most * 0.15 && b - g < (most - least) * 0.45
}

/// How much more red there is in a colour than anything else.
fn redness(color: Color) -> f32 {
    f32::from(color.r()) - (f32::from(color.g()) + f32::from(color.b())) / 2.0
}

#[cfg(test)]
mod tests {
    use desk::shade::worn;

    use super::*;

    fn color(of: u32) -> Color {
        let [_, r, g, b] = of.to_be_bytes();
        Color::rgb(r, g, b)
    }

    #[test]
    fn two_things_are_told_apart_by_what_does_not_look_like_fire() {
        let plain = Theme::very_vague();
        let with = |others: [u32; 2]| pair(&worn(&plain, (plain.accent, Some(others.map(color)))));
        let greys = pair(&plain);
        assert!(redness(greys[0]).abs() < 12.0 && greys[0].g() > greys[1].g() + 20, "{greys:?}");
        for calm in [0x8fb0e8, 0x7fc06a, 0x5cc0b0, 0xb08fe0, 0xd080d8, 0xa0a8b0] {
            assert_eq!(with([calm, calm]), [color(calm); 2], "{calm:x}");
        }
        for fire in [0xd8647e, 0xff4848, 0xfa845c, 0xf6be92, 0xd8a850, 0xe0c040] {
            assert_eq!(with([0x8fb0e8, fire]), [color(0x8fb0e8), greys[1]], "{fire:x}");
            assert_eq!(with([fire, fire]), greys, "{fire:x}");
        }
        // fewer are in use, and the accent is said in place of the others
        let blue = color(0x8fb0e8);
        let few = |others: [u32; 2]| pair(&worn(&plain, (blue, Some(others.map(color)))));
        assert_eq!(few([0x8fb0e8, 0x8fb0e8]), greys);
        assert_eq!(few([0x7fc06a, 0x8fb0e8]), [color(0x7fc06a), greys[1]]);
        // whatever the scale has beyond calm is never one of the two
        for rate in (110..=180).map(|rate| heat(&plain, rate as f32)) {
            assert!(burns(rate), "{rate:?}");
        }
        let told = worn(&plain, (plain.accent, Some([color(0x8fb0e8); 2])));
        assert_eq!(pair(&worn(&told, (plain.accent, None))), greys, "they are forgotten again");
    }

    #[test]
    fn memory_and_traffic_have_a_colour_each_and_greys_where_there_is_none() {
        let plain = Theme::very_vague();
        let blue = color(0x8fb0e8);
        let with = |others: [u32; 2]| worn(&plain, (blue, Some(others.map(color))));
        let wide = with([0x7fc06a, 0xb08fe0]);
        assert_eq!((memory(&wide), flows(&wide)[0]), (color(0x7fc06a), color(0xb08fe0)));
        let [into, out] = flows(&wide);
        assert!(into != out && apart(out, wide.text) < apart(into, wide.text), "{out:?}");

        let greys = (plain.text, pair(&plain));
        // none told of, the accent said again, and what could be taken for fire
        for theme in [plain.clone(), with([0x8fb0e8; 2]), with([0xd8a850, 0xff4848])] {
            assert_eq!((memory(&theme), flows(&theme)), greys);
        }
    }

    #[test]
    fn heat_gets_redder_all_the_way_whatever_the_accent() {
        let accents = [0xa9b6de, 0xdfab83, 0xff0000, 0x00ff00, 0x0000ff, 0x000000, 0xffffff];
        for accent in accents {
            let accent = color(accent);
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
