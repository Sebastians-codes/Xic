//! A key the user chose for something, as text: `F9`, `Alt+F10` or
//! `Mod+Shift+P`. Pure.

use std::fmt;

use super::bindings::{Held, key};

/// A physical key and exactly what is held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub code: u32,
    pub held: Held,
}

/// Keys by the names a settings page gives them. The letters and digits are
/// those of a US keyboard's places.
pub(super) const NAMES: [(&str, u32); 126] = [
    ("A", 30),
    ("B", 48),
    ("C", 46),
    ("D", 32),
    ("E", 18),
    ("F", 33),
    ("G", 34),
    ("H", 35),
    ("I", 23),
    ("J", 36),
    ("K", 37),
    ("L", 38),
    ("M", 50),
    ("N", 49),
    ("O", 24),
    ("P", 25),
    ("Q", 16),
    ("R", 19),
    ("S", 31),
    ("T", 20),
    ("U", 22),
    ("V", 47),
    ("W", 17),
    ("X", 45),
    ("Y", 21),
    ("Z", 44),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("4", 5),
    ("5", 6),
    ("6", 7),
    ("7", 8),
    ("8", 9),
    ("9", 10),
    ("0", 11),
    ("Minus", 12),
    ("Equal", 13),
    ("Comma", 51),
    ("Period", 52),
    ("Slash", 53),
    ("Semicolon", 39),
    ("Quote", 40),
    ("Grave", 41),
    ("LeftBracket", 26),
    ("RightBracket", 27),
    ("Backslash", 43),
    // Beside the left Shift, where a keyboard has one there.
    ("Less", 86),
    ("Space", 57),
    ("Enter", 28),
    ("Backspace", 14),
    ("Tab", 15),
    ("Esc", 1),
    ("Up", 103),
    ("Down", 108),
    ("Left", 105),
    ("Right", 106),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("F11", 87),
    ("F12", 88),
    ("F13", 183),
    ("F14", 184),
    ("F15", 185),
    ("F16", 186),
    ("F17", 187),
    ("F18", 188),
    ("F19", 189),
    ("F20", 190),
    ("F21", 191),
    ("F22", 192),
    ("F23", 193),
    ("F24", 194),
    ("Print", 99),
    ("Insert", 110),
    ("Delete", 111),
    ("Home", 102),
    ("End", 107),
    ("PageUp", 104),
    ("PageDown", 109),
    ("Pause", 119),
    ("ScrollLock", 70),
    ("Menu", 127),
    ("Num0", 82),
    ("Num1", 79),
    ("Num2", 80),
    ("Num3", 81),
    ("Num4", 75),
    ("Num5", 76),
    ("Num6", 77),
    ("Num7", 71),
    ("Num8", 72),
    ("Num9", 73),
    ("NumDot", 83),
    ("NumEnter", 96),
    ("NumPlus", 78),
    ("NumMinus", 74),
    ("NumTimes", 55),
    ("NumDivide", 98),
    ("Mute", 113),
    ("VolumeDown", 114),
    ("VolumeUp", 115),
    ("MicMute", 248),
    ("BrightnessDown", 224),
    ("BrightnessUp", 225),
    ("PlayPause", 164),
    ("NextSong", 163),
    ("PreviousSong", 165),
    ("StopSong", 166),
    ("Calculator", 140),
    ("Mail", 155),
    ("Browser", 150),
    ("Search", 217),
    ("Launch1", 148),
    ("Launch2", 149),
    ("Launch3", 202),
    ("Launch4", 203),
    ("Eject", 161),
];
/// The keys of the number pad: who gives one of them a meaning of its own has
/// the same on the rest of the keyboard.
const PAD: &str = "Num";

/// Those that write nothing and move no text cursor: a bind of one alone
/// takes nothing from a program that is typed in.
const ALONE: [&str; 48] = [
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "F13",
    "F14",
    "F15",
    "F16",
    "F17",
    "F18",
    "F19",
    "F20",
    "F21",
    "F22",
    "F23",
    "F24",
    "Print",
    "Insert",
    "Pause",
    "ScrollLock",
    "Menu",
    "Mute",
    "VolumeDown",
    "VolumeUp",
    "MicMute",
    "BrightnessDown",
    "BrightnessUp",
    "PlayPause",
    "NextSong",
    "PreviousSong",
    "StopSong",
    "Calculator",
    "Mail",
    "Browser",
    "Search",
    "Launch1",
    "Launch2",
    "Launch3",
    "Launch4",
    "Eject",
];

impl Shortcut {
    /// Mod+Shift+P.
    pub const fn save_clip() -> Self {
        Shortcut {
            code: key::P,
            held: Held {
                shift: true,
                ctrl: false,
                alt: false,
                logo: true,
            },
        }
    }

    /// Mod+Shift+R.
    pub const fn record() -> Self {
        Shortcut {
            code: key::R,
            ..Self::save_clip()
        }
    }

    /// Mod+Shift+A, for audio.
    pub const fn save_sound() -> Self {
        Shortcut {
            code: key::A,
            ..Self::save_clip()
        }
    }

    /// `None` for what names no key or would take a key from typing. Whether
    /// it does something already is whoever's to ask who knows what the user
    /// changed (`Desktop::read_setting`).
    pub fn parse(text: &str) -> Option<Self> {
        let mut held = Held::default();
        let mut words = text.split('+').map(str::trim);
        let last = words.next_back()?;
        for word in words {
            let which = match word.to_ascii_lowercase().as_str() {
                "mod" | "super" => &mut held.logo,
                "shift" => &mut held.shift,
                "ctrl" => &mut held.ctrl,
                "alt" => &mut held.alt,
                _ => return None,
            };
            if std::mem::replace(which, true) {
                return None;
            }
        }
        let named = NAMES.iter().find(|n| n.0.eq_ignore_ascii_case(last));
        let key = Shortcut {
            code: named?.1,
            held,
        };
        (!key.types()).then_some(key)
    }

    /// What a settings page calls the key alone.
    pub fn name(&self) -> Option<&'static str> {
        let named = NAMES.iter().find(|n| n.1 == self.code);
        named.map(|n| n.0)
    }

    /// Whether it writes something, or is needed for that.
    pub fn types(&self) -> bool {
        let modified = self.held.logo || self.held.ctrl || self.held.alt;
        let alone = |name: &str| ALONE.contains(&name) || name.starts_with(PAD);
        !modified && !self.name().is_some_and(alone)
    }

    pub fn is(&self, code: u32, held: Held) -> bool {
        (self.code, self.held) == (code, held)
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Held {
            shift,
            ctrl,
            alt,
            logo,
        } = self.held;
        let words = [
            (logo, "Mod"),
            (ctrl, "Ctrl"),
            (alt, "Alt"),
            (shift, "Shift"),
        ];
        for (_, word) in words.iter().filter(|w| w.0) {
            write!(f, "{word}+")?;
        }
        f.write_str(self.name().unwrap_or("?"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_keys_alone_that_type_nothing_and_any_with_a_modifier() {
        for text in [
            "F9",
            "Insert",
            "Alt+F10",
            "Ctrl+Shift+S",
            "Mod+Shift+P",
            "Mod+Shift+R",
            "Mod+Shift+A",
            "Mod+G",
            "Num5",
            "Ctrl+NumPlus",
            "Mod+Esc",
            "Print",
            "Shift+VolumeUp",
        ] {
            let read = Shortcut::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(read.to_string(), text);
        }
        assert_eq!(
            Shortcut::parse("super + shift + p"),
            Some(Shortcut::save_clip())
        );
    }

    #[test]
    fn rejects_what_types_and_what_is_no_key() {
        let types = ["P", "Shift+P", "Esc", "Shift+Tab", "Less"];
        let none = ["", "Mod+", "Mod", "Mod+Mod+G", "Hyper+G", "F99"];
        for text in types.into_iter().chain(none) {
            assert_eq!(Shortcut::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn every_name_is_one_key_s() {
        for (at, one) in NAMES.iter().enumerate() {
            let more = &NAMES[at + 1..];
            assert!(more.iter().all(|n| n.0 != one.0 && n.1 != one.1), "{one:?}");
        }
        assert!(ALONE.iter().all(|a| NAMES.iter().any(|n| n.0 == *a)));
    }
}
