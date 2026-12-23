//! New X11 windows that are not yet taken into the layout. Programs such as
//! Steam open windows that are gone again within a moment, often with nothing
//! drawn in them; one that is must not have moved the others.
//!
//! The keyboard does not wait: the newest has it, or the one asked to be
//! activated, as if it were in. `xwayland-satellite` makes a menu a popup of
//! the window it last saw focused; one without that becomes a window.
//!
//! Pure: the time is passed in, and with nothing waiting there is nothing to
//! wait for.

use std::time::Duration;

use crate::config;
use crate::rules::Set;
use crate::server::{About, WindowRef};

#[derive(Clone, Copy)]
pub(super) struct Waiting {
    pub window: WindowRef,
    /// It has asked for the screen meanwhile.
    pub fullscreen: bool,
    pub about: About,
    due: Duration,
}

#[derive(Default)]
pub(super) struct Settling {
    /// In the order they mapped.
    waiting: Vec<Waiting>,
    /// The waiting window that has the keyboard, until the focus is turned
    /// elsewhere.
    pub keyboard: Option<WindowRef>,
}

impl Settling {
    pub fn wait(&mut self, window: WindowRef, fullscreen: bool, about: About, now: Duration) {
        self.waiting.push(Waiting {
            window,
            fullscreen,
            about,
            due: now.saturating_add(config::X11_SETTLE),
        });
        if about.set.focus != Some(false) {
            self.keyboard = Some(window);
        }
    }

    pub fn contains(&self, window: WindowRef) -> bool {
        self.waiting.iter().any(|w| w.window == window)
    }

    /// The window has gone; whether it was still waiting. Its keyboard goes
    /// to the newest still waiting.
    pub fn forget(&mut self, window: WindowRef) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|w| w.window != window);
        if self.keyboard == Some(window) {
            self.keyboard = self.waiting.last().map(|w| w.window);
        }
        self.waiting.len() < before
    }

    /// The window asks for the screen, or no more; whether it is waiting.
    pub fn fullscreen(&mut self, window: WindowRef, on: bool) -> bool {
        let found = self.waiting.iter_mut().find(|w| w.window == window);
        found.map(|w| w.fullscreen = on).is_some()
    }

    /// Rules match a waiting window that did not before; whether it is one.
    pub fn ruled(&mut self, window: WindowRef, set: Set) -> bool {
        let found = self.waiting.iter_mut().find(|w| w.window == window);
        found
            .map(|w| w.about.set = w.about.set.under(set))
            .is_some()
    }

    /// The window says which app it is of; nothing for one not waiting.
    pub fn named(&mut self, window: WindowRef, app: u64) {
        let found = self.waiting.iter_mut().find(|w| w.window == window);
        if let Some(found) = found {
            found.about.app = app;
        }
    }

    /// When the next one has waited long enough.
    pub fn due(&self) -> Option<Duration> {
        self.waiting.first().map(|w| w.due)
    }

    /// The next one that has.
    pub fn take_due(&mut self, now: Duration) -> Option<Waiting> {
        self.due().filter(|&due| due <= now)?;
        Some(self.waiting.remove(0))
    }
}

#[cfg(test)]
mod tests;
