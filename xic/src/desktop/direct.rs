//! Whether a monitor may show a client's buffer straight from where it is:
//! only a fullscreen window's may. `Mod+Shift+D` switches all of it off and
//! on again, as `xic set direct-scanout` does: should a buffer show as
//! garbage there, that gets a composed picture back.

use layout::WindowId;

use super::Desktop;
use super::settings::Change;
use crate::config;
use crate::log::Level;
use crate::server::WindowRef;

#[derive(Debug)]
pub(super) struct Direct {
    pub(super) on: bool,
}

impl Default for Direct {
    fn default() -> Self {
        Direct {
            on: config::DIRECT_SCANOUT,
        }
    }
}

impl Desktop {
    /// The fullscreen window monitor `number` shows and focuses.
    fn fullscreen_on(&self, number: u32) -> Option<WindowId> {
        let monitor = self.monitors().find(|m| m.number() == number)?;
        let workspace = self.layout.shown_on(monitor.name())?;
        let window = self.layout.workspace(workspace)?.focused_window()?;
        let placed = self.layout.placement(window)?;
        placed.fullscreen.then_some(window)
    }

    /// Whether monitor `number` may be shown from a client's buffer as it
    /// is: it has a fullscreen window, direct scanout is on, the screen is not
    /// locked and Alt+Tab's cards are not over it.
    pub fn may_scan_out(&self, number: u32) -> bool {
        let free =
            self.direct.on && !self.locked && !self.shown.on(number) && !self.choosing_on(number);
        free && self.fullscreen_on(number).is_some()
    }

    /// The client whose buffer monitor `number` may be shown from.
    pub fn scanned_on(&self, number: u32) -> Option<WindowRef> {
        let window = self.fullscreen_on(number);
        let window = window.filter(|_| self.may_scan_out(number))?;
        self.clients.of(window)
    }

    pub(super) fn toggle_direct_scanout(&mut self) {
        let on = !self.direct.on;
        let said = if on { "on" } else { "off" };
        crate::log!(Level::Info, "direct scanout {said}");
        self.change(Change::DirectScanout(on));
    }
}

#[cfg(test)]
mod tests;
