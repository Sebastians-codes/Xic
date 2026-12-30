//! Workspaces that belong to no monitor (`Config::free_workspaces`): one with
//! nothing on it, that no monitor shows, is free and opens on the monitor
//! with the focus; any other stays where it is. A free one's home goes along
//! with the focus, so whatever asks which monitor hosts a workspace need know
//! nothing of this.

use crate::model::{Layout, WorkspaceId};

impl Layout {
    /// Whether this workspace belongs to no monitor now, and opens on the one
    /// with the focus.
    pub fn is_free(&self, ws: WorkspaceId) -> bool {
        self.config.free_workspaces && !self.is_open(ws)
    }

    /// Whether a monitor shows it or a window is on it, also one out of sight
    /// that comes back to it.
    fn is_open(&self, ws: WorkspaceId) -> bool {
        ws == self.current
            || self.monitors.iter().any(|m| m.active == Some(ws))
            || self.occupied(ws)
            || self.minimized.iter().any(|m| m.workspace == ws)
    }

    fn all(&self) -> impl Iterator<Item = WorkspaceId> + use<> {
        (0..self.workspaces.len()).map(WorkspaceId)
    }

    /// Makes `monitor` a workspace's home, tied to its connector.
    fn settle_on(&mut self, ws: WorkspaceId, monitor: usize) {
        let info = &self.monitors[monitor].info;
        let strip = &mut self.workspaces[ws.0];
        // Asked first: this is gone through after every action.
        if strip.home.as_ref() != Some(&info.id) || strip.tie.as_ref() != Some(&info.connector) {
            strip.home = Some(info.id.clone());
            strip.tie = Some(info.connector.clone());
        }
    }

    /// What a monitor shows whose workspace has left it: one of its own with
    /// windows, the last it showed before the others, or else the first that
    /// is free, which is its own from now on.
    pub(crate) fn take_free(&mut self, monitor: usize) -> Option<WorkspaceId> {
        let its = |&ws: &WorkspaceId| self.occupied(ws) && self.host_index(ws) == Some(monitor);
        let last = [self.monitors[monitor].own, self.showed(monitor)];
        let last = last.into_iter().flatten().find(its);
        if let Some(ws) = last.or_else(|| self.all().find(its)) {
            return Some(ws);
        }
        let free = self.all().find(|&ws| !self.is_open(ws))?;
        self.settle_on(free, monitor);
        Some(free)
    }

    /// Once each monitor shows a workspace: those that are free go along with
    /// the focus, and a shown one that never had a home gets one.
    pub(crate) fn lead_free(&mut self) {
        if !self.config.free_workspaces || self.monitors.is_empty() {
            return;
        }
        for ws in self.all() {
            if !self.is_open(ws) {
                self.settle_on(ws, self.focused);
            } else if self.workspaces[ws.0].home.is_none()
                && let Some(host) = self.host_index(ws)
            {
                self.settle_on(ws, host);
            }
        }
    }

    /// The setting was changed.
    pub(crate) fn turn_free(&mut self, on: bool) {
        if std::mem::replace(&mut self.config.free_workspaces, on) == on {
            return;
        }
        if on {
            self.free_all();
        } else {
            for (strip, declared) in self.workspaces.iter_mut().zip(&self.config.workspaces) {
                (strip.home, strip.tie) = (declared.monitor.clone(), None);
            }
            // The one in use stays in sight.
            self.focus_workspace(self.current);
        }
    }

    /// What is open stays where it is.
    fn free_all(&mut self) {
        for ws in self.all() {
            let host = self.host_index(ws).filter(|_| self.is_open(ws));
            match host {
                Some(host) => self.settle_on(ws, host),
                None => (self.workspaces[ws.0].home, self.workspaces[ws.0].tie) = (None, None),
            }
        }
    }

    /// Nothing was opened yet: an empty workspace shown away from the focus is
    /// only the first of those that monitor had, and makes way for the first
    /// that is free.
    pub(crate) fn start_free(&mut self) {
        if !self.config.free_workspaces {
            return;
        }
        for at in 0..self.monitors.len() {
            let empty = |ws| ws != self.current && !self.occupied(ws);
            if self.monitors[at].active.is_some_and(empty) {
                self.monitors[at].active = None;
            }
        }
        for at in 0..self.monitors.len() {
            if self.monitors[at].active.is_none() {
                let shown = self.take_free(at);
                let monitor = &mut self.monitors[at];
                // Nothing to see slides past nothing.
                (monitor.active, monitor.showing) = (shown, shown);
            }
        }
    }
}
