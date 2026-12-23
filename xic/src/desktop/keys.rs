//! Keys and scrolling: what a bind takes, and what goes on to the clients.

use std::time::Duration;

use layout::{Action, Vertical};

use super::Desktop;
use crate::input::bindings::{self, Command, Session, Spawn, key};
use crate::server::Order;

/// More keys than anyone holds; further binds are not remembered.
const MOST_SWALLOWED: usize = 32;

impl Desktop {
    pub(super) fn press(&mut self, code: u32) {
        // Whatever was repeating, a new key ends it.
        self.repeat.stop();
        // Esc ends a drag, and is no client's.
        if code == key::ESC && self.drag_cursor().is_some() {
            self.cancel_drag();
            self.swallow(code);
            return;
        }
        // No client can keep a bind from us: an inhibitor covers only what
        // needs no Mod, and every bind we have needs it or is a key of its own.
        let command = bindings::press(code, self.held, self.options.alt_is_mod);
        // A locked screen's keys are the locker's.
        let command = command.filter(|c| !self.locked || bindings::while_locked(c));
        let Some(command) = command else {
            self.order(Order::Key {
                code,
                pressed: true,
            });
            return;
        };
        self.swallow(code);
        // Reaching for Mod takes the pointer back from whoever holds it.
        if bindings::modded(code, &command) {
            self.order(Order::ReleaseHolds);
        }
        match command {
            Command::Layout(mut action) => {
                // A lifted tile is floating already: it is to stay so.
                if action == Action::ToggleFloating {
                    action = self.grab.keep().unwrap_or(action);
                }
                if bindings::repeats(&action) {
                    self.repeat.start(code, action.clone(), self.now);
                }
                self.apply(action);
            }
            // The demo's windows are what a terminal would be.
            Command::Spawn(Spawn::Terminal) if self.options.demo > 0 => {
                self.apply(Action::OpenWindow);
            }
            Command::Spawn(spawn) => self.spawns.push(spawn),
            Command::ToggleOverlay => self.show_overlay(!self.overlay_shown()),
            Command::ToggleDirectScanout => self.toggle_direct_scanout(),
            Command::Quit => self.quit = true,
            Command::PickShot => self.open_picker(),
            Command::ShootMonitor => self.shoot_monitor(),
            Command::Session(ask) => self.asks.push(ask),
        }
    }

    /// The release of this key is not for the clients.
    pub(super) fn swallow(&mut self, code: u32) {
        if self.swallowed.len() < MOST_SWALLOWED && !self.swallowed.contains(&code) {
            self.swallowed.push(code);
        }
    }

    pub(super) fn release(&mut self, code: u32) {
        self.repeat.release(code);
        match self.swallowed.iter().position(|&c| c == code) {
            Some(at) => {
                self.swallowed.swap_remove(at);
            }
            None => self.order(Order::Key {
                code,
                pressed: false,
            }),
        }
    }

    /// What the wheel is bound to as things are.
    pub(super) fn wheel(&self, down: bool) -> Option<Vertical> {
        let bound = bindings::wheel(down, self.held, self.options.alt_is_mod);
        bound.filter(|_| !self.locked)
    }

    pub(super) fn lose_keyboard(&mut self) {
        self.held = Default::default();
        self.repeat.stop();
        self.swallowed.clear();
        self.order(Order::ReleaseKeys);
    }

    pub(super) fn repeat_like_the_host(&mut self, rate: u32, delay: Duration) {
        self.repeat.configure(rate, delay);
        self.order(Order::RepeatInfo {
            rate: i32::try_from(rate).unwrap_or(0),
            delay: i32::try_from(delay.as_millis()).unwrap_or(i32::MAX),
        });
    }

    /// A scroll the binds don't use goes to the surface under the pointer.
    pub(super) fn scroll(&mut self, horizontal: bool, value: i32, v120: i32) {
        let bound = !horizontal && self.wheel(true).is_some();
        if !bound {
            self.order(Order::Axis {
                horizontal,
                value,
                v120,
            });
        }
    }

    /// What the keys asked of the session since the last call, moved to
    /// `into`: only a session on hardware does anything with it.
    pub fn take_session_asks(&mut self, into: &mut Vec<Session>) {
        into.append(&mut self.asks);
    }

    /// The programs asked for since the last call, moved to `into`.
    pub fn take_spawns(&mut self, into: &mut Vec<Spawn>) {
        into.append(&mut self.spawns);
    }
}
