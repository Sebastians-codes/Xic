//! Keys and scrolling: what a bind takes, and what goes on to the clients.

use std::time::Duration;

use layout::{Action, Vertical};

use super::Desktop;
use super::picking::Purpose;
use crate::config;
use crate::input::bindings::{self, Command, Session, Spawn, Switch, key};
use crate::input::keyboard;
use crate::server::{Order, app_hash};

/// More keys than anyone holds; further binds are not remembered.
const MOST_SWALLOWED: usize = 32;

/// Whether holding the keys does it again and again.
pub(super) fn repeats(command: &Command) -> bool {
    match command {
        Command::Layout(action) => bindings::repeats(action),
        Command::Switch(ask) => matches!(ask, Switch::Step { .. }),
        _ => false,
    }
}

impl Desktop {
    pub(super) fn press(&mut self, code: u32) {
        // Whatever was repeating, a new key ends it.
        self.repeat.stop();
        if self.catch_key(code) {
            return;
        }
        // Esc ends a drag, and is no client's.
        if code == key::ESC && self.drag_cursor().is_some() && !self.grab.pressed_small() {
            self.cancel_drag();
            self.swallow(code);
            return;
        }
        if self.overview_key(code) {
            return;
        }
        // No client can keep a bind from us: an inhibitor covers only what
        // needs no Mod, and every bind we have needs it, is Alt+Tab, is a
        // key of its own or is one the user chose.
        let command = self.bound(code);
        // A locked screen's keys are the locker's.
        let command = command.filter(|c| !self.locked || bindings::while_locked(c));
        let Some(command) = command else {
            if !keyboard::is_modifier(code) && !self.switcher.active() {
                self.hiding.typed();
            }
            // While choosing, only the modifiers go on: nobody has the
            // keyboard, and its next holder is not to find a key down.
            match self.switcher.active() && !keyboard::is_modifier(code) {
                true => self.swallow(code),
                false => self.order(Order::Key {
                    code,
                    pressed: true,
                }),
            }
            return;
        };
        let command = self.arrow_places(code, &command).unwrap_or(command);
        self.swallow(code);
        // Reaching for Mod takes the pointer back from whoever holds it.
        if bindings::frees_pointer(&command) {
            self.order(Order::ReleaseHolds);
        }
        if repeats(&command) {
            self.repeat.start(code, command.clone(), self.now);
        }
        self.run(command);
    }

    /// This key's release is not for the clients either.
    pub(super) fn swallow(&mut self, code: u32) {
        if self.swallowed.len() < MOST_SWALLOWED && !self.swallowed.contains(&code) {
            self.swallowed.push(code);
        }
    }

    /// Does what a key is bound to, on its press and each repeat.
    pub(super) fn run(&mut self, command: Command) {
        match command {
            Command::Layout(mut action) => {
                // Another bind while choosing: what it does stands.
                self.switcher.stay();
                // A lifted tile is floating already: it is to stay so.
                if action == Action::ToggleOverview {
                    self.cancel_drag();
                }
                if action == Action::ToggleFloating {
                    match self.grab.keep() {
                        Some(keep) => action = keep,
                        None => self.end_drag(),
                    }
                }
                // The window it closes may have hidden the cursor, which is
                // then asked after before the next one is under it.
                self.sought |= action == Action::CloseFocused;
                let moves = matches!(
                    action,
                    Action::MoveColumn { .. }
                        | Action::MoveAside(_)
                        | Action::MoveWindow(_)
                        | Action::ConsumeOrExpel(_)
                        | Action::FillFloating { .. }
                );
                let before = moves.then(|| self.place()).flatten();
                self.apply(action);
                self.shoved |= moves && self.place() != before;
            }
            // The demo's windows are what a terminal would be.
            Command::Spawn(Spawn::Terminal) if self.options.demo > 0 => {
                self.apply(Action::OpenWindow);
            }
            Command::Spawn(Spawn::Copies) => self.toggle_copies(),
            Command::Spawn(spawn) => self.spawns.push(spawn),
            Command::ToggleOverlay => self.show_overlay(!self.overlay_shown()),
            Command::ToggleDirectScanout => self.toggle_direct_scanout(),
            Command::Switch(ask) => self.switch(ask),
            Command::Quit => self.quit = true,
            Command::PickShot => self.open_picker(Purpose::Shot),
            Command::TogglePin => self.toggle_pin(),
            Command::SaveClip => self.clips.asked = true,
            Command::SaveSound => self.clips.sound_asked = true,
            Command::Record => self.toggle_recording(),
            Command::Shell(key) => self.shell_keys.press(key),
            Command::ShootMonitor => self.shoot_monitor(),
            Command::Session(ask) => self.asks.push(ask),
        }
    }

    /// Shows what was copied, goes to it where it is open already, and closes
    /// it where it has the focus.
    fn toggle_copies(&mut self) {
        match self.clients.of_app(app_hash(config::COPIES_APP)) {
            Some(open) if self.layout.focus() == Some(open) => self.close_window(open),
            Some(open) => self.go_to(open),
            None => self.spawns.push(Spawn::Copies),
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
        self.end_switch(false);
    }

    pub(super) fn repeat_like_the_host(&mut self, rate: u32, delay: Duration) {
        self.repeat.configure(rate, delay);
        self.order(Order::RepeatInfo {
            rate: i32::try_from(rate).unwrap_or(0),
            delay: i32::try_from(delay.as_millis()).unwrap_or(i32::MAX),
        });
    }

    /// A scroll the binds don't use goes to the surface under the pointer.
    pub(super) fn scroll(&mut self, horizontal: bool, value: i32, v120: i32, finger: bool) {
        let bound = !horizontal && self.wheel(true).is_some();
        if !bound {
            self.order(Order::Axis {
                horizontal,
                value,
                v120,
                finger,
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
