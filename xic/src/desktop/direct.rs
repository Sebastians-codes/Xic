//! Whether a monitor may show a client's buffer straight from where it is.
//! Only a fullscreen window's monitor may, and any bound key ends it: should
//! a buffer show as garbage there, reaching for a key gets a composed picture
//! back, which stays until that window left the fullscreen it was in.

use layout::WindowId;

use super::Desktop;
use crate::config;

#[derive(Debug)]
pub(super) struct Direct {
    pub(super) on: bool,
    /// Fullscreen windows composed since a key was bound while they showed.
    composed: Vec<WindowId>,
}

impl Default for Direct {
    fn default() -> Self {
        Direct {
            on: config::DIRECT_SCANOUT,
            composed: Vec::new(),
        }
    }
}

impl Desktop {
    /// The fullscreen window monitor `number` shows and focuses.
    fn fullscreen_on(&self, number: u32) -> Option<WindowId> {
        let monitor = self.monitors.get(number)?;
        let workspace = self.layout.shown_on(monitor.name())?;
        let window = self.layout.workspace(workspace)?.focused_window()?;
        let placed = self.layout.placement(window)?;
        placed.fullscreen.then_some(window)
    }

    fn fullscreen(&self) -> impl Iterator<Item = WindowId> {
        let monitors = self.monitors();
        monitors.filter_map(|m| self.fullscreen_on(m.number()))
    }

    /// Whether monitor `number` may be shown from a client's buffer as it
    /// is: it has a fullscreen window, no key asked for composing since it
    /// came, and the screen is not locked.
    pub fn may_scan_out(&mut self, number: u32) -> bool {
        self.forget_left();
        let fullscreen = self.fullscreen_on(number);
        let free = fullscreen.is_some_and(|w| !self.direct.composed.contains(&w));
        self.direct.on && !self.locked && free
    }

    /// Forgets the windows that left the fullscreen a key found them in.
    fn forget_left(&mut self) {
        if !self.direct.composed.is_empty() {
            let mut composed = std::mem::take(&mut self.direct.composed);
            composed.retain(|&w| self.fullscreen().any(|f| f == w));
            self.direct.composed = composed;
        }
    }

    /// A key was bound: what is fullscreen now is composed from now on.
    pub(super) fn compose_after_bind(&mut self) {
        self.forget_left();
        let mut composed = std::mem::take(&mut self.direct.composed);
        let before = composed.len();
        for window in self.fullscreen() {
            if !composed.contains(&window) {
                composed.push(window);
            }
        }
        self.dirty |= composed.len() > before;
        self.direct.composed = composed;
    }
}

#[cfg(test)]
mod tests;
