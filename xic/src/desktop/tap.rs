//! Mod pressed and let go of with nothing done in between: a tap, which opens
//! the launcher unless the user has chosen that it doesn't.

use std::time::Duration;

use layout::Action;

use super::Desktop;
use crate::backend::Event;
use crate::input::bindings::{Command, Held, Spawn, key};
use crate::server::Order;

/// Held longer it was reached for, and thought better of.
const TAP: Duration = Duration::from_millis(500);

#[derive(Debug)]
pub(super) struct Tap {
    pub on: bool,
    /// The key that is down, and since when, while nothing else was done.
    down: Option<(u32, Duration)>,
}

impl Default for Tap {
    fn default() -> Self {
        Tap {
            on: true,
            down: None,
        }
    }
}

/// Whether a key is Mod. Of the two Alts the right one is AltGr on many
/// keyboards.
fn is_mod(code: u32, alt_is_mod: bool) -> bool {
    matches!(code, key::LEFT_META | key::RIGHT_META) || alt_is_mod && code == key::LEFT_ALT
}

impl Tap {
    /// Takes in what happened, with these modifiers held before; whether it
    /// ended a tap.
    pub fn heard(&mut self, event: Event, held: Held, alt_is_mod: bool, now: Duration) -> bool {
        match event {
            Event::Key {
                code,
                pressed: true,
            } => {
                let alone = !held.shift && !held.ctrl && (!held.alt || alt_is_mod);
                let fresh = self.down.is_none() && alone && is_mod(code, alt_is_mod);
                self.down = fresh.then_some((code, now));
                false
            }
            Event::Key {
                code,
                pressed: false,
            } => {
                let down = self.down.take();
                down.is_some_and(|(key, since)| key == code && now <= since + TAP) && self.on
            }
            Event::Button { .. }
            | Event::Wheel { .. }
            | Event::Axis { .. }
            | Event::Gesture(_)
            | Event::FocusLost => {
                self.down = None;
                false
            }
            _ => false,
        }
    }
}

impl Desktop {
    /// Whether what happened ends a tap.
    pub(super) fn tap_heard(&mut self, event: Event) -> bool {
        let (held, alt) = (self.held, self.options.alt_is_mod);
        self.tap.heard(event, held, alt, self.now)
    }

    /// A key was let go of, which may end a tap.
    pub(super) fn let_go(&mut self, code: u32, tapped: bool) {
        self.release(code);
        if tapped {
            self.tapped();
        }
    }

    fn tapped(&mut self) {
        // (Held for a key that is waited for, and let go of again.)
        let busy = self.switcher.active() || self.keys.waiting();
        if self.locked || busy || self.drag_cursor().is_some() {
            return;
        }
        // As the bind has it: it takes the keyboard, and the pointer back.
        if self.layout.overview_open() {
            self.apply(Action::Overview(false));
        }
        self.order(Order::ReleaseHolds);
        self.run(Command::Spawn(Spawn::Launcher));
    }
}

#[cfg(test)]
mod tests;
