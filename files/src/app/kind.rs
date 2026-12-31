//! What a file is, as far as its name tells: the word, the sign and the colour it is shown with.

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

    pub fn colour(self, theme: &Theme) -> Color {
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
