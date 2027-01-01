//! When the connectors are probed and looked at (`drm/looks.rs` says when,
//! `drm/probe.rs` probes off the loop).

use std::os::fd::BorrowedFd;

use super::Drm;
use crate::backend::drm::looks::{self, Due};
use crate::log::Level;

impl Drm {
    /// A device message says the connectors may have changed.
    pub fn message(&mut self) {
        self.owed.message(self.clock.now());
    }

    /// Does what is due; true if a look is to be made now.
    pub fn take_owed(&mut self) -> bool {
        match self.owed.take(self.clock.now(), self.probe.running()) {
            Some(Due::Probe) => {
                self.start_probe();
                false
            }
            Some(Due::Test) => true,
            None => false,
        }
    }

    /// Has every connector looked at anew. While the display is another's,
    /// nothing: coming back asks again.
    fn start_probe(&mut self) {
        if self.paused() {
            return;
        }
        let shown: Vec<u32> = self.screens.iter().map(|s| s.plan.pipe.connector).collect();
        let round = self.owed.round();
        let started = self.card.shared().and_then(|card| {
            self.probe.start(move || {
                let asked = card.resources().and_then(|(_, connectors)| {
                    let mut all = connectors;
                    looks::order(&mut all, &shown, round);
                    let mut all = all.into_iter();
                    all.try_for_each(|id| card.connector(id, true).map(drop))
                });
                if let Err(error) = asked {
                    crate::log!(Level::Warn, "displays not probed: {error}");
                }
            })
        });
        if let Err(error) = started {
            crate::log!(Level::Warn, "displays not probed: {error}");
        }
    }

    /// What turns readable when a probe is done.
    pub fn probed(&self) -> BorrowedFd<'_> {
        self.probe.done()
    }

    /// Takes the probe that is done; true if so, and a look is to be made.
    pub fn take_probe(&mut self) -> bool {
        let Some(took) = self.probe.finished() else {
            return false;
        };
        crate::log!(Level::Info, "displays probed in {} ms", took.as_millis());
        true
    }
}
