//! Rearranging: columns along the strip and across monitors, windows within
//! and between columns.

use super::focus::step;
use super::{Horizontal, Vertical};
use crate::column::Column;
use crate::model::Layout;

impl Layout {
    pub(super) fn move_column(&mut self, to: Horizontal, cross: bool) {
        let ws = self.strip_mut();
        match step(ws.focus, ws.columns.len(), to == Horizontal::Right) {
            Some(next) => {
                ws.columns.swap(ws.focus, next);
                ws.focus = next;
                ws.view.follow();
            }
            None if cross => self.move_column_across(to),
            None => {}
        }
    }

    /// The focused window alone: out of a stack it becomes a column of its own
    /// on that side; one that is its whole column moves as that does.
    pub(super) fn move_aside(&mut self, to: Horizontal) {
        match self.strip_mut().focused_column().map(|c| c.windows.len()) {
            Some(2..) => self.expel(to),
            _ => self.move_column(to, true),
        }
    }

    /// The column enters the neighbouring monitor from the side it came from.
    fn move_column_across(&mut self, to: Horizontal) {
        let Some(monitor) = self.neighbour_monitor(to.into()) else {
            return;
        };
        let Some(target) = self.monitors[monitor].active else {
            return;
        };
        let Some(column) = self.strip_mut().take_focused() else {
            return;
        };
        let ws = &mut self.workspaces[target.0];
        let at = match to {
            Horizontal::Right => 0,
            Horizontal::Left => ws.columns.len(),
        };
        ws.insert(at, column);
        self.focus_monitor(monitor);
    }

    pub(super) fn move_window(&mut self, to: Vertical) {
        let ws = self.strip_mut();
        if let Some(column) = ws.columns.get_mut(ws.focus)
            && let Some(next) = step(column.focus, column.windows.len(), to == Vertical::Down)
        {
            column.windows.swap(column.focus, next);
            column.focus = next;
            ws.view.follow();
            return;
        }
        self.move_window_on(to);
    }

    /// The focused window leaves the end of its column for the next workspace,
    /// and the focus with it. Alone in its column it goes as that is, out of a
    /// stack as a column of the usual width.
    fn move_window_on(&mut self, to: Vertical) {
        let Some(target) = self.workspace_on(to) else {
            return;
        };
        let strip = self.strip_mut();
        let Some(column) = strip.columns.get_mut(strip.focus) else {
            return;
        };
        let column = if column.windows.len() == 1 {
            strip.take(strip.focus)
        } else {
            let window = column.windows[column.focus];
            column.remove(column.focus);
            strip.view.follow();
            Column::new(window)
        };
        self.workspaces[target.0].insert_after_focus(column);
        self.focus_workspace(target);
    }

    pub(super) fn consume_or_expel(&mut self, to: Horizontal) {
        match self.strip_mut().focused_column().map(|c| c.windows.len()) {
            Some(1) => self.consume(to),
            Some(_) => self.expel(to),
            None => {}
        }
    }

    /// The lone focused window goes to the bottom of the neighbouring column.
    fn consume(&mut self, to: Horizontal) {
        let ws = self.strip_mut();
        let right = to == Horizontal::Right;
        let Some(neighbour) = step(ws.focus, ws.columns.len(), right) else {
            return;
        };
        // Removing the column shifts a right neighbour into its place.
        let target = neighbour - usize::from(right);
        let Some(mut source) = ws.take_focused() else {
            return;
        };
        let column = &mut ws.columns[target];
        column.windows.append(&mut source.windows);
        column.focus = column.windows.len() - 1;
        column.fullscreen = false;
        ws.focus = target;
    }

    fn expel(&mut self, to: Horizontal) {
        let ws = self.strip_mut();
        let column = &mut ws.columns[ws.focus];
        let Some(window) = column.focused() else {
            return;
        };
        column.remove(column.focus);
        let at = ws.focus + usize::from(to == Horizontal::Right);
        ws.insert(at, Column::new(window));
    }
}
