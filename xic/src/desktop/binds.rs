//! What a key does as things are: what is under way, the ways out, the user's
//! changes, the keys chosen for something, and what xic comes with. Also the
//! next key told to the shell instead of done, for the user to give it to
//! something.

use std::time::Duration;

use super::Desktop;
use crate::input::bindings::{self, Command, Held, key, named};
use crate::input::binds::{Binds, Changed};
use crate::input::keyboard;
use crate::input::shortcut::Shortcut;

/// How long a key is waited for: whoever asked may be gone, and the next key
/// is then to do what it does.
const PATIENCE: Duration = Duration::from_secs(10);

/// What became of waiting for a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Something can have the key.
    Fits,
    /// It is needed for typing.
    Types,
    /// xic has no name for it.
    Nameless,
    /// None was pressed.
    GivenUp,
}

/// A key told, not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caught {
    pub key: Option<Shortcut>,
    /// What it does as things are, by its name in `bindings::named`.
    pub does: &'static str,
    pub outcome: Outcome,
}

#[derive(Debug, Default)]
pub(super) struct Keys {
    pub binds: Binds,
    /// Until when the next key is waited for.
    waits: Option<Duration>,
    caught: Option<Caught>,
}

impl Keys {
    pub fn due(&self) -> Option<Duration> {
        self.waits
    }

    pub fn waiting(&self) -> bool {
        self.waits.is_some()
    }

    /// No key is waited for any more, if one was.
    pub fn give_up(&mut self) {
        if self.waits.take().is_some() {
            self.caught = Some(Caught {
                key: None,
                does: "",
                outcome: Outcome::GivenUp,
            });
        }
    }
}

impl Desktop {
    /// What a key press means as things are.
    pub(super) fn bound(&self, code: u32) -> Option<Command> {
        let switching = self.switcher.active().then_some(code);
        let asked = switching.and_then(|c| bindings::switching(c, self.held));
        let command = asked.map(Command::Switch);
        command.or_else(|| self.bind(code, self.held))
    }

    /// What a key does with these held, with nothing under way.
    pub(super) fn bind(&self, code: u32, held: Held) -> Option<Command> {
        if let Some(way_out) = bindings::fixed(code, held) {
            return Some(way_out);
        }
        let alt_is_mod = self.options.alt_is_mod;
        let changed = self.keys.binds.of(code, held, alt_is_mod);
        if let Some(Changed::Does(command)) = changed {
            return Some(command);
        }
        // One the user gave up can be chosen for something.
        self.has_setting(code, held).or_else(|| match changed {
            Some(_) => None,
            None => bindings::press(code, held, alt_is_mod),
        })
    }

    /// What has a setting for its key.
    fn has_setting(&self, code: u32, held: Held) -> Option<Command> {
        if self.clips.takes(code, held) {
            return Some(Command::SaveClip);
        }
        if self.clips.takes_for_sound(code, held) {
            return Some(Command::SaveSound);
        }
        if self.clips.set.record_key.is(code, held) {
            return Some(Command::Record);
        }
        self.shell_keys.takes(code, held).map(Command::Shell)
    }

    /// Why something with a setting for its key cannot have this one: it is
    /// a bind, the user's or as xic comes.
    pub(super) fn taken(&self, key: Shortcut) -> Option<String> {
        let Shortcut { code, held } = key;
        let command = match self.keys.binds.of(code, held, false) {
            Some(Changed::Does(command)) => command,
            Some(Changed::GivenUp) => return None,
            None => bindings::press(code, held, false)?,
        };
        Some(format!("{key} is taken: {}", named::name(&command)))
    }

    /// The shell asks for the next key, or not any more.
    pub(super) fn wait_for_key(&mut self, on: bool) {
        if on {
            self.keys.waits = Some(self.now + PATIENCE);
        }
        // Behind the lock the keys are the locker's.
        if !on || self.locked {
            self.keys.give_up();
        }
    }

    /// Has the key told if one is waited for; whether it was.
    pub(super) fn catch_key(&mut self, code: u32) -> bool {
        let goes_on = keyboard::is_modifier(code) || bindings::fixed(code, self.held).is_some();
        if !self.keys.waiting() || self.locked || goes_on {
            return false;
        }
        self.swallow(code);
        let held = self.held.with_mod(self.options.alt_is_mod);
        let key = Shortcut { code, held };
        if code == key::ESC && held == Held::default() {
            self.keys.give_up();
            return true;
        }
        let outcome = match key.name() {
            None => Outcome::Nameless,
            Some(_) if key.types() => Outcome::Types,
            Some(_) => Outcome::Fits,
        };
        let does = self.bind(code, self.held);
        self.keys.waits = None;
        self.keys.caught = Some(Caught {
            key: key.name().map(|_| key),
            does: does.map_or("", |command| named::name(&command)),
            outcome,
        });
        true
    }

    pub(super) fn waited_for_key(&mut self) {
        if self.keys.waits.is_some_and(|until| until <= self.now) {
            self.keys.give_up();
        }
    }

    /// What became of the key waited for, once.
    pub fn take_caught(&mut self) -> Option<Caught> {
        self.keys.caught.take()
    }
}

#[cfg(test)]
mod tests;
