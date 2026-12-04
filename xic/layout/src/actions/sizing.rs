//! The focused column's width: presets, steps, the full-width pin and
//! fullscreen.

use crate::column::{Column, FULL, Width};
use crate::model::Layout;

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

    /// A fullscreen window needs a column to itself; one leaving a stack takes
    /// the stack's width and pin along, so toggling back restores them.
    pub(super) fn toggle_fullscreen(&mut self) {
        let ws = self.strip_mut();
        let Some(column) = ws.columns.get_mut(ws.focus) else {
            return;
        };
        ws.view.follow();
        if column.fullscreen || column.windows.len() == 1 {
            column.fullscreen = !column.fullscreen;
            return;
        }
        let Some(window) = column.focused() else {
            return;
        };
        column.remove(column.focus);
        let own = Column {
            width: column.width,
            pinned: column.pinned,
            fullscreen: true,
            ..Column::new(window)
        };
        ws.insert_after_focus(own);
    }
}
