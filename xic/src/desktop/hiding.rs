//! When the pointer's picture is out of the way: from a key typed until the
//! mouse does something, and once it has done nothing for a while. Only the
//! picture: the pointer keeps its place and its focus.
//!
//! The mouse reports thousands of times a second, so no wake is set anew by
//! one: the wake there is runs out, then looks at when the last one was.

use std::time::Duration;

use layout::Point;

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
    /// A key moved the focus while no pointer was in sight: none is to show
    /// until the mouse does something.
    unseen: bool,
    /// A program had the pointer to itself: it was not to be hidden.
    spared: bool,
    /// The buttons down, whoever they are for.
    held: Vec<u32>,
}

impl Default for Hiding {
    fn default() -> Self {
        Hiding {
            idle: false,
            stirred: Duration::ZERO,
            due: None,
            unseen: false,
            spared: false,
            held: Vec::with_capacity(MOST_HELD),
        }
    }
}

impl Hiding {
    fn stir(&mut self, now: Duration) {
        (self.idle, self.stirred) = (false, now);
        self.due.get_or_insert(now + config::CURSOR_HIDES_AFTER);
    }

    pub(super) fn heard(&mut self, event: Event, now: Duration, at: Option<Point>) {
        // A pointer told where it is has not moved: a host says so as a
        // lock is let go, at the place we gave it.
        let used = match event {
            Event::Pointer { x, y } => at != Some(Point { x, y }),
            // A release alone is the end of what was done before the key.
            Event::Button { pressed, .. } => pressed,
            Event::Axis { .. } | Event::Wheel { .. } => true,
            _ => false,
        };
        if used {
            self.unseen = false;
        }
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
    /// A key moved the focus with no pointer in sight: it stays so.
    pub fn keep_unseen(&mut self) {
        self.hiding.unseen = true;
        self.hiding.due = None;
    }

    /// The mouse moved in a way that moves no pointer, as while one is locked.
    pub fn mouse_stirred(&mut self) {
        self.hiding.unseen = false;
    }

    /// Whether the pointer's picture is to be left out: not while a button is
    /// held or something is dragged, not while a screenshot is picked, and
    /// not where a program keeps the pointer to itself, which one that
    /// `holds` it does (as the server knows) and so does a fullscreen window.
    /// As that ends, the pointer shows and has its time anew.
    pub fn heed_cursor(&mut self, holds: bool) -> bool {
        let under = self.pointer.and_then(|at| self.monitors.at(at));
        let spared = holds || under.is_some_and(|m| self.covers_top(m.connector()));
        if std::mem::replace(&mut self.hiding.spared, spared) && !spared {
            self.hiding.stir(self.now);
        }
        let busy = !self.hiding.held.is_empty() || self.picking() || self.drag_cursor().is_some();
        self.hiding.unseen || (self.hiding.idle && !spared && !busy)
    }
}
