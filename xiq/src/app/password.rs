//! The password of a network never connected to before, typed into the
//! network popup: that stays open for it and has the keyboard, until it is sent,
//! given up (Escape, the network clicked again, the pointer away with nothing
//! typed) or something else gets the keyboard.

use super::*;
use crate::bar::parts::{Part, Popup};
use crate::bar::syspanel;
use crate::launcher::Key;
use crate::lock::secret::Secret;
use crate::services::sys::{Attempt, Needs, Net};

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// Typed, and what went wrong before.
    Typing(Option<Attempt>),
    /// Sent, as that attempt.
    Connecting(u32),
    /// No password is enough for it.
    Beyond,
}

pub struct Password {
    ssid: String,
    /// Its row among the networks shown.
    row: usize,
    typed: Secret,
    needs: Needs,
    state: State,
}

impl Password {
    /// What to ask for to connect to `net`, in that row; `None` if nothing.
    fn of(net: &Net, row: usize) -> Option<Self> {
        let state = match net.needs {
            Needs::Nothing => return None,
            Needs::Password { .. } => State::Typing(None),
            Needs::More => State::Beyond,
        };
        Some(Self { ssid: net.ssid.clone(), row, typed: Secret::new().ok()?, needs: net.needs, state })
    }

    fn typing(&self) -> bool {
        matches!(self.state, State::Typing(_))
    }

    pub fn shown(&self) -> syspanel::Asking<'_> {
        let says = match self.state {
            State::Typing(None) => "password",
            State::Typing(Some(Attempt::WrongPassword)) => "wrong password, try again",
            State::Typing(Some(_)) => "could not connect, try again",
            State::Connecting(_) => "connecting\u{2026}",
            State::Beyond => "needs more than a password: see nmtui",
        };
        syspanel::Asking { ssid: &self.ssid, row: self.row, typed: self.typed.count(), says, wrong: self.needs.refuses(self.typed.as_str()), open: self.typing() }
    }
}

impl AppState {
    /// Asks for what `net`, the network of that number, needs, in the panel
    /// on output `out`; false if it needs nothing.
    pub(super) fn ask_password(&mut self, i: usize, net: &Net, out: usize) -> bool {
        if !self.popup_open(Popup::Net) {
            self.net_page = 0; // (clicked on a widget, which shows the first)
        }
        let password = Password::of(net, i.saturating_sub(syspanel::first(self.sys_snap.nets.len(), self.net_page)));
        if password.is_none() {
            self.password = None;
            return false;
        }
        // (Asked for on a widget, the popup is not open yet, or another is.)
        if self.popups.shown() != Popup::Net {
            self.unpin_popup();
            self.show_popup(Part::Net);
        }
        self.password = password;
        self.bar_to(out);
        if self.active_out != out {
            // Another monitor's panel is still rolling up.
            self.password = None;
        }
        self.update_open();
        true
    }

    pub(super) fn drop_password(&mut self) {
        if self.password.take().is_some() {
            self.update_open();
            self.dirty_drop(Kind::Sys);
        }
    }

    /// Whether the panel stays open for it, wherever the pointer is.
    pub(super) fn password_holds(&self) -> bool {
        self.password.as_ref().is_some_and(|p| !matches!(p.state, State::Connecting(_)))
    }

    /// Whether the panel is to have the keyboard.
    pub(super) fn password_wants_keys(&self) -> bool {
        self.popup_open(Popup::Net) && self.password.as_ref().is_some_and(Password::typing)
    }

    /// The pointer or the keyboard went elsewhere: from the pointer only a
    /// password that is begun is kept.
    pub(super) fn password_left(&mut self, keyboard: bool) {
        let begun = self.password.as_ref().is_some_and(|p| !p.typed.is_empty());
        if self.password_holds() && (keyboard || !begun) {
            self.drop_password();
        }
    }

    pub(super) fn password_key(&mut self, k: Key) {
        let Some(p) = self.password.as_mut() else { return };
        match k {
            Key::Text(text) => p.typed.push(text),
            Key::Backspace => p.typed.pop(),
            Key::BackWord | Key::BackAll => p.typed.clear(),
            Key::Escape => return self.drop_password(),
            Key::Enter => return self.join_network(),
            _ => return,
        }
        self.dirty_drop(Kind::Sys);
    }

    /// Connects with what is typed, if that can be the password.
    pub(super) fn join_network(&mut self) {
        let ready = |p: &&mut Password| p.typing() && p.needs.refuses(p.typed.as_str()).is_none();
        let (Some(p), Some(worker)) = (self.password.as_mut().filter(ready), self.sys_worker.as_ref()) else { return };
        let Ok(fresh) = Secret::new() else { return };
        let typed = std::mem::replace(&mut p.typed, fresh);
        p.state = State::Connecting(worker.join(p.ssid.clone(), typed));
        // (With the pointer away it may close now.)
        self.update_open();
        self.dirty_drop(Kind::Sys);
    }

    /// An attempt to connect ended; what the user is to be told of it. In a
    /// panel that was closed meanwhile the password is not asked for again:
    /// that would take the keyboard from what the user does now.
    pub(super) fn password_joined(&mut self, attempt: u32, end: Attempt) -> Option<String> {
        let open = self.popup_open(Popup::Net);
        let p = self.password.as_mut().filter(|p| p.state == State::Connecting(attempt))?;
        if end != Attempt::Connected && open {
            p.state = State::Typing(Some(end));
            self.dirty_drop(Kind::Sys);
            return None;
        }
        let why = if end == Attempt::WrongPassword { "the password is wrong" } else { "it did not work" };
        let note = format!("Not connected to {}: {why}", p.ssid);
        self.drop_password();
        (end != Attempt::Connected).then_some(note)
    }
}

#[cfg(test)]
#[path = "password_tests.rs"]
mod tests;
