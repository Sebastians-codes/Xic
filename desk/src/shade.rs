//! The desktop's accents in a theme: where its own accent is, and the two others beside it.

use qxtui::Color;
use qxtui::core::theme::Theme;

use crate::accent::Colors;

/// What the two are called in the theme, so that they are where every other colour is.
const OTHERS: [&str; 2] = ["desk-second", "desk-third"];

/// The theme with these accents.
pub fn worn(theme: &Theme, (accent, others): Colors) -> Theme {
    let mut theme = Theme { accent, ..theme.clone() };
    for (nth, name) in OTHERS.into_iter().enumerate() {
        match others {
            Some(others) => theme.custom.set(name, others[nth]),
            None => theme.custom.remove(name),
        }
    }
    theme
}

/// The accents it has now.
pub fn of(theme: &Theme) -> Colors {
    let [second, third] = OTHERS.map(|name| theme.custom.get(name));
    (theme.accent, second.zip(third).map(|(second, third)| [second, third]))
}

/// How much there is of something, as xiq shows it. Where no desktop tells of more than one accent
/// that is the one.
pub fn level(theme: &Theme) -> Color {
    let (accent, others) = of(theme);
    others.map_or(accent, |[second, _]| second)
}

/// What stands out from what is around it, as xiq shows it.
pub fn mark(theme: &Theme) -> Color {
    let (accent, others) = of(theme);
    others.map_or(accent, |[_, third]| third)
}

/// All three, the one for what is chosen first: for kinds of things that are told apart by them.
/// The first again where no more are told of.
pub fn all(theme: &Theme) -> [Color; 3] {
    [theme.accent, level(theme), mark(theme)]
}

/// Whether there is more than one to tell things apart by.
pub fn several(theme: &Theme) -> bool {
    all(theme).iter().any(|color| *color != theme.accent)
}

/// What is seen on the way from some accents to others, from 0 to 1. Two that were not there yet
/// are there at once.
pub fn way((accent, others): Colors, to: Colors) -> impl Fn(f32) -> Colors {
    move |part| {
        let both = to.1.map(|to| {
            let from = others.unwrap_or(to);
            [from[0].mix(to[0], part), from[1].mix(to[1], part)]
        });
        (accent.mix(to.0, part), both)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn grey(of: u8) -> Color {
        Color::rgb(of, of, of)
    }

    #[test]
    fn a_theme_has_them_until_it_gets_others() {
        let plain = Theme::very_vague();
        assert_eq!(of(&plain), (plain.accent, None));
        assert_eq!((all(&plain), several(&plain)), ([plain.accent; 3], false));
        let three = (grey(1), Some([grey(2), grey(3)]));
        let theme = worn(&plain, three);
        assert_eq!((of(&theme), level(&theme), mark(&theme)), (three, grey(2), grey(3)));
        assert_eq!((all(&theme), several(&theme)), ([grey(1), grey(2), grey(3)], true));
        assert!(!several(&worn(&plain, (grey(1), Some([grey(1); 2])))), "said again is no other");
        assert_eq!(of(&worn(&theme, (grey(4), None))), (grey(4), None));
    }

    #[test]
    fn all_go_the_same_part_of_their_way() {
        let from = (grey(0), Some([grey(100), grey(200)]));
        let to = (grey(100), Some([grey(200), grey(0)]));
        let half = (grey(50), Some([grey(150), grey(100)]));
        assert_eq!([0.0, 0.5, 1.0].map(way(from, to)), [from, half, to]);
        // two are there at once, and are gone at once
        assert_eq!(way((grey(0), None), to)(0.5), (grey(50), to.1));
        assert_eq!(way(from, (grey(100), None))(0.5), (grey(50), None));
    }
}
