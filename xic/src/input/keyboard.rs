//! The keyboard's modifiers and layout group, worked out as the keymap in use
//! (`keymap.rs`) has them: no xkb compiler. Pure: keys in, the masks clients
//! are sent out.

/// Real modifier bits, as xkb serializes them.
pub const SHIFT: u32 = 0x01;
/// Caps Lock.
pub const LOCK: u32 = 0x02;
pub const CONTROL: u32 = 0x04;
/// Alt.
pub const MOD1: u32 = 0x08;
/// Num Lock.
pub const MOD2: u32 = 0x10;
/// Level five.
pub const MOD3: u32 = 0x20;
/// Super.
pub const MOD4: u32 = 0x40;
/// Level three (AltGr).
pub const MOD5: u32 = 0x80;

/// The most layouts of one keymap.
pub const MOST_GROUPS: usize = super::layouts::MOST;

/// What a key does to the modifiers, as the keymap's actions say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    None,
    /// Sets this while held.
    Set(u32),
    /// Sets this while held and locks it, until pressed again.
    Lock(u32),
    /// Sets this while held, or if let go with nothing pressed meanwhile for
    /// the next key; twice in a row it locks it, until pressed again.
    Latch(u32),
}

/// What a key does in one layout on each of its levels: on the second with
/// Shift held, say.
pub type Levels = Vec<Action>;

/// The keys of a keymap that are modifiers, by evdev code, with what each
/// does by group; if it has fewer than the keymap, they go round to these.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    groups: u32,
    keys: Vec<(u32, Vec<Levels>)>,
}

/// The level of a key with this many that `mods` make it have, in the types
/// xkeyboard-config gives nearly all keys.
fn level(levels: usize, mods: u32) -> usize {
    let held = |mask| usize::from(mods & mask != 0);
    match levels {
        0 | 1 => 0,
        2 => held(SHIFT),
        3 if mods & MOD5 != 0 => 2,
        3 => held(SHIFT),
        4..8 => held(SHIFT) + 2 * held(MOD5),
        _ => held(SHIFT) + 2 * held(MOD5) + 4 * held(MOD3),
    }
}

impl Modifiers {
    /// None yet, in a keymap of so many groups.
    pub fn new(groups: u32) -> Self {
        Modifiers {
            groups,
            keys: Vec::new(),
        }
    }

    pub fn add(&mut self, code: u32, does: Vec<Levels>) {
        self.keys.push((code, does));
    }

    pub fn groups(&self) -> u32 {
        self.groups
    }

    /// Whether a key sets this while held, in this group.
    pub fn sets(&self, mask: u32, group: u32) -> bool {
        let mut keys = self.keys.iter();
        keys.any(|k| self.does(k.0, group, 0) == Action::Set(mask))
    }

    /// What a key does in this group, with these modifiers on.
    pub fn does(&self, code: u32, group: u32, mods: u32) -> Action {
        let key = self.keys.iter().find(|k| k.0 == code);
        let groups = key.map_or(&[][..], |k| &k.1);
        let at = (group as usize).checked_rem(groups.len()).unwrap_or(0);
        let levels = groups.get(at).map_or(&[][..], Vec::as_slice);
        let action = levels.get(level(levels.len(), mods));
        action.copied().unwrap_or_default()
    }

    /// All that its keys can leave on after they are let go.
    fn lasting(&self) -> u32 {
        let does = self.keys.iter().flat_map(|k| k.1.iter().flatten());
        does.fold(0, |all, action| match action {
            Action::Lock(mask) | Action::Latch(mask) => all | mask,
            Action::None | Action::Set(_) => all,
        })
    }
}

/// The keys that are modifiers on a keyboard, whatever its layouts: both
/// Shifts, Controls, Alts and Supers, Num Lock, Caps Lock and `<LVL3>`, the
/// key some have for level three.
const USUAL: [u32; 11] = [42, 54, 29, 97, 56, 100, 125, 126, 69, 58, 84];

/// Whether the key is one of a keyboard's modifiers, which typing does not
/// include; the layouts in use may have more, which only [`Keyboard`] knows.
pub fn is_modifier(code: u32) -> bool {
    USUAL.contains(&code)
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

/// A modifier key that is down, with what it did when pressed: that is
/// undone as it is let go, whatever the layout or keymap is by then.
#[derive(Clone, Copy, Debug, Default)]
struct Down {
    code: u32,
    sets: u32,
    /// Latched as it is let go, unless another key was pressed meanwhile.
    latches: u32,
    /// Was locked when it was pressed, and is no longer once it is let go.
    unlocks: u32,
}

/// The most modifier keys held at once that are followed.
const MOST_HELD: usize = 16;

#[derive(Debug)]
pub struct Keyboard {
    keys: Modifiers,
    held: [Down; MOST_HELD],
    count: usize,
    latched: u32,
    locked: u32,
    group: u32,
}

impl Default for Keyboard {
    /// With the embedded keymap.
    fn default() -> Self {
        Keyboard {
            keys: super::keymap::embedded(),
            held: Default::default(),
            count: 0,
            latched: 0,
            locked: 0,
            group: 0,
        }
    }
}

impl Keyboard {
    pub fn mods(&self) -> Mods {
        let depressed = self.held[..self.count].iter().fold(0, |m, h| m | h.sets);
        Mods {
            depressed,
            latched: self.latched,
            locked: self.locked,
            group: self.group,
        }
    }

    /// Another keymap from now on, in its group `group`. What is held stays
    /// so until it is let go; a lock stays if the keymap has a key that takes
    /// it off again.
    pub fn use_keys(&mut self, keys: Modifiers, group: u32) -> Mods {
        self.group = if group < keys.groups { group } else { 0 };
        self.locked &= keys.lasting();
        self.latched &= keys.lasting();
        self.keys = keys;
        self.mods()
    }

    pub fn group(&self) -> u32 {
        self.group
    }

    /// Whether pressing the key now changes the modifiers.
    pub fn is_modifier(&self, code: u32) -> bool {
        self.does(code) != Action::None
    }

    fn does(&self, code: u32) -> Action {
        let on = self.mods();
        let on = on.effective() | on.locked;
        self.keys.does(code, self.group, on)
    }

    /// A key went down or up; the new state if the modifiers changed.
    pub fn key(&mut self, code: u32, pressed: bool) -> Option<Mods> {
        let before = self.mods();
        match pressed {
            true => self.press(code),
            false => self.release(code),
        }
        let after = self.mods();
        (after != before).then_some(after)
    }

    fn press(&mut self, code: u32) {
        let action = self.does(code);
        let held = &mut self.held[..self.count];
        if held.iter().any(|h| h.code == code) {
            return;
        }
        // A latch held with another key is only held.
        held.iter_mut().for_each(|h| h.latches = 0);
        if action == Action::None {
            // The key the latch was for; it is told before this is.
            self.latched = 0;
            return;
        }
        if self.count == MOST_HELD {
            return;
        }
        self.held[self.count] = self.down(code, action);
        self.count += 1;
    }

    /// What `action` does as its key goes down.
    fn down(&mut self, code: u32, action: Action) -> Down {
        let mut down = Down {
            code,
            ..Down::default()
        };
        match action {
            Action::None => {}
            Action::Set(mask) => down.sets = mask,
            Action::Lock(mask) | Action::Latch(mask) if self.locked & mask != 0 => {
                (down.sets, down.unlocks) = (mask, mask);
            }
            Action::Latch(mask) if self.latched & mask == 0 => {
                (down.sets, down.latches) = (mask, mask);
            }
            Action::Lock(mask) | Action::Latch(mask) => {
                down.sets = mask;
                self.latched &= !mask;
                self.locked |= mask;
            }
        }
        down
    }

    fn release(&mut self, code: u32) {
        let Some(at) = self.held[..self.count].iter().position(|h| h.code == code) else {
            return;
        };
        let up = self.held[at];
        self.held.copy_within(at + 1..self.count, at);
        self.count -= 1;
        self.latched |= up.latches;
        self.locked &= !up.unlocks;
    }

    /// The next layout, round the keymap's groups.
    pub fn next_group(&mut self) -> Mods {
        self.group = (self.group + 1) % self.keys.groups.max(1);
        self.mods()
    }

    /// Every key is up, as when the keyboard is taken away; locks and the
    /// layout stay.
    pub fn release_all(&mut self) -> Mods {
        (self.count, self.latched) = (0, 0);
        self.mods()
    }
}

#[cfg(test)]
mod tests;
