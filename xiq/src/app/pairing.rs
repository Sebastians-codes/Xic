//! New Bluetooth devices: searched for while the system panel lists them, and
//! paired there with the codes that show it is the right one. The panel stays
//! open while one is being paired, as a code may be asked for at any moment.
//! It has the keyboard only while one is typed into it.

use super::*;
use crate::bar::syspanel::{self, Field};
use crate::launcher::Key;
use crate::services::sys::{Answer, Asked, Code, Found, Paired};

/// The search, for as long as it goes on.
#[derive(Debug, Default)]
pub struct Adding {
    /// Which few of the found devices are shown.
    page: usize,
    pairing: Option<Pairing>,
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    /// Something is waited for, not the user.
    Going,
    Asked(Asked),
    Failed(Paired),
}

#[derive(Debug)]
struct Pairing {
    mac: String,
    name: String,
    /// Its row among the devices shown.
    row: usize,
    attempt: u32,
    /// The number of the last question that was answered.
    answered: u32,
    /// The user found the code to be the same.
    compared: bool,
    typed: String,
    state: State,
}

impl Pairing {
    /// What is asked for now, and its number.
    fn code(&self) -> Option<(u32, &Code)> {
        match &self.state {
            State::Asked(asked) => Some((asked.turn, &asked.code)),
            State::Going | State::Failed(_) => None,
        }
    }

    fn field(&self) -> Field<'_> {
        match &self.state {
            State::Going if self.compared => Field::Says("accept it there too"),
            State::Going => Field::Says("pairing\u{2026}"),
            State::Asked(Asked { code, .. }) => match code {
                Code::Compare(code) => Field::Compare(code),
                Code::Type { code, typed } => Field::Type { code, typed: *typed },
                Code::Enter { digits } => {
                    let says = if *digits { "the code it shows" } else { "its code, often 0000" };
                    Field::Enter { typed: &self.typed, says, ready: code.takes(&self.typed) }
                }
            },
            State::Failed(why) => Field::Says(failed(*why)),
        }
    }
}

fn failed(why: Paired) -> &'static str {
    match why {
        Paired::Refused => "wrong code, or it refused",
        Paired::NoAnswer => "no answer, is it in pairing mode?",
        Paired::Failed | Paired::Yes => "it did not work, try again",
    }
}

/// The found devices in the order they are shown in: the nearest first, but
/// under the pointer (`held`) none moves away.
fn settled(shown: &[Found], found: Vec<Found>, held: bool) -> Vec<Found> {
    if !held {
        return found;
    }
    let new = found.into_iter().filter(|f| shown.iter().all(|s| s.mac != f.mac));
    shown.iter().cloned().chain(new).collect()
}

impl Adding {
    pub fn shown(&self) -> syspanel::Adding<'_> {
        let pairing = self.pairing.as_ref().map(|p| syspanel::Pairing { mac: &p.mac, name: &p.name, row: p.row, field: p.field() });
        syspanel::Adding { page: self.page, pairing }
    }

    /// The device that is being paired, until that ended.
    fn going(&self) -> Option<&Pairing> {
        self.pairing.as_ref().filter(|p| !matches!(p.state, State::Failed(_)))
    }
}

impl AppState {
    /// Searches for new devices, or stops.
    pub(super) fn toggle_search(&mut self) {
        if self.adding.is_some() {
            return self.stop_search();
        }
        if let Some(worker) = self.sys_worker.as_ref().filter(|_| self.sys_snap.bt_on == Some(true)) {
            worker.search(true);
            self.adding = Some(Adding::default());
            self.dirty_drop(Kind::Sys);
        }
    }

    pub(super) fn stop_search(&mut self) {
        if self.adding.is_none() {
            return;
        }
        self.leave_pairing();
        self.adding = None;
        if let Some(worker) = self.sys_worker.as_ref() {
            worker.search(false);
        }
        self.update_open();
        self.dirty_drop(Kind::Sys);
    }

    pub(super) fn more_found(&mut self) {
        let pages = syspanel::pages(self.sys_snap.found.len());
        if let Some(adding) = self.adding.as_mut() {
            adding.page = (adding.page + 1) % pages;
            self.dirty_drop(Kind::Sys);
        }
    }

    /// Pairs the found device of that number, one at a time.
    pub(super) fn begin_pairing(&mut self, i: usize) {
        if self.adding.as_ref().is_none_or(|a| a.going().is_some()) {
            return;
        }
        // Only one thing is asked for in the panel.
        if self.password_holds() {
            self.drop_password();
        }
        let found = &self.sys_snap.found;
        let (Some(adding), Some(device), Some(worker)) = (self.adding.as_mut(), found.get(i), self.sys_worker.as_ref()) else { return };
        let (name, row) = (device.name.clone(), i.saturating_sub(syspanel::first(found.len(), adding.page)));
        let mac = device.mac.clone();
        let attempt = worker.pair(mac.clone());
        adding.pairing = Some(Pairing { mac, name, row, attempt, answered: 0, compared: false, typed: String::new(), state: State::Going });
        self.dirty_drop(Kind::Sys);
    }

    /// Back to the found devices, giving up the one that is being paired.
    pub(super) fn leave_pairing(&mut self) {
        let Some(adding) = self.adding.as_mut().filter(|a| a.pairing.is_some()) else { return };
        let going = adding.going().is_some();
        adding.pairing = None;
        if let Some(worker) = self.sys_worker.as_ref().filter(|_| going) {
            worker.stop_pairing();
        }
        self.update_open();
        self.dirty_drop(Kind::Sys);
    }

    /// The user says yes or no to the code that is shown or typed.
    pub(super) fn answer_code(&mut self, yes: bool) {
        let Some(p) = self.adding.as_mut().and_then(|a| a.pairing.as_mut()) else { return };
        let Some((turn, code)) = p.code() else { return };
        let answer = match code {
            Code::Compare(_) if yes => Answer::Same,
            Code::Compare(_) => Answer::No,
            Code::Enter { .. } if yes && code.takes(&p.typed) => Answer::Entered(std::mem::take(&mut p.typed)),
            Code::Enter { .. } | Code::Type { .. } => return,
        };
        p.compared = answer == Answer::Same;
        (p.answered, p.state) = (turn, State::Going);
        if let Some(worker) = self.sys_worker.as_ref() {
            worker.answer(turn, answer);
        }
        self.dirty_drop(Kind::Sys);
    }

    /// Whether the panel stays open for it, wherever the pointer is.
    pub(super) fn pairing_holds(&self) -> bool {
        self.adding.as_ref().is_some_and(|a| a.going().is_some())
    }

    /// Whether a code is to be typed into the panel.
    pub(super) fn pairing_wants_keys(&self) -> bool {
        let code = self.adding.as_ref().and_then(|a| a.pairing.as_ref()?.code());
        self.sys_ext.target() > 0.0 && matches!(code, Some((_, Code::Enter { .. })))
    }

    pub(super) fn pairing_key(&mut self, k: Key) {
        let Some(p) = self.adding.as_mut().and_then(|a| a.pairing.as_mut()) else { return };
        let Some((_, Code::Enter { digits })) = p.code() else { return };
        let (digits, most) = (*digits, if *digits { 6 } else { 16 });
        match k {
            Key::Text(text) => {
                let fits = text.chars().filter(|c| if digits { c.is_ascii_digit() } else { c.is_ascii_graphic() });
                p.typed.extend(fits.take(most - p.typed.len()));
            }
            Key::Backspace => drop(p.typed.pop()),
            Key::BackWord | Key::BackAll => p.typed.clear(),
            Key::Escape => return self.leave_pairing(),
            Key::Enter => return self.answer_code(true),
            _ => return,
        }
        self.dirty_drop(Kind::Sys);
    }

    /// The found devices of a new snapshot, as they are to be shown.
    pub(super) fn settle_found(&self, found: Vec<Found>) -> Vec<Found> {
        settled(&self.sys_snap.found, found, matches!(self.drop_hover_target, Some(Target::SysBtFound(_))))
    }

    /// Takes in what a new snapshot says of it; what the user is to be told
    /// if the panel closes with it.
    pub(super) fn pairing_told(&mut self) -> Option<String> {
        if self.sys_snap.bt_on != Some(true) {
            self.stop_search();
            return None;
        }
        let snap = &self.sys_snap;
        let p = self.adding.as_mut()?.pairing.as_mut().filter(|p| !matches!(p.state, State::Failed(_)))?;
        match snap.paired.filter(|(attempt, _)| *attempt == p.attempt) {
            Some((_, Paired::Yes)) => {
                // It is among the paired ones now.
                self.adding.as_mut()?.pairing = None;
                self.stop_search();
                None
            }
            Some((_, why)) => {
                p.state = State::Failed(why);
                let note = format!("Not paired with {}: {}", p.name, failed(why));
                self.update_open();
                self.dirty_drop(Kind::Sys);
                (self.sys_ext.target() == 0.0).then_some(note)
            }
            None => {
                // (A snapshot can be older than the answer to what it asks.)
                let asked = snap.asked.clone().filter(|a| a.attempt == p.attempt && a.turn > p.answered);
                if asked.as_ref().map(|a| a.turn) != p.code().map(|(turn, _)| turn) {
                    p.typed.clear();
                }
                p.state = asked.map_or(State::Going, State::Asked);
                self.dirty_drop(Kind::Sys);
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod tests;
