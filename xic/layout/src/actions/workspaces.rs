//! Switching workspaces and moving things between them and between monitors.

use std::time::Duration;

use super::Vertical;
use super::focus::step;
use crate::model::{Layout, WorkspaceId};
use crate::monitor::MonitorName;

impl Layout {
    /// Shows a workspace on the monitor that hosts it and focuses that monitor.
    pub(super) fn focus_workspace(&mut self, ws: WorkspaceId) {
        if self.workspace(ws).is_none() {
            return;
        }
        self.current = ws;
        if let Some(host) = self.host_index(ws) {
            self.monitors[host].active = Some(ws);
            self.focused = host;
        }
    }

    /// The column goes right of the target's focused one; focus stays here.
    pub(super) fn move_column_to_workspace(&mut self, ws: WorkspaceId) {
        if ws == self.current || self.workspace(ws).is_none() {
            return;
        }
        if let Some(column) = self.strip_mut().take_focused() {
            self.workspaces[ws.0].insert_after_focus(column);
        }
    }

    /// Re-homes a workspace on a connected monitor. Focus goes along when it
    /// was the focused workspace.
    pub(super) fn move_workspace(&mut self, ws: WorkspaceId, to: &MonitorName) {
        let Some(monitor) = self.monitor_named(to) else {
            return;
        };
        if self.workspace(ws).is_none() {
            return;
        }
        let focused = ws == self.current;
        let strip = &mut self.workspaces[ws.0];
        strip.home = Some(to.id.clone());
        strip.tie = Some(to.connector.clone());
        if focused {
            self.focus_workspace(ws);
        } else if self.monitors[monitor].active.is_none() {
            self.monitors[monitor].active = Some(ws);
        }
    }

    pub(super) fn wheel_workspace(&mut self, to: Vertical, now: Duration) {
        let last = &mut self.wheel[to as usize];
        let cooldown = self.config.wheel_cooldown;
        if last.is_some_and(|t| now.saturating_sub(t) < cooldown) {
            return;
        }
        *last = Some(now);
        if let Some(next) = self.workspace_beside(to) {
            self.focus_workspace(next);
        }
    }

    /// Focuses the window above or below: in the column or among the floats,
    /// and from the last of them the workspace beside this one. False past
    /// the monitor's last.
    pub(super) fn focus_along(&mut self, to: Vertical) -> bool {
        let strip = &mut self.workspaces[self.current.0];
        if let Some(float) = strip.float_focus {
            let way = match to {
                Vertical::Up => (0, -1),
                Vertical::Down => (0, 1),
            };
            if self.focus_float_toward(float, way) {
                return true;
            }
        } else if let Some(column) = strip.columns.get_mut(strip.focus)
            && let Some(next) = step(column.focus, column.windows.len(), to == Vertical::Down)
        {
            column.focus = next;
            strip.view.follow();
            return true;
        }
        let beside = self.workspace_beside(to);
        if let Some(next) = beside {
            self.focus_workspace(next);
        }
        beside.is_some()
    }

    /// Where a window goes on to from this workspace: the one beside it, or
    /// past the monitor's last, what the monitor that way shows.
    pub(super) fn workspace_on(&self, to: Vertical) -> Option<WorkspaceId> {
        let across = || self.monitors[self.neighbour_monitor(to.into())?].active;
        self.workspace_beside(to).or_else(across)
    }

    /// The previous or next workspace on the focused monitor; no wrapping.
    fn workspace_beside(&self, to: Vertical) -> Option<WorkspaceId> {
        self.monitors.get(self.focused)?;
        self.beside(self.focused, self.current, to)
    }

    /// The one before or after `ws` among those `monitor` hosts.
    pub(crate) fn beside(
        &self,
        monitor: usize,
        ws: WorkspaceId,
        to: Vertical,
    ) -> Option<WorkspaceId> {
        let mut at = ws.0;
        while let Some(next) = step(at, self.workspaces.len(), to == Vertical::Down) {
            if self.host_index(WorkspaceId(next)) == Some(monitor) {
                return Some(WorkspaceId(next));
            }
            at = next;
        }
        None
    }
}
