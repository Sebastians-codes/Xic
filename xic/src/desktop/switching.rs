//! Alt+Tab on the desktop: the switcher's keys, the keyboard held back from
//! the clients while one chooses, so that the app being left never sees Alt
//! come up alone, and the going there when Alt is let go.

pub(super) mod previews;
pub(super) mod shown;

use layout::{Action, WindowId};

use super::Desktop;
use crate::input::bindings::{self, Command, Switch};

impl Desktop {
    /// What a key press means as things are.
    pub(super) fn bound(&self, code: u32) -> Option<Command> {
        let switching = self.switcher.active().then_some(code);
        let asked = switching.and_then(|c| bindings::switching(c, self.held));
        let command = asked.map(Command::Switch);
        let clip = self.clips.takes(code, self.held);
        let command = command.or(clip.then_some(Command::SaveClip));
        let sound = self.clips.takes_for_sound(code, self.held);
        let command = command.or(sound.then_some(Command::SaveSound));
        let record = self.clips.set.record_key.is(code, self.held);
        let command = command.or(record.then_some(Command::Record));
        let shell = self.shell_keys.takes(code, self.held);
        let command = command.or(shell.map(Command::Shell));
        command.or_else(|| bindings::press(code, self.held, self.options.alt_is_mod))
    }

    pub(super) fn switch(&mut self, ask: Switch) {
        match ask {
            Switch::Step { back, same_app } => self.step_switcher(back, same_app),
            Switch::Stay => self.switcher.stay(),
            Switch::Close => {
                if let Some(window) = self.switcher.chosen() {
                    self.close_window(window);
                }
            }
        }
        self.follow_choice();
    }

    fn step_switcher(&mut self, back: bool, same_app: bool) {
        let began = self.switcher.active();
        let current = self.layout.focus();
        let of = current.or_else(|| self.switcher.latest());
        let clients = &self.clients;
        let app = of.filter(|_| same_app).map(|w| clients.app(w));
        let among = |w| app.is_none_or(|app| clients.app(w) == app);
        self.switcher.step(current, back, among);
        if !began && self.switcher.active() {
            self.clients.hold_keyboard(true);
        }
    }

    /// Alt is no longer held, or the keyboard is gone: the clients get it
    /// back, at the chosen window if `go` says so.
    pub(super) fn end_switch(&mut self, go: bool) {
        if !self.switcher.active() {
            return;
        }
        let chosen: Option<WindowId> = self.switcher.end().filter(|_| go);
        self.follow_choice();
        if let Some(window) = chosen {
            self.apply(Action::Activate(window));
        }
        // Where the focus went while choosing, as to a new window.
        if let Some(focus) = self.layout.focus() {
            self.switcher.used(focus);
        }
        // Only now: the window being left is not to get it back on the way.
        self.clients.hold_keyboard(false);
    }
}

#[cfg(test)]
mod tests;
