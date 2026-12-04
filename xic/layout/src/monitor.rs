//! Connected monitors: identity, geometry, which workspaces each one hosts and
//! which it shows. Hosting is derived from the workspaces' homes, so it can't
//! disagree with them.

use crate::geom::Rect;
use crate::model::{Layout, WorkspaceId};
use crate::view::Screen;

/// A monitor's identity. Never the connector name, which renumbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorId {
    pub make: String,
    pub model: String,
    pub serial: String,
}

impl MonitorId {
    pub fn new(make: &str, model: &str, serial: &str) -> Self {
        MonitorId {
            make: make.into(),
            model: model.into(),
            serial: serial.into(),
        }
    }
}

impl std::fmt::Display for MonitorId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {}", self.make, self.model, self.serial)
    }
}

/// What the backend reports about a monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub connector: String,
    pub rect: Rect,
    /// `rect` minus what bars reserve.
    pub work: Rect,
}

/// Names one connection of a monitor in effects; new on every plug.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorKey(pub(crate) u32);

#[derive(Debug, Clone)]
pub(crate) struct Monitor {
    pub key: MonitorKey,
    pub info: MonitorInfo,
    /// The workspace it shows; `None` only while it hosts none.
    pub active: Option<WorkspaceId>,
}

impl Layout {
    pub(crate) fn monitor_index(&self, id: &MonitorId) -> Option<usize> {
        self.monitors.iter().position(|m| &m.info.id == id)
    }

    fn primary_index(&self) -> Option<usize> {
        let primary = self.config.primary.as_ref();
        primary
            .and_then(|id| self.monitor_index(id))
            .or_else(|| (!self.monitors.is_empty()).then_some(0))
    }

    /// The monitor a workspace lives on now: its home, or the primary while
    /// that is missing. `None` only with no monitor connected.
    pub(crate) fn host_index(&self, ws: WorkspaceId) -> Option<usize> {
        let home = self.workspaces.get(ws.0)?.home.as_ref();
        home.and_then(|id| self.monitor_index(id))
            .or_else(|| self.primary_index())
    }

    pub(crate) fn screen(&self, monitor: usize) -> Screen<'_> {
        let info = &self.monitors[monitor].info;
        Screen {
            config: &self.config,
            monitor: info.rect,
            work: info.work,
        }
    }

    pub(crate) fn screen_of(&self, ws: WorkspaceId) -> Option<Screen<'_>> {
        Some(self.screen(self.host_index(ws)?))
    }

    /// The workspace a monitor should show when its current one left it.
    fn fallback_active(&self, monitor: usize) -> Option<WorkspaceId> {
        let id = &self.monitors[monitor].info.id;
        let hosted = || {
            (0..self.workspaces.len())
                .map(WorkspaceId)
                .filter(move |&ws| self.host_index(ws) == Some(monitor))
        };
        let remembered = self.remembered.iter().find(|(m, _)| m == id);
        remembered
            .map(|&(_, ws)| ws)
            .filter(|&ws| hosted().any(|h| h == ws))
            .or_else(|| hosted().find(|ws| self.workspaces[ws.0].home.as_ref() == Some(id)))
            .or_else(|| hosted().next())
    }

    /// Restores what must hold after monitors or homes changed: every monitor
    /// shows a workspace it hosts, and focus is on a monitor that shows one.
    pub(crate) fn settle_monitors(&mut self) {
        for i in 0..self.monitors.len() {
            let active = self.monitors[i].active;
            if active.is_none_or(|ws| self.host_index(ws) != Some(i)) {
                self.monitors[i].active = self.fallback_active(i);
            }
        }
        let shows = |m: Option<&Monitor>| m.is_some_and(|m| m.active.is_some());
        if !shows(self.monitors.get(self.focused)) {
            let primary = self
                .primary_index()
                .filter(|&i| shows(self.monitors.get(i)));
            let any = || self.monitors.iter().position(|m| m.active.is_some());
            self.focused = primary.or_else(any).unwrap_or(0);
        }
        if let Some(ws) = self.monitors.get(self.focused).and_then(|m| m.active) {
            self.current = ws;
        }
    }

    /// Plugs a monitor in, or updates the geometry of a connected one.
    pub(crate) fn connect(&mut self, info: MonitorInfo) {
        if let Some(i) = self.monitor_index(&info.id) {
            self.monitors[i].info = info;
            return;
        }
        let first = self.monitors.is_empty();
        let key = MonitorKey(self.next_key);
        self.next_key = self.next_key.wrapping_add(1);
        self.monitors.push(Monitor {
            key,
            info,
            active: None,
        });
        if first {
            // Keep showing what was current while no monitor was connected.
            self.focused = 0;
            let current = self.current;
            if self.host_index(current) == Some(0) {
                self.monitors[0].active = Some(current);
            }
        }
    }

    pub(crate) fn disconnect(&mut self, id: &MonitorId) {
        let Some(i) = self.monitor_index(id) else {
            return;
        };
        let focused = self.monitors.get(self.focused).map(|m| m.key);
        let gone = self.monitors.remove(i);
        if let Some(ws) = gone.active {
            self.remembered.retain(|(m, _)| m != id);
            self.remembered.push((gone.info.id, ws));
        }
        // An index past the end makes `settle_monitors` choose the primary.
        self.focused = self
            .monitors
            .iter()
            .position(|m| Some(m.key) == focused)
            .unwrap_or(usize::MAX);
    }
}
