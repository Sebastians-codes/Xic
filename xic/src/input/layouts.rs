//! The keyboard layouts the user chose and what their Caps Lock is, as the
//! settings say them, and what a keymap compiler is told of them. Pure: a
//! layout is only a name here, held to what is safe to hand to a program;
//! whether there is one of that name the compiler knows.

use std::fmt;

use super::bindings::key;

/// The most layouts xkb has in one keymap.
pub const MOST: usize = 4;
/// More than any name of a layout or variant.
const LONGEST: usize = 32;

/// A layout as xkeyboard-config names it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Layout {
    name: String,
    /// Empty for the layout itself.
    variant: String,
}

/// The layouts, the first the one a session starts with: `us,se(dvorak)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layouts(Vec<Layout>);

/// A name with nothing in it that means more than a letter to anything.
fn named(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let starts = name.bytes().next().is_some_and(|b| b != b'-');
    starts && name.len() <= LONGEST && name.bytes().all(plain)
}

impl Layout {
    fn parse(text: &str) -> Option<Self> {
        let (name, variant) = match text.strip_suffix(')') {
            Some(whole) => whole.split_once('(').filter(|(_, v)| named(v))?,
            None => (text, ""),
        };
        named(name).then(|| Layout {
            name: name.to_owned(),
            variant: variant.to_owned(),
        })
    }
}

impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.variant.as_str() {
            "" => f.write_str(&self.name),
            variant => write!(f, "{}({variant})", self.name),
        }
    }
}

impl Layouts {
    /// One to four, each once.
    pub fn parse(text: &str) -> Option<Self> {
        let each = text.split(',').map(|one| Layout::parse(one.trim()));
        let all: Vec<_> = each.collect::<Option<_>>()?;
        let once = |(at, layout)| !all[..at].contains(layout);
        let good = all.len() <= MOST && all.iter().enumerate().all(once);
        good.then_some(Layouts(all))
    }

    /// How many there are, never none.
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// Where the layout that is number `group` of `before` is among these;
    /// the first, if it is not.
    pub fn stays(&self, before: &Layouts, group: u32) -> u32 {
        let old = before.0.get(group as usize);
        let at = old.and_then(|old| self.0.iter().position(|l| l == old));
        at.and_then(|at| u32::try_from(at).ok()).unwrap_or(0)
    }

    fn joined(&self, part: fn(&Layout) -> &str) -> String {
        let each: Vec<_> = self.0.iter().map(part).collect();
        each.join(",")
    }
}

impl fmt::Display for Layouts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, layout) in self.0.iter().enumerate() {
            let comma = if at > 0 { "," } else { "" };
            write!(f, "{comma}{layout}")?;
        }
        Ok(())
    }
}

/// What Caps Lock is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Caps {
    #[default]
    Escape,
    /// What the layout makes of it: in nearly all of them Caps Lock.
    Layout,
    Control,
    Super,
    Backspace,
    Nothing,
}

/// Each with its name in the settings and xkeyboard-config's option for it.
const CAPS: [(Caps, &str, &str); 6] = [
    (Caps::Escape, "escape", "caps:escape"),
    (Caps::Layout, "caps", ""),
    (Caps::Control, "ctrl", "ctrl:nocaps"),
    (Caps::Super, "super", "caps:super"),
    (Caps::Backspace, "backspace", "caps:backspace"),
    (Caps::Nothing, "none", "caps:none"),
];

impl Caps {
    pub fn parse(text: &str) -> Option<Self> {
        CAPS.iter().find(|c| c.1 == text).map(|c| c.0)
    }

    pub fn name(self) -> &'static str {
        CAPS.iter().find(|c| c.0 == self).map_or("", |c| c.1)
    }

    fn option(self) -> &'static str {
        CAPS.iter().find(|c| c.0 == self).map_or("", |c| c.2)
    }

    /// Whether pressing it writes something, or takes it back.
    pub fn types(self) -> bool {
        matches!(self, Caps::Escape | Caps::Backspace)
    }

    /// The key that `code` stands for: Escape for a Caps Lock that is one.
    pub fn stands_for(self, code: u32) -> u32 {
        match code == key::CAPSLOCK && self == Caps::Escape {
            true => key::ESC,
            false => code,
        }
    }
}

/// All that a keymap is made of here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub layouts: Layouts,
    pub caps: Caps,
}

impl Default for Chosen {
    /// What `keymaps/us-se.xkb` is compiled from.
    fn default() -> Self {
        let layouts = ["us", "se"].map(|name| Layout {
            name: name.to_owned(),
            variant: String::new(),
        });
        Chosen {
            layouts: Layouts(layouts.to_vec()),
            caps: Caps::default(),
        }
    }
}

impl Chosen {
    /// What `xkbcli compile-keymap` is told, for this keymap.
    pub fn arguments(&self) -> [String; 10] {
        [
            "--rules",
            "evdev",
            "--model",
            "pc105",
            "--layout",
            &self.layouts.joined(|l| &l.name),
            "--variant",
            &self.layouts.joined(|l| &l.variant),
            "--options",
            self.caps.option(),
        ]
        .map(str::to_owned)
    }
}

#[cfg(test)]
mod tests;
