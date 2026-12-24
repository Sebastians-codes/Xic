//! Making displays dark and lit, as the server has them.

use super::super::{Backend, EventLoop};
use crate::backend::Event;
use crate::backend::drm::Power;

impl EventLoop {
    /// Switches the displays that are not as they are to be, and tells who
    /// asked. A dark one is no longer waited for by a lock.
    pub(super) fn follow_power(&mut self) {
        self.numbers.clear();
        let monitors = self.desktop.monitors().map(|m| m.number());
        self.numbers.extend(monitors);
        for at in 0..self.numbers.len() {
            let number = self.numbers[at];
            let lit = !self.server.dark(number);
            let power = match &mut self.backend {
                Backend::Tty(drm) => drm.power(number, lit),
                Backend::Headless(_) | Backend::Nested(_) if lit => Power::Lit,
                Backend::Headless(_) | Backend::Nested(_) => Power::Dark,
            };
            match power {
                Power::Dark if self.server.lock_undrawn(number) => {
                    self.report(number, Event::Dark);
                }
                Power::Refused => self.server.stays_lit(number),
                // Nothing of a lock has been shown on it since.
                Power::Relit => self.report(number, Event::Darkened),
                Power::Lit | Power::Fading | Power::Dark => {}
            }
        }
        self.server.tell_power();
    }

    /// The monitors that are to show anything.
    pub fn lit(&self) -> impl Iterator<Item = u32> {
        let all = self.desktop.monitors().map(|m| m.number());
        all.filter(|&number| !self.server.dark(number))
    }
}
