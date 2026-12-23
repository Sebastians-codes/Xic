//! Moving keyboard focus through the strip, a column, and across monitors.

use super::{Horizontal, Vertical};
use crate::geom::Rect;
use crate::model::{Layout, WindowId};

#[derive(Debug, Clone, Copy)]
pub(super) enum Side {
    Left,
    Right,
    Above,
    Below,
}

impl From<Horizontal> for Side {
    fn from(to: Horizontal) -> Self {
        match to {
            Horizontal::Left => Side::Left,
            Horizontal::Right => Side::Right,
        }
    }
}

impl From<Vertical> for Side {
    fn from(to: Vertical) -> Self {
        match to {
            Vertical::Up => Side::Above,
            Vertical::Down => Side::Below,
        }
    }
}

/// How far `other` lies beyond `from` on that side; `None` if it doesn't.
fn distance(from: &Rect, other: &Rect, side: Side) -> Option<i32> {
    let (facing, gap) = match side {
        Side::Left => (from.overlaps_y(other), from.loc.x - other.right()),
        Side::Right => (from.overlaps_y(other), other.loc.x - from.right()),
        Side::Above => (from.overlaps_x(other), from.loc.y - other.bottom()),
        Side::Below => (from.overlaps_x(other), other.loc.y - from.bottom()),
    };
    (facing && gap >= 0).then_some(gap)
}

/// The index one step from `at` in a list of `len`, if there is one.
pub(super) fn step(at: usize, len: usize, forward: bool) -> Option<usize> {
    match forward {
        true => (at + 1 < len).then_some(at + 1),
        false => at.checked_sub(1),
    }
}

impl Layout {
    pub(super) fn activate(&mut self, window: WindowId) {
        if self.scratch.contains(&window) {
            return self.unstash(window);
        }
        let Some(ws) = self.workspace_of(window) else {
            return;
        };
        let strip = &mut self.workspaces[ws.0];
        let found =
            strip.columns.iter().enumerate().find_map(|(c, column)| {
                Some((c, column.windows.iter().position(|&w| w == window)?))
            });
        let Some((column, row)) = found else {
            strip.focus_float(window);
            return self.focus_workspace(ws);
        };
        strip.float_focus = None;
        strip.focus = column;
        strip.columns[column].focus = row;
        strip.view.follow();
        self.focus_workspace(ws);
    }

    /// Focuses the window under the pointer without scrolling to it. Ignored
    /// unless the window is on a shown workspace and reaches into the view.
    pub(super) fn pointer_focus(&mut self, window: WindowId) {
        let Some(ws) = self.workspace_of(window) else {
            return;
        };
        let Some(host) = self.host_index(ws) else {
            return;
        };
        if self.monitors[host].active != Some(ws) {
            return;
        }
        if self.workspaces[ws.0].floating.contains(&window) {
            self.workspaces[ws.0].focus_float(window);
            return self.focus_monitor(host);
        }
        let screen = self.screen(host);
        let strip = &self.workspaces[ws.0];
        let found = strip.columns.iter().enumerate().find_map(|(c, column)| {
            let row = column.windows.iter().position(|&w| w == window)?;
            Some((c, row))
        });
        let Some((column, row)) = found else {
            return;
        };
        let view = strip.view.target;
        let reaches = screen.spans(strip).nth(column);
        if !reaches.is_some_and(|(x, w)| x < view + screen.work.size.w && view < x + w) {
            return;
        }
        let strip = &mut self.workspaces[ws.0];
        strip.float_focus = None;
        strip.focus = column;
        strip.columns[column].focus = row;
        strip.view.held = true;
        self.focus_monitor(host);
    }

    /// The nearest monitor on that side which shows a workspace.
    pub(super) fn neighbour_monitor(&self, side: Side) -> Option<usize> {
        let from = self.monitors.get(self.focused)?.info.rect;
        let beyond = self.monitors.iter().enumerate().filter_map(|(i, m)| {
            m.active?;
            Some((distance(&from, &m.info.rect, side)?, i))
        });
        beyond.min().map(|(_, i)| i)
    }

    pub(super) fn focus_monitor(&mut self, monitor: usize) {
        if let Some(ws) = self.monitors.get(monitor).and_then(|m| m.active) {
            self.focused = monitor;
            self.current = ws;
        }
    }

    pub(super) fn cross_to(&mut self, side: Side) {
        if let Some(monitor) = self.neighbour_monitor(side) {
            self.focus_monitor(monitor);
        }
    }

    pub(super) fn focus_column(&mut self, to: Horizontal) {
        let ws = self.strip_mut();
        match step(ws.focus, ws.columns.len(), to == Horizontal::Right) {
            Some(next) => {
                ws.focus = next;
                ws.view.follow();
            }
            None => self.cross_to(to.into()),
        }
    }

    pub(super) fn focus_window(&mut self, to: Vertical) {
        let ws = self.strip_mut();
        let column = ws.columns.get_mut(ws.focus);
        let next = column.and_then(|c| {
            c.focus = step(c.focus, c.windows.len(), to == Vertical::Down)?;
            Some(())
        });
        match next {
            Some(()) => ws.view.follow(),
            None => self.cross_to(to.into()),
        }
    }
}
