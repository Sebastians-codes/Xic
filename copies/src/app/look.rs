//! How each kind of thing looks: its sign and its colour, as in files.

use desk::shade;
use qxtui::Color;
use qxtui::core::canvas::Sign;
use qxtui::core::theme::Theme;
use qxtui::text::syntax::TokenKind;

use crate::file::File;
use crate::item::Family;
use crate::page::Tone;

/// A sign, and the letter that stands for it where a terminal can't draw it or there is none.
pub type Mark = (Option<Sign>, &'static str);

pub fn mark(family: Family) -> Mark {
    match family {
        Family::Text => (Some(Sign::Text), "≡"),
        Family::Code => (Some(Sign::Code), "λ"),
        Family::Link => (Some(Sign::ArrowUpRight), "↗"),
        Family::Color => (None, "●"),
        Family::Files => (Some(Sign::File), "▯"),
        Family::Picture => (Some(Sign::Picture), "▨"),
    }
}

/// What one looks at has the second accent, what one reads the third, and files the first. Where only
/// one is in use they are told apart by the theme's own colours.
pub fn colour(family: Family, theme: &Theme) -> Color {
    let several = shade::several(theme);
    match family {
        Family::Text => theme.dim.mix(theme.text, 0.35),
        Family::Files => theme.accent,
        Family::Picture | Family::Color if several => shade::level(theme),
        Family::Code | Family::Link if several => shade::mark(theme),
        Family::Picture => theme.success,
        Family::Color => theme.warning,
        Family::Code => theme.syntax_color(TokenKind::Type),
        Family::Link => theme.syntax_color(TokenKind::Link),
    }
}

pub fn file(file: File, theme: &Theme) -> (Mark, Color) {
    let several = shade::several(theme);
    let [first, seen, read] = shade::all(theme);
    let one_of = |accent, own| if several { accent } else { own };
    match file {
        File::Folder => ((Some(Sign::Folder), "■"), first),
        File::Picture => ((Some(Sign::Picture), "▨"), one_of(seen, theme.success)),
        File::Film => {
            ((Some(Sign::Film), "▶"), one_of(seen, theme.syntax_color(TokenKind::Function)))
        }
        File::Sound => ((Some(Sign::Music), "♪"), one_of(seen, theme.warning)),
        File::Archive => {
            ((Some(Sign::Archive), "▣"), one_of(first, theme.syntax_color(TokenKind::Keyword)))
        }
        File::Code => ((Some(Sign::Code), "λ"), one_of(read, theme.syntax_color(TokenKind::Type))),
        File::Paper => ((Some(Sign::Text), "≡"), one_of(read, theme.text)),
        File::Other => ((Some(Sign::File), "▯"), theme.dim),
    }
}

/// The colour of a tone, and whether it is bold.
pub fn tone(tone: Tone, theme: &Theme) -> (Color, bool) {
    match tone {
        Tone::Plain => (theme.text, false),
        Tone::Strong => (theme.text, true),
        Tone::Dim => (theme.dim, false),
        Tone::Code(kind) => (theme.syntax_color(kind), false),
    }
}
