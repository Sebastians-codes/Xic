//! Keys that are the shell's wherever the user is: which they are, and those
//! pressed that it was not told of yet.

use super::Desktop;
use crate::input::bindings::Held;
use crate::input::shortcut::Shortcut;

#[derive(Debug, Default)]
pub(super) struct ShellKeys {
    all: Vec<Shortcut>,
    pressed: Vec<Shortcut>,
}

impl ShellKeys {
    pub fn all(&self) -> &[Shortcut] {
        &self.all
    }

    pub fn set(&mut self, all: Vec<Shortcut>) {
        self.all = all;
    }

    pub fn takes(&self, code: u32, held: Held) -> Option<Shortcut> {
        self.all.iter().copied().find(|key| key.is(code, held))
    }

    pub fn press(&mut self, key: Shortcut) {
        self.pressed.push(key);
    }
}

impl Desktop {
    /// The shell's keys pressed since the last call.
    pub fn take_shell_keys(&mut self) -> Vec<Shortcut> {
        std::mem::take(&mut self.shell_keys.pressed)
    }
}
