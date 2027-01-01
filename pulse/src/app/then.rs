//! Going back: the screen shows the machine as it was at a moment of the record, and from there
//! it goes on as it did.

use std::sync::PoisonError;

use super::{Pulse, Took};
use crate::body::{Body, LOOK};
use crate::heart::Heart;
use crate::record::Tape;

/// Seconds before now that are now: the record is behind by as much as two of its frames.
const NEAR: f64 = 15.0;
/// Seconds before a moment that the field shows, and a few after it.
const BEFORE: f64 = 90.0;
const AFTER: f64 = 6.0;

pub struct Then {
    /// The moment that is shown, by the clock on the wall.
    pub at: f64,
    /// It stays under somebody's hand. Else it goes on as time does.
    pub held: bool,
    /// What was recorded around it.
    pub tape: Tape,
    /// The look the figures are of, by the clock on the wall.
    look: f64,
    /// The machine now, which goes on meanwhile.
    body: Body,
    heart: Heart,
}

/// Where to go from a time in which nobody recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rather {
    Before,
    After,
    Nearest,
}

impl Pulse {
    pub fn then(&self) -> Option<&Then> {
        self.then.as_ref()
    }

    /// The machine as it is now, whatever is shown.
    pub fn live(&self) -> (&Body, &Heart) {
        self.then.as_ref().map_or((&self.body, &self.heart), |then| (&then.body, &then.heart))
    }

    pub(super) fn live_body(&mut self) -> &mut Body {
        self.then.as_mut().map_or(&mut self.body, |then| &mut then.body)
    }

    /// The clock of the heart that is shown.
    pub fn time(&self) -> f64 {
        self.then.as_ref().map_or(self.now, |then| then.at)
    }

    /// The look the figures are of, by the clock on the wall.
    pub fn look(&self) -> f64 {
        self.then.as_ref().map_or(self.looked.1, |then| then.look)
    }

    /// How much of the time to the next look has passed, of those that are shown.
    pub fn since_look(&self) -> f32 {
        self.then
            .as_ref()
            .map_or_else(|| self.since_live(), |then| ((then.at - then.look) / LOOK) as f32)
    }

    /// The time on the wall that is shown where things move along with it.
    pub(super) fn shown(&self) -> f64 {
        self.then.as_ref().map_or_else(|| self.seen(), |then| then.at)
    }

    /// Lets the heart go on to `now`, and the past as far.
    pub fn beat(&mut self, now: f64) {
        let passed = (now - self.now).clamp(0.0, 0.25);
        self.now = now;
        let Some(then) = &mut self.then else { return self.heart.run(now, self.body.drive()) };
        then.heart.run(now, then.body.drive());
        if !then.held {
            then.at += passed;
        }
        self.show();
    }

    /// Goes to a time of the past, or as near to it as the record does.
    pub fn go_to(&mut self, at: f64, rather: Rather) -> Took {
        let record = self.record.read().unwrap_or_else(PoisonError::into_inner);
        let near = self.seen() - NEAR;
        let ends = record.ends().filter(|[first, _]| *first < near);
        let Some([first, last]) = ends else { return Took::Nothing };
        let at = match record.hole(at) {
            Some([from, to]) => match rather {
                Rather::Before => from,
                Rather::After => to,
                Rather::Nearest if at - from < to - at => from,
                Rather::Nearest => to,
            },
            None => at,
        };
        drop(record);
        if at > near {
            self.to_now();
            return Took::Now;
        }
        let at = at.clamp(first, last);
        match &mut self.then {
            Some(then) => then.at = at,
            None => {
                let mut body = Body::default();
                body.set_order(self.body.order());
                self.then = Some(Then {
                    at,
                    held: false,
                    tape: Tape::default(),
                    look: f64::NAN,
                    body: std::mem::replace(&mut self.body, body),
                    heart: std::mem::take(&mut self.heart),
                });
            }
        }
        self.show();
        Took::Then
    }

    /// Holds the moment that is shown, or lets it go on.
    pub fn hold(&mut self, held: bool) {
        if let Some(then) = &mut self.then {
            then.held = held;
        }
    }

    /// Shows what is now. Answers whether it did not already.
    pub fn to_now(&mut self) -> bool {
        let Some(then) = self.then.take() else { return false };
        let order = self.body.order();
        (self.body, self.heart) = (then.body, then.heart);
        self.body.set_order(order);
        true
    }

    /// Takes from the record what is to be seen of the moment.
    fn show(&mut self) {
        let Some(then) = &mut self.then else { return };
        let record = self.record.read().unwrap_or_else(PoisonError::into_inner);
        let Some([first, last]) = record.ends() else { return };
        // it goes on where somebody recorded again
        let at = record.hole(then.at).map_or(then.at, |[_, to]| to);
        then.at = at.clamp(first, last);
        let look = (then.at / LOOK).floor() * LOOK;
        if look != then.look {
            then.look = look;
            then.tape = record.tape(look - BEFORE, look + AFTER);
            self.body.recall(&then.tape, look);
        }
        self.heart = Heart::of(record.beats(then.at - BEFORE, then.at + 3.0));
    }
}
