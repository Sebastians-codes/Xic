//! What a file is, as far as its name tells: the word, the sign and the colour it is shown with.

use desk::shade;
use qxtui::Color;
use qxtui::core::canvas::Sign;
use qxtui::core::theme::Theme;
use qxtui::text::syntax::TokenKind;

pub use crate::read::Category as Kind;

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Folder => "Folder",
            Kind::Picture => "Picture",
            Kind::Video => "Video",
            Kind::Sound => "Audio",
            Kind::Archive => "Archive",
            Kind::Code => "Code",
            Kind::Pdf => "PDF",
            Kind::Text => "Text",
            Kind::Settings => "Settings",
            Kind::File => "File",
            Kind::Broken => "Broken link",
            Kind::Special => "Special",
        }
    }

    pub fn sign(self) -> Sign {
        match self {
            Kind::Folder => Sign::Folder,
            Kind::Picture => Sign::Picture,
            Kind::Video => Sign::Film,
            Kind::Sound => Sign::Music,
            Kind::Archive => Sign::Archive,
            Kind::Code => Sign::Code,
            Kind::Pdf => Sign::Pdf,
            Kind::Text => Sign::Text,
            Kind::Settings => Sign::Settings,
            Kind::Broken => Sign::Warning,
            Kind::File | Kind::Special => Sign::File,
        }
    }

    /// Where the cell is too small for the sign: a character of its own for each.
    pub fn letter(self) -> &'static str {
        match self {
            Kind::Folder => "■",
            Kind::Picture => "▨",
            Kind::Video => "▶",
            Kind::Sound => "♪",
            Kind::Archive => "▣",
            Kind::Code => "λ",
            Kind::Pdf => "¶",
            Kind::Text => "≡",
            Kind::Settings => "*",
            Kind::File => "·",
            Kind::Broken => "!",
            Kind::Special => "◇",
        }
    }

    /// Which of the desktop's accents it has: a folder the first, what one looks at or listens to
    /// the second, and what one reads and writes the third. `None` for what is neither.
    fn accent(self) -> Option<usize> {
        match self {
            Kind::Folder | Kind::Archive => Some(0),
            Kind::Picture | Kind::Video | Kind::Sound => Some(1),
            Kind::Code | Kind::Text | Kind::Pdf => Some(2),
            Kind::Settings | Kind::File | Kind::Special | Kind::Broken => None,
        }
    }

    /// Its own of the three; what has none is as a folder.
    pub fn accent_of<C: Copy>(self, accents: [C; 3]) -> C {
        accents[self.accent().unwrap_or(0)]
    }

    /// One of the desktop's accents where there are several to tell kinds apart by, else one of the
    /// theme's.
    pub fn colour(self, theme: &Theme) -> Color {
        if let Some(nth) = self.accent().filter(|_| shade::several(theme)) {
            return shade::all(theme)[nth];
        }
        match self {
            Kind::Folder => theme.accent,
            Kind::Picture => theme.success,
            Kind::Video => theme.syntax_color(TokenKind::Function),
            Kind::Sound => theme.warning,
            Kind::Archive => theme.syntax_color(TokenKind::Keyword),
            Kind::Code => theme.syntax_color(TokenKind::Type),
            Kind::Pdf | Kind::Broken => theme.danger,
            Kind::Text => theme.text,
            Kind::Settings | Kind::File | Kind::Special => theme.dim,
        }
    }
}

#[cfg(test)]
mod tests {
    use desk::shade::worn;

    use super::*;

    const ALL: [Kind; 12] = [
        Kind::Folder,
        Kind::Picture,
        Kind::Video,
        Kind::Sound,
        Kind::Archive,
        Kind::Code,
        Kind::Pdf,
        Kind::Text,
        Kind::Settings,
        Kind::File,
        Kind::Broken,
        Kind::Special,
    ];

    #[test]
    fn kinds_share_the_desktop_s_accents_and_one_accent_changes_nothing() {
        let plain = Theme::very_vague();
        let [folders, seen, read] = [(140, 170, 230), (120, 200, 190), (170, 150, 230)]
            .map(|(r, g, b)| Color::rgb(r, g, b));
        let theme = worn(&plain, (folders, Some([seen, read])));
        for (kinds, color) in [
            (&[Kind::Folder, Kind::Archive][..], folders),
            (&[Kind::Picture, Kind::Video, Kind::Sound], seen),
            (&[Kind::Code, Kind::Text, Kind::Pdf], read),
            (&[Kind::Settings, Kind::File, Kind::Special], theme.dim),
            // trouble is not a matter of accents
            (&[Kind::Broken], theme.danger),
        ] {
            assert!(kinds.iter().all(|kind| kind.colour(&theme) == color), "{kinds:?}");
        }

        // the first said again is what the desktop tells where only one is in use
        let bare = worn(&plain, (folders, None));
        let one = worn(&plain, (folders, Some([folders; 2])));
        assert!(ALL.iter().all(|kind| kind.colour(&one) == kind.colour(&bare)));
        assert_ne!(Kind::Sound.colour(&one), Kind::Picture.colour(&one));
    }
}
