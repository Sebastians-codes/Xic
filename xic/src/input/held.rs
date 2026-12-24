//! What a device holds down and what touches it at one moment, as the kernel
//! keeps it: asked for once events were lost. Pure; `evdev.rs` asks.

/// The touches followed at once.
pub const SLOTS: usize = 5;
/// One bit for every key code there is (`KEY_CNT`).
pub const KEY_BYTES: usize = 0x300 / 8;

/// A finger, or a palm, on a touchpad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    /// Its tracking id.
    pub id: i32,
    pub at: [i32; 2],
    pub palm: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// A bit for each key and button that is down, by its code.
    pub keys: [u8; KEY_BYTES],
    pub touches: [Option<Touch>; SLOTS],
    /// The slot its next events are about.
    pub slot: usize,
}

impl Default for Held {
    fn default() -> Self {
        Held {
            keys: [0; KEY_BYTES],
            touches: [None; SLOTS],
            slot: 0,
        }
    }
}

impl Held {
    pub fn has(&self, code: u16) -> bool {
        let byte = self.keys.get(usize::from(code / 8));
        byte.is_some_and(|b| b & (1 << (code % 8)) != 0)
    }

    /// The codes of what is down.
    pub fn codes(&self) -> impl Iterator<Item = u16> + '_ {
        (0..(KEY_BYTES * 8) as u16).filter(|&code| self.has(code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_codes_whose_bits_are_set() {
        let mut held = Held::default();
        // KEY_A, BTN_LEFT and the last code there is.
        for code in [30, 0x110, 0x2ff] {
            held.keys[code / 8] |= 1 << (code % 8);
        }
        assert_eq!(held.codes().collect::<Vec<_>>(), [30, 0x110, 0x2ff]);
    }

    #[test]
    fn rejects_codes_past_the_last() {
        let mut held = Held::default();
        held.keys.fill(0xff);
        assert!(held.has(0x2ff) && !held.has(0x300) && !held.has(u16::MAX));
    }
}
