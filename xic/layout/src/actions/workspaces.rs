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

    pub(super) fn overview_focus(&mut self, to: Vertical) {
        let strip = &mut self.workspaces[self.current.0];
        let at_end = strip.float_focus.is_some()
            || strip.focused_column().is_none_or(|column| {
                step(column.focus, column.windows.len(), to == Vertical::Down).is_none()
            });
        if !at_end {
            return self.focus_window(to);
        }
        if let Some(next) = self.workspace_beside(to) {
            self.focus_workspace(next);
        }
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
