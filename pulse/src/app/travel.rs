//! Going about in the past: by steps, to what happened, to a time that is typed, and by the strip
//! of the day.

use std::hash::{DefaultHasher, Hash, Hasher};

use qxtui::core::Ui;
use qxtui::core::canvas::Canvas;
use qxtui::render::TextStyle;
use qxtui::terminal::{Key, KeyEvent};

use super::glide::between;
use super::past::{PastView, SLIDE, STEP};
use super::strip::StripEvent;
use super::{Pulse, Rather, Took};
use crate::away::{Event, What};

/// How many steps one is with shift.
const FAR: f64 = 10.0;
/// What happened less than so many seconds from where one is, is where one is.
const SAME: f64 = 20.0;
/// Seconds for which something is said.
const SAID: f32 = 4.0;

impl Pulse {
    /// What a key does to the time that is shown. Answers whether it was for that.
    pub(super) fn travels(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let now = self.seen();
        if let Some(entry) = &mut self.entry {
            match key.key {
                Key::Escape => self.entry = None,
                Key::Backspace => entry.take_back(),
                Key::Enter => {
                    let at = entry.moment(&self.zone, now);
                    self.entry = None;
                    match at {
                        Some(at) => self.go_to_moment(ui, at),
                        None => self.say_of_time("That is no time: 14:05 is one, or 905"),
                    }
                }
                _ if key.ch > ' ' => {
                    entry.add(key.ch);
                }
                _ => {}
            }
            return true;
        }
        if self.then.is_none() || self.typing {
            return false;
        }
        if key.key == Key::Space {
            self.stand();
            return true;
        }
        // in the past there are no processes to unfold: what does that now goes along time
        if self.pages.shown().is_some() {
            return false;
        }
        let steps = if key.shift { FAR } else { 1.0 };
        match key.key {
            Key::Left => self.step(ui, -steps),
            Key::Right => self.step(ui, steps),
            _ => return false,
        }
        true
    }

    /// What the strip of the day asks for.
    pub(super) fn travel(&mut self, ui: &mut Ui<Self>, event: StripEvent) {
        let known = self.known();
        match event {
            StripEvent::Go { at, held } => {
                let took = self.go_to(at, Rather::Nearest);
                self.hold(held);
                self.center(ui, took);
            }
            StripEvent::Stretch(times) => {
                self.sight_of(ui, |past| past.sight().stretch(times, known))
            }
            StripEvent::Zoom(by) => self.zoom(ui, STEP.powf(by)),
            StripEvent::Slide(by) => {
                self.sight_of(ui, |past| past.sight().slide(by * SLIDE, known))
            }
        }
    }

    fn sight_of(&self, ui: &mut Ui<Self>, with: impl FnOnce(&mut PastView)) {
        if let Some(past) = ui.get_mut(self.parts.past) {
            with(past);
        }
    }

    /// Looks closer at the moment that is shown, or further away.
    pub(super) fn look_closer(&mut self, ui: &mut Ui<Self>, closer: bool) {
        self.zoom(ui, if closer { 1.0 / STEP } else { STEP });
    }

    fn zoom(&mut self, ui: &mut Ui<Self>, by: f64) {
        let (known, at) = (self.known(), self.then.as_ref().map(|then| then.at));
        self.sight_of(ui, |past| {
            let sight = past.sight();
            let after = at.map_or(0.0, |at| sight.after(at, known[1]));
            sight.zoom(by, after, known);
        });
    }

    /// Goes a sixtieth of what the graph shows back or on, so many times.
    pub(super) fn step(&mut self, ui: &mut Ui<Self>, by: f64) {
        let far = ui.get(self.parts.past).map_or(300.0, PastView::span) / 60.0 * by.abs();
        let (at, rather) = match &self.then {
            Some(then) if by < 0.0 => (then.at - far, Rather::Before),
            Some(then) => (then.at + far, Rather::After),
            None if by < 0.0 => (self.seen() - far.max(20.0), Rather::Before),
            None => return,
        };
        let took = self.go_to(at, rather);
        self.reveal(ui, took);
    }

    /// Goes to what happened before the moment that is shown, or next after it.
    pub(super) fn go_to_event(&mut self, ui: &mut Ui<Self>, next: bool) {
        let at = self.then.as_ref().map_or_else(|| self.seen(), |then| then.at);
        let known = self.known()[0];
        let events = self.pages.events.iter().flatten().map(|event| event.peak);
        let events = events.filter(|peak| *peak >= known);
        let found = match next {
            true => events.filter(|peak| *peak > at + SAME).min_by(f64::total_cmp),
            false => events.filter(|peak| *peak < at - SAME).max_by(f64::total_cmp),
        };
        match found {
            Some(at) => self.go_to_moment(ui, at),
            None if next => {
                let text =
                    if self.then.is_some() { "Nothing happened since then" } else { "This is now" };
                self.say_of_time(text);
            }
            None => self.say_of_time("Nothing happened before that"),
        }
    }

    /// What happened at the moment that is shown, the worst of it.
    pub(super) fn event(&self) -> Option<&Event> {
        let at = self.then.as_ref()?.at;
        let is_then = |event: &&Event| event.from - SAME / 2.0 <= at && at <= event.to + SAME;
        let events = self.pages.events.iter().flatten().filter(is_then);
        events.filter(|event| event.what != What::Off).min_by_key(|event| event.what.rank())
    }

    /// Says something about the time, where the times are.
    pub(super) fn say_of_time(&mut self, text: &'static str) {
        self.heard = Some((text, self.now));
    }

    /// How much is seen of what was said last, 0 to 1.
    fn hears(&self) -> Option<(&'static str, f32)> {
        let (text, since) = self.heard?;
        let age = (self.now - since) as f32;
        let seen = between(age.min(SAID - age), 0.0, 0.15);
        (age < SAID).then_some((text, seen))
    }

    /// Something that is another number when what is written of the time looks otherwise.
    pub(super) fn time_stamp(&self) -> u64 {
        let mut all = DefaultHasher::new();
        (&self.entry, self.hears().map(|(text, seen)| (text, seen.to_bits()))).hash(&mut all);
        all.finish()
    }

    /// Writes the time that is typed, or what was said of it. Answers where that ends.
    pub(super) fn write_time(&self, canvas: &mut Canvas<'_>, [mut x, y]: [i32; 2]) -> Option<i32> {
        let (theme, ground) = (canvas.theme(), canvas.theme().overlay_ground());
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        let Some(entry) = &self.entry else {
            let (text, seen) = self.hears()?;
            let seen = if canvas.has_shapes() { seen } else { 1.0 };
            return Some(x + canvas.text(x, y, text, ink(theme.text.faded(ground, 1.0 - seen))));
        };
        x += canvas.text(x, y, "go to ", ink(theme.dim));
        x += canvas.text(x, y, entry.text(), ink(theme.accent));
        x += canvas.text(x, y, " ", TextStyle { bg: theme.accent, ..ink(theme.accent) });
        if entry.text().is_empty() {
            x += canvas.text(x, y, " a time, as 14:05", ink(theme.dim));
        }
        Some(x)
    }

    /// Goes to a moment, which the graph then has in its middle.
    pub(super) fn go_to_moment(&mut self, ui: &mut Ui<Self>, at: f64) {
        let took = self.go_to(at, Rather::Nearest);
        self.center(ui, took);
    }

    fn center(&mut self, ui: &mut Ui<Self>, took: Took) {
        let (known, at) = (self.known(), self.time());
        match took {
            Took::Then => self.sight_of(ui, |past| past.sight().center(at, known)),
            Took::Now => self.sight_of(ui, |past| past.sight().show_now()),
            Took::Nothing => self.reveal(ui, took),
        }
    }

    /// Has the graph show the moment that was gone to, where that is not in sight.
    pub(super) fn reveal(&mut self, ui: &mut Ui<Self>, took: Took) {
        let (known, at) = (self.known(), self.time());
        if took == Took::Then {
            self.sight_of(ui, |past| past.sight().reveal(at, known));
        }
        if took == Took::Nothing {
            self.say_of_time("There is no past yet: pulse has only just begun to record it");
        }
    }
}
