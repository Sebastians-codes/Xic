//! Which page stands in the place of the field, what it was told, and who is here to read it.

use std::sync::{Arc, PoisonError};

use qxtui::core::Ui;

use super::errand::{Errand, Told, Want};
use super::glide::{Slide, go, part};
use super::page::Kind;
use super::vivid::{SPAN, Vivid, Who};
use super::{Pulse, Rather};
use crate::about::About;
use crate::away::Event;
use crate::body::{LOOK, Load, Signs, Trace, beats};
use crate::day::Day;
use crate::drain::Spent;
use crate::read::vitals::{Cell, Charge};
use crate::session::Session;

/// Seconds in which one page goes, and the next one comes.
const TURN: f32 = 0.13;
/// Seconds without a key or the pointer after which somebody was away.
const AWAY: f64 = 600.0;
/// How often it is written down that somebody is here, and how long it is said what was missed.
const HERE: f64 = 60.0;
const SAID: f64 = 300.0;
/// Seconds before and after the minute of a page that are read with it: some frames.
const AROUND: f64 = 15.0;

/// What a part of the machine takes, on its way.
pub struct Watts {
    pub name: String,
    pub seen: f32,
}

/// All that goes out of the battery, in thousandths of a watt, and what each part of the machine
/// says it takes. Nothing while the cable gives it.
pub fn takers(signs: &Signs) -> Vec<(String, u32)> {
    let draining = signs.battery.filter(|battery| battery.charge == Charge::Draining);
    let Some(all) = draining.and_then(|battery| battery.power) else { return Vec::new() };
    let cards = signs.cards.iter().filter_map(|card| {
        let doing = card.sign.now?;
        let with = if doing.with_cpu { "processor and " } else { "" };
        Some((format!("{with}{}", card.maker), doing.power?))
    });
    [(String::new(), all)].into_iter().chain(cards).collect()
}

#[derive(Default)]
pub struct Pages {
    /// What stands there: a page, or the field. And what is to.
    shown: Option<Kind>,
    wanted: Option<Kind>,
    /// How much of it is gone, 0 to 1.
    gone: f32,
    asked: Option<Want>,
    /// The program and what is known of it; nothing, if it runs no more.
    pub about: Option<(Who, Option<Box<About>>)>,
    /// What it does right now, or did in the minute before the moment that is shown.
    pub vivid: Vivid,
    /// Where that minute ends, which slides to where one goes.
    pub until: Slide,
    /// What the record has of it around there, and for which look that was read.
    trace: Option<(Arc<str>, f64, Trace)>,
    pub day: Option<Day>,
    /// How much of the day is seen: it comes up when it is there.
    pub fresh_day: f32,
    pub events: Option<Vec<Event>>,
    pub battery: Option<Option<Spent>>,
    /// What the battery is like, and what goes out of it right now: all, then each part.
    pub cell: Option<Cell>,
    pub watts: Vec<Watts>,
    pub games: Option<Vec<Session>>,
    /// What happened while nobody was here, since when, and until when that is said.
    missed: Option<(f64, Vec<Event>, f64)>,
    /// Since when nothing was seen of it by somebody: the last time before this one.
    pub since: Option<f64>,
    /// When somebody was last here, and when that was written down.
    here: f64,
    written: f64,
}

impl Pages {
    pub fn shown(&self) -> Option<Kind> {
        self.shown
    }

    /// The one that is to stand there.
    pub fn wanted(&self) -> Option<Kind> {
        self.wanted
    }

    /// Has what is live go on. Answers whether something is on its way.
    pub(super) fn glide(&mut self, seconds: f32) -> bool {
        let fresh = if self.day.is_some() { 1.0 } else { 0.0 };
        let comes = go(&mut self.fresh_day, fresh, 1.0 - (-seconds * 9.0).exp(), 0.01);
        self.vivid.follow(seconds) | comes
    }

    /// Has the watts go on to what the battery and the cards say.
    pub(super) fn measure(&mut self, parts: Vec<(String, u32)>, seconds: f32) -> bool {
        self.watts.truncate(parts.len());
        let mut moves = false;
        for (nth, (name, power)) in parts.into_iter().enumerate() {
            let to = power as f32 / 1000.0;
            match self.watts.get_mut(nth).filter(|watts| watts.name == name) {
                Some(watts) => moves |= go(&mut watts.seen, to, part(seconds), 0.02),
                None => {
                    self.watts.truncate(nth);
                    self.watts.push(Watts { name, seen: to });
                }
            }
        }
        moves
    }

    /// How much of what stands there is seen, 0 to 1.
    pub fn lit(&self) -> f32 {
        1.0 - self.gone
    }
}

impl Pulse {
    /// Opens a page, or shuts it if it is the one that is open.
    pub(super) fn toggle(&mut self, ui: &mut Ui<Self>, kind: Kind) {
        if self.pages.wanted == Some(kind) {
            self.shut();
            return;
        }
        if kind == Kind::About && self.chosen.is_none() {
            let first = self.body.loads.first().map(|load| load.name.clone());
            if let Some(name) = first {
                self.choose(ui, &name);
            }
        }
        if kind == Kind::Away {
            self.pages.missed = None;
        }
        self.pages.wanted = Some(kind);
        self.ask();
    }

    /// Answers whether a page was open.
    pub(super) fn shut(&mut self) -> bool {
        let open = self.pages.wanted.take().is_some();
        self.ask();
        open
    }

    /// Has a page go or come, a little in each frame.
    pub(super) fn turn(&mut self, ui: &mut Ui<Self>, seconds: f32) {
        let pages = &mut self.pages;
        if pages.shown == pages.wanted {
            pages.gone = (pages.gone - seconds / TURN).max(0.0);
            return;
        }
        pages.gone += seconds / TURN;
        if pages.gone < 1.0 {
            return;
        }
        (pages.gone, pages.shown) = (1.0, pages.wanted);
        let kind = pages.shown;
        self.make_room(ui);
        // one that is a list is gone through by the keys
        match kind {
            Some(Kind::Away | Kind::Games) => ui.focus(self.parts.page),
            _ => ui.focus(self.parts.list),
        }
    }

    /// The page stands where the field does, or where the list does if there is no field.
    pub(super) fn make_room(&self, ui: &mut Ui<Self>) {
        let paged = self.pages.shown.is_some();
        ui.set_collapsed(self.parts.field, self.small || paged);
        ui.set_collapsed(self.parts.page, !paged);
        ui.set_collapsed(self.parts.side, self.small && paged);
    }

    /// Asks for what the page shows, if that is something else than before.
    pub(super) fn ask(&mut self) {
        let want = self.pages.wanted.and_then(|kind| match kind {
            Kind::About => {
                let (name, only) = self.who()?;
                let targets = Vec::new();
                let gone = crate::about::Question { name: name.clone(), targets, only };
                Some(Want::About(self.question(&name, only).unwrap_or(gone)))
            }
            Kind::Away => Some(Want::Away),
            Kind::Battery => Some(Want::Battery),
            Kind::Games => Some(Want::Games),
            // that is known here
            Kind::Keys => None,
        });
        if let Some(Want::About(question)) = &want {
            let who = (question.name.clone(), question.only);
            let before = self.pages.asked.as_ref().is_some_and(|asked| match asked {
                Want::About(of) => (&of.name, of.only) == (&who.0, who.1),
                _ => false,
            });
            let other = !self.pages.vivid.is_of(&who);
            if self.then.is_none() && (other || !before) {
                // the last minute of everybody is known already
                let past = self.live().0.past(&who.0, who.1).cloned().unwrap_or_default();
                self.pages.vivid.begin(who, &past, self.looked.1);
            }
            if other {
                self.pages.day.take_if(|day| day.name != question.name);
                self.pages.fresh_day =
                    if self.pages.day.is_some() { self.pages.fresh_day } else { 0.0 };
            }
        }
        if want != self.pages.asked {
            self.pages.asked = want.clone();
            (self.courier)(Errand::Show(want));
        }
    }

    /// Has the minute on a program's page go to the moment that is shown, and on with it. `on` is
    /// how far that went by itself.
    pub(super) fn trail(&mut self, on: f64, seconds: f64) {
        // now it ends a look ago: how a curve goes on from there is known then
        let to = self.then.as_ref().map_or(self.seen() - LOOK, |then| then.at);
        self.pages.until.follow(to, on, seconds, SPAN);
        let about = [self.pages.shown, self.pages.wanted].contains(&Some(Kind::About));
        let Some(who) = self.who().filter(|_| about) else { return };
        if self.then.is_none() {
            if self.pages.trace.take().is_some() {
                let past = self.live().0.past(&who.0, who.1).cloned().unwrap_or_default();
                self.pages.vivid.begin(who, &past, self.looked.1);
            }
            return;
        }
        let (look, until) = (self.look(), self.pages.until.seen());
        let pages = &mut self.pages;
        let known = pages.trace.as_ref().is_some_and(|(name, of, _)| *name == who.0 && *of == look);
        if !known {
            let record = self.record.read().unwrap_or_else(PoisonError::into_inner);
            let tape = record.tape(to.min(until) - SPAN - AROUND, to.max(until) + AROUND);
            pages.trace = Some((who.0.clone(), look, tape.trace(&who.0)));
        }
        if let Some((.., trace)) = &pages.trace {
            pages.vivid.recall(who, trace, until);
        }
    }

    pub(super) fn hear(&mut self, told: Told) {
        if let Told::Live(who, at, live) = told {
            // it is no news for who looks at the past
            if self.pages.vivid.is_of(&who) && self.then.is_none() {
                let (body, _) = self.live();
                let cores = body.threads.len().max(1) as f32;
                let load = body.loads.iter().find(|load| load.name == who.0);
                let [beats, held] = doing(load, who.1);
                // one of them has no others
                let several = load.filter(|load| who.1.is_none() && load.parts.len() > 1);
                let parts = several.map(|load| load.parts.clone()).unwrap_or_default();
                self.pages.vivid.take(at, *live, beats, held);
                self.pages.vivid.gather(&parts, cores);
            }
            return;
        }
        let pages = &mut self.pages;
        match told {
            Told::Live(..) => {}
            Told::About(who, about) => pages.about = Some((who, about)),
            Told::Day(day) => pages.day = Some(day),
            Told::Away(events) => pages.events = Some(events),
            Told::Battery(spent, cell) => (pages.battery, pages.cell) = (Some(spent), cell),
            Told::Games(games) => pages.games = Some(games),
            Told::Missed(since, mut events) => {
                pages.since = Some(since);
                events.retain(|event| event.what.is_trouble());
                let until = self.now + SAID;
                pages.missed = Some((since, events, until)).filter(|(_, all, _)| !all.is_empty());
            }
        }
    }

    /// What happened while nobody was here, for a while after somebody came back, and since when.
    pub(super) fn missed(&self) -> Option<(f64, &[Event])> {
        let missed = self.pages.missed.as_ref().filter(|(.., until)| self.now < *until);
        missed.filter(|_| self.then.is_none()).map(|(since, events, _)| (*since, &events[..]))
    }

    /// The program that is chosen, and the process of it if it is one.
    pub(super) fn who(&self) -> Option<Who> {
        let name = self.chosen.clone()?;
        // the past knows no processes one could name
        Some((name, self.process.filter(|_| self.then.is_none())))
    }

    /// Somebody pressed a key or moved the pointer.
    pub(super) fn is_here(&mut self) {
        if self.looked.1 == 0.0 {
            return;
        }
        let now = self.now + self.ahead;
        let before = std::mem::replace(&mut self.pages.here, now);
        if before > 0.0 && now - before > AWAY {
            (self.courier)(Errand::Back(before));
        }
        if now - self.pages.written > HERE {
            self.pages.written = now;
            (self.courier)(Errand::Here(now));
        }
    }

    /// Somebody opened pulse, who was last here at a time.
    pub(super) fn is_back(&mut self, since: Option<f64>, now: f64) {
        self.pages.since = since;
        if let Some(since) = since.filter(|since| now - since > AWAY) {
            (self.courier)(Errand::Back(since));
        }
    }

    /// Chooses a program in the list, and has it in sight.
    pub(super) fn choose(&mut self, ui: &mut Ui<Self>, name: &Arc<str>) {
        let room = (ui.rect(self.parts.list).h - 1).max(1) as usize;
        if let Some(list) = ui.get_mut(self.parts.list) {
            list.choose(self, name, room);
        }
        (self.chosen, self.process) = (Some(name.clone()), None);
        self.ask();
    }

    /// Chooses one process of a program.
    pub(super) fn choose_process(&mut self, ui: &mut Ui<Self>, name: &Arc<str>, pid: i32) {
        let room = (ui.rect(self.parts.list).h - 1).max(1) as usize;
        if let Some(list) = ui.get_mut(self.parts.list) {
            list.choose_process(self, name, pid, room);
        }
        (self.chosen, self.process) = (Some(name.clone()), Some(pid));
        self.ask();
    }

    /// Shows a moment of the past, and who it was about: the page makes way for it.
    pub(super) fn visit(&mut self, ui: &mut Ui<Self>, at: f64, name: Option<Arc<str>>) {
        self.shut();
        let took = self.go_to(at, Rather::Nearest);
        self.reveal(ui, took);
        if let Some(name) = name.filter(|name| self.load(name).is_some()) {
            self.choose(ui, &name);
        }
    }
}

/// The beats a program adds and the bytes it holds, or one process of it.
fn doing(load: Option<&Load>, only: Option<i32>) -> [f32; 2] {
    let Some(load) = load else { return [0.0; 2] };
    let Some(pid) = only else { return [load.beats(), load.held.all() as f32] };
    let part = load.parts.iter().find(|part| part.pid == pid);
    part.map_or([0.0; 2], |part| [beats(part.share), part.held.all() as f32])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{Card, Sign};
    use crate::read::vitals::{Battery, Doing};

    #[test]
    fn a_chip_that_is_both_takes_for_both_and_on_the_cable_nobody_is_asked() {
        let card = |maker, power, with_cpu| {
            let doing = Doing { power, with_cpu, ..Doing::default() };
            Card { maker, sign: Sign { now: Some(doing), ..Sign::default() } }
        };
        let cards = vec![card("AMD", Some(24_000), true), card("NVIDIA", None, false)];
        let battery = |charge| Battery { charge, power: Some(53_000), ..Battery::default() };
        let signs = |charge| Signs {
            cards: cards.clone(),
            battery: Some(battery(charge)),
            ..Signs::default()
        };
        let all = takers(&signs(Charge::Draining));
        assert_eq!(all, [(String::new(), 53_000), ("processor and AMD".to_owned(), 24_000)]);
        assert!(takers(&signs(Charge::Filling)).is_empty());
    }
}
