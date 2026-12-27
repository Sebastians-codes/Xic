//! The keymaps xic gives clients on hardware: the one most sessions have,
//! `keymaps/us-se.xkb`, compiled ahead by `scripts/keymap.sh` and embedded as
//! it is, or one the system's `xkbcli` compiled for the layouts chosen
//! (`event_loop/keymap.rs`). Of either xic reads only its modifier keys
//! ([`read`]), which it acts on itself.

use super::keyboard::Modifiers;

mod read;

pub use read::modifiers;

/// The text of the embedded one, as `wl_keyboard.keymap` sends it (with a
/// NUL after). `layouts::Chosen::default` is what it is made of.
pub const KEYMAP: &str = include_str!("../../keymaps/us-se.xkb");
/// Its layouts: us, se.
const LAYOUTS: usize = 2;

/// The longest text that is taken for a keymap; four layouts take 85 KB.
pub const LONGEST: usize = 1 << 20;

/// The embedded keymap's modifier keys.
pub fn embedded() -> Modifiers {
    // The tests hold it to have them.
    modifiers(KEYMAP, LAYOUTS).unwrap_or_default()
}

/// The bytes a keymap file for clients holds: the text and its NUL.
pub fn file(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 1);
    bytes.extend_from_slice(text.as_bytes());
    bytes.push(0);
    bytes
}

#[cfg(test)]
mod tests;
