//! What an input device is, from the capability bits sysfs lists.

use crate::session::Device;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// `event3`.
    pub node: String,
    pub device: Device,
    pub name: String,
    pub what: What,
}

/// What it can serve as; several at once for some.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct What {
    pub keyboard: bool,
    pub pointer: bool,
    pub touchpad: bool,
    pub touchscreen: bool,
    /// A lid or the like.
    pub switch: bool,
    /// Some keys, but no keyboard: power buttons, media keys.
    pub keys: bool,
}

impl What {
    pub fn is_nothing(&self) -> bool {
        *self == What::default()
    }
}

impl std::fmt::Display for What {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let found = [
            (self.keyboard, "keyboard"),
            (self.pointer, "pointer"),
            (self.touchpad, "touchpad"),
            (self.touchscreen, "touchscreen"),
            (self.switch, "switch"),
            (self.keys, "keys"),
        ];
        let mut names = found.iter().filter(|f| f.0).map(|f| f.1).peekable();
        if names.peek().is_none() {
            return f.write_str("other");
        }
        while let Some(name) = names.next() {
            f.write_str(name)?;
            if names.peek().is_some() {
                f.write_str(", ")?;
            }
        }
        Ok(())
    }
}

/// A capability bitmap as sysfs writes it: words of the machine's size in
/// hex, the highest first.
pub struct Bits(Vec<u64>);

impl Bits {
    /// `None` if a word is no hex number.
    pub fn parse(text: &str) -> Option<Bits> {
        let words = text.split_whitespace().rev();
        let words = words.map(|w| u64::from_str_radix(w, 16).ok());
        Some(Bits(words.collect::<Option<_>>()?))
    }

    pub fn has(&self, bit: usize) -> bool {
        let word = self.0.get(bit / 64).copied().unwrap_or(0);
        word & (1 << (bit % 64)) != 0
    }

    fn any(&self) -> bool {
        self.0.iter().any(|&w| w != 0)
    }
}

/// `linux/input-event-codes.h`.
mod code {
    pub const EV_SW: usize = 5;
    pub const KEY_A: usize = 30;
    pub const KEY_Z: usize = 44;
    pub const BTN_LEFT: usize = 0x110;
    pub const BTN_TOOL_FINGER: usize = 0x145;
    pub const BTN_TOUCH: usize = 0x14a;
    pub const X: usize = 0;
    pub const Y: usize = 1;
    pub const PROP_POINTER: usize = 0;
    pub const PROP_DIRECT: usize = 1;
}

/// The capability files of one device: `ev`, `key`, `rel`, `abs` and its
/// `properties`.
pub struct Capabilities {
    pub events: Bits,
    pub keys: Bits,
    pub relative: Bits,
    pub absolute: Bits,
    pub properties: Bits,
}

pub fn classify(c: &Capabilities) -> What {
    let moves = |axes: &Bits| axes.has(code::X) && axes.has(code::Y);
    let placed = moves(&c.absolute);
    let touchpad =
        placed && c.keys.has(code::BTN_TOOL_FINGER) && c.properties.has(code::PROP_POINTER);
    let touchscreen = placed && c.keys.has(code::BTN_TOUCH) && c.properties.has(code::PROP_DIRECT);
    let keyboard = c.keys.has(code::KEY_A) && c.keys.has(code::KEY_Z);
    let pointer = moves(&c.relative) && c.keys.has(code::BTN_LEFT);
    let used = keyboard || pointer || touchpad || touchscreen;
    What {
        keyboard,
        pointer,
        touchpad,
        touchscreen,
        switch: c.events.has(code::EV_SW),
        keys: !used && c.keys.any(),
    }
}

#[cfg(test)]
mod tests;
