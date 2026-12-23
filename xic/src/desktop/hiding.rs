//! When the pointer's picture is out of the way: from a key typed until the
//! mouse does something, and once it has done nothing for a while. Only the
//! picture: the pointer keeps its place and its focus.
//!
//! The mouse reports thousands of times a second, so no wake is set anew by
//! one: the wake there is runs out, then looks at when the last one was.

use std::time::Duration;

use super::Desktop;
use crate::backend::Event;
use crate::config;

/// More buttons than a mouse has.
const MOST_HELD: usize = 16;

#[derive(Debug)]
pub(super) struct Hiding {
    /// Typed or rested since the mouse last did anything.
    idle: bool,
    /// When the mouse last did.
    stirred: Duration,
    due: Option<Duration>,
    /// The buttons down, whoever they are for.
    held: Vec<u32>,
}

impl Default for Hiding {
    fn default() -> Self {
        Hiding {
            idle: false,
            stirred: Duration::ZERO,
            due: None,
            held: Vec::with_capacity(MOST_HELD),
        }
    }
}

impl Hiding {
    fn stir(&mut self, now: Duration) {
        (self.idle, self.stirred) = (false, now);
        self.due.get_or_insert(now + config::CURSOR_HIDES_AFTER);
    }

    pub(super) fn heard(&mut self, event: Event, now: Duration) {
        match event {
            Event::Pointer { .. } | Event::Axis { .. } | Event::Wheel { .. } => self.stir(now),
            Event::Button { code, pressed } => {
                self.held.retain(|&c| c != code);
                if pressed && self.held.len() < MOST_HELD {
                    self.held.push(code);
                }
                self.stir(now);
            }
            // Their releases may never be heard of.
            Event::PointerLeft | Event::FocusLost => self.held.clear(),
            _ => {}
        }
    }

    /// The user typed into a program.
    pub(super) fn typed(&mut self) {
        (self.idle, self.due) = (true, None);
    }

    pub(super) fn due(&self) -> Option<Duration> {
        self.due
    }

    pub(super) fn timeout(&mut self, now: Duration) {
        if self.due.is_none_or(|due| due > now) {
            return;
        }
        let rested = self.stirred + config::CURSOR_HIDES_AFTER;
        self.due = (rested > now).then_some(rested);
        self.idle |= self.due.is_none();
    }
}

impl Desktop {
    /// Whether the pointer's picture is to be left out, as far as the desktop
    /// knows: not while a button is held or something is dragged, not while a
    /// screenshot is picked, and not over a fullscreen window, which keeps
    /// its own cursor. A locked or confined pointer is the server's to know.
    pub fn cursor_idle(&self) -> bool {
        let hiding = &self.hiding;
        if !hiding.idle || !hiding.held.is_empty() {
            return false;
        }
        if self.picking() || self.drag_cursor().is_some() {
            return false;
        }
        let under = self.pointer.and_then(|at| self.monitors.at(at));
        !under.is_some_and(|m| self.covers_top(m.connector()))
    }
}
