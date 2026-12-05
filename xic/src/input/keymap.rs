//! The keymap xic gives clients on hardware: `keymaps/us-se.xkb`, compiled
//! ahead by `scripts/keymap.sh`, embedded as it is. xic reads nothing of it:
//! the modifier keys it acts on are `keyboard::MODIFIERS`, which the tests
//! check against it.

/// The keymap's text, as `wl_keyboard.keymap` sends it (with a NUL after).
pub const KEYMAP: &str = include_str!("../../keymaps/us-se.xkb");

/// The bytes a keymap file for clients holds: the text and its NUL.
pub fn file_bytes() -> impl Iterator<Item = u8> {
    KEYMAP.bytes().chain(std::iter::once(0))
}

/// The size `wl_keyboard.keymap` gives, the NUL included.
pub fn file_size() -> u32 {
    u32::try_from(KEYMAP.len() + 1).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
