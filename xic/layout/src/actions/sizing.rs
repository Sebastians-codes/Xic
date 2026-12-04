//! The focused column's width: presets, steps, the full-width pin and
//! fullscreen.

use crate::column::{FULL, Width};
use crate::model::{Layout, WindowId};

/// Presets closer than this to the current width count as current.
const SAME: f64 = 1e-3;

impl Layout {
    /// Gives the focused column a width the user chose, computed from the one
    /// it shows now.
    fn resize(&mut self, next: impl FnOnce(f64) -> f64) {
        let ws = &mut self.workspaces[self.current.0];
        let alone = ws.is_alone();
        let Some(column) = ws.columns.get_mut(ws.focus) else {
            return;
        };
        let width = next(column.proportion(alone, &self.config));
        column.width = Width::User(width.clamp(self.config.min_width, FULL));
        column.pinned = false;
        column.fullscreen = false;
        ws.view.follow();
    }

    pub(super) fn cycle_preset_width(&mut self) {
        let presets = &self.config.presets;
        let first = presets.first().copied().unwrap_or(FULL);
        let current = self.workspaces[self.current.0].focused_column();
        let alone = self.workspaces[self.current.0].is_alone();
        let Some(now) = current.map(|c| c.proportion(alone, &self.config)) else {
            return;
        };
        let wider = presets.iter().copied().find(|&p| p > now + SAME);
        self.resize(|_| wider.unwrap_or(first));
    }

    pub(super) fn step_width(&mut self, by: f64) {
        self.resize(|now| now + by);
    }

    pub(super) fn toggle_pin_full(&mut self) {
        let ws = self.strip_mut();
        let Some(column) = ws.columns.get_mut(ws.focus) else {
            return;
        };
        column.pinned = !column.pinned;
        column.fullscreen = false;
        let unpinned = !column.pinned;
        if unpinned {
            column.width = Width::Auto;
        }
        ws.view.follow();
        if unpinned {
            self.reveal_left_neighbour();
        }
    }

    /// Starts the view at the left neighbour; fitting then gives way to the
    /// focused column if both don't fit.
    fn reveal_left_neighbour(&mut self) {
        let ws = &self.workspaces[self.current.0];
        let Some(neighbour) = ws.focus.checked_sub(1) else {
            return;
        };
        let screen = self.screen_of(self.current);
        let span = screen.and_then(|s| s.spans(ws).nth(neighbour));
        if let Some((x, _)) = span {
            self.workspaces[self.current.0].view.target = x - self.config.gaps;
        }
    }

    pub(super) fn toggle_fullscreen(&mut self) {
        let focused = self.workspaces[self.current.0].focused_column();
        let found = focused.and_then(|c| Some((c.focused()?, !c.fullscreen)));
        if let Some((window, on)) = found {
            self.set_fullscreen(window, on);
        }
    }

    pub(super) fn set_fullscreen(&mut self, window: WindowId, on: bool) {
        if let Some(ws) = self.workspace_of(window) {
            self.workspaces[ws.0].set_fullscreen(window, on);
        }
    }
}
