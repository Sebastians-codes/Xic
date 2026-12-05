//! The keyboard's modifiers and layout group, worked out as the precompiled
//! keymap (`keymap.rs`) has them: no xkb compiler. Pure: keys in, the masks
//! clients are sent out.

/// Real modifier bits, as xkb serializes them.
pub const SHIFT: u32 = 0x01;
pub const CONTROL: u32 = 0x04;
/// Alt.
pub const MOD1: u32 = 0x08;
/// Num Lock.
pub const MOD2: u32 = 0x10;
/// Super.
pub const MOD4: u32 = 0x40;
/// Level three (AltGr).
pub const MOD5: u32 = 0x80;

/// The keymap's layouts: us, se.
pub const GROUPS: u32 = 2;

/// What a modifier key does, as the keymap's actions say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Sets these while held, by group.
    Set([u32; GROUPS as usize]),
    /// Sets this while held and locks it, until pressed again.
    Lock(u32),
}

/// The modifier keys of the keymap, by evdev code.
pub(crate) const MODIFIERS: [(u32, Action); 11] = [
    (42, Action::Set([SHIFT, SHIFT])),
    (54, Action::Set([SHIFT, SHIFT])),
    (29, Action::Set([CONTROL, CONTROL])),
    (97, Action::Set([CONTROL, CONTROL])),
    (56, Action::Set([MOD1, MOD1])),
    // Alt_R in us, ISO_Level3_Shift in se.
    (100, Action::Set([MOD1, MOD5])),
    (125, Action::Set([MOD4, MOD4])),
    (126, Action::Set([MOD4, MOD4])),
    // <LVL3>, the key some keyboards have for level three.
    (84, Action::Set([MOD5, MOD5])),
    (69, Action::Lock(MOD2)),
    // Caps Lock is Escape (caps:escape): no modifier at all.
    (58, Action::Set([0, 0])),
];

/// Whether the key is a modifier key, which typing does not include.
pub fn is_modifier(code: u32) -> bool {
    action(code).is_some()
}

fn action(code: u32) -> Option<Action> {
    MODIFIERS.iter().find(|m| m.0 == code).map(|m| m.1)
}

/// The modifier state as `wl_keyboard.modifiers` gives it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub depressed: u32,
    pub latched: u32,
    pub locked: u32,
    pub group: u32,
}

impl Mods {
    /// What binds see as held: depressed or latched, not locked.
    pub fn effective(&self) -> u32 {
        self.depressed | self.latched
    }
}

/// The most modifier keys held at once that are followed.
const MOST_HELD: usize = 16;

#[derive(Debug, Default)]
pub struct Keyboard {
    /// Modifier keys down, and what each set when pressed.
    held: [(u32, u32); MOST_HELD],
    count: usize,
    locked: u32,
    /// A lock key pressed while its lock was on: it lets go on release.
    unlocking: u32,
    group: u32,
}

impl Keyboard {
    pub fn mods(&self) -> Mods {
        let depressed = self.held[..self.count].iter().fold(0, |m, h| m | h.1);
        Mods {
            depressed,
            latched: 0,
            locked: self.locked,
            group: self.group,
        }
    }

    /// A key went down or up; the new state if the modifiers changed.
    pub fn key(&mut self, code: u32, pressed: bool) -> Option<Mods> {
        let action = action(code)?;
        let before = self.mods();
        match pressed {
            true => self.press(code, action),
            false => self.release(code, action),
        }
        let after = self.mods();
        (after != before).then_some(after)
    }

    fn press(&mut self, code: u32, action: Action) {
        let held = &self.held[..self.count];
        if held.iter().any(|h| h.0 == code) || self.count == MOST_HELD {
            return;
        }
        let sets = match action {
            Action::Set(by_group) => by_group[self.group as usize % by_group.len()],
            Action::Lock(mask) => {
                match self.locked & mask != 0 {
                    true => self.unlocking |= mask,
                    false => self.locked |= mask,
                }
                mask
            }
        };
        self.held[self.count] = (code, sets);
        self.count += 1;
    }

    fn release(&mut self, code: u32, action: Action) {
        let Some(at) = self.held[..self.count].iter().position(|h| h.0 == code) else {
            return;
        };
        self.held.copy_within(at + 1..self.count, at);
        self.count -= 1;
        if let Action::Lock(mask) = action
            && self.unlocking & mask != 0
        {
            self.unlocking &= !mask;
            self.locked &= !mask;
        }
    }

    /// The next layout, round the keymap's groups.
    pub fn next_group(&mut self) -> Mods {
        self.group = (self.group + 1) % GROUPS;
        self.mods()
    }

    /// Every key is up, as when the keyboard is taken away; locks and the
    /// layout stay.
    pub fn release_all(&mut self) -> Mods {
        (self.count, self.unlocking) = (0, 0);
        self.mods()
    }
}

#[cfg(test)]
mod tests;
