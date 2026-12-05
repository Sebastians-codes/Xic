//! New X11 windows that are not yet taken into the layout. Programs such as
//! Steam open windows that are gone again within a moment, often with nothing
//! drawn in them; one that is must not have moved the others. Pure: the time
//! is passed in, and with nothing waiting there is nothing to wait for.

use std::time::Duration;

use crate::config;
use crate::server::WindowRef;

#[derive(Clone, Copy)]
pub(super) struct Waiting {
    pub window: WindowRef,
    /// It has asked for the screen meanwhile.
    pub fullscreen: bool,
    /// It was to be brought to the user meanwhile.
    pub activate: bool,
    due: Duration,
}

/// The windows waiting, in the order they mapped.
#[derive(Default)]
pub(super) struct Settling(Vec<Waiting>);

impl Settling {
    pub fn wait(&mut self, window: WindowRef, fullscreen: bool, now: Duration) {
        self.0.push(Waiting {
            window,
            fullscreen,
            activate: false,
            due: now.saturating_add(config::X11_SETTLE),
        });
    }

    /// The window has gone; whether it was still waiting.
    pub fn forget(&mut self, window: WindowRef) -> bool {
        let before = self.0.len();
        self.0.retain(|w| w.window != window);
        self.0.len() < before
    }

    /// The window asks for the screen, or no more; whether it is waiting.
    pub fn fullscreen(&mut self, window: WindowRef, on: bool) -> bool {
        let found = self.0.iter_mut().find(|w| w.window == window);
        found.map(|w| w.fullscreen = on).is_some()
    }

    /// The window is to be brought to the user; whether it is waiting.
    pub fn activate(&mut self, window: WindowRef) -> bool {
        let found = self.0.iter_mut().find(|w| w.window == window);
        found.map(|w| w.activate = true).is_some()
    }

    /// When the next one has waited long enough.
    pub fn due(&self) -> Option<Duration> {
        self.0.first().map(|w| w.due)
    }

    /// The next one that has.
    pub fn take_due(&mut self, now: Duration) -> Option<Waiting> {
        self.due().filter(|&due| due <= now)?;
        Some(self.0.remove(0))
    }
}

#[cfg(test)]
mod tests;
