//! Connected monitors: identity, geometry, which workspaces each one hosts and
//! which it shows. Hosting is derived from the workspaces' homes, so it can't
//! disagree with them.

use crate::geom::Rect;
use crate::model::{Layout, WorkspaceId};
use crate::strip::Screen;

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

/// Names a connected monitor: the identity, and the connector to tell apart
/// monitors that share it. For any other monitor the connector is not looked
/// at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorName {
    pub id: MonitorId,
    pub connector: String,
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

impl MonitorInfo {
    pub fn name(&self) -> MonitorName {
        MonitorName {
            id: self.id.clone(),
            connector: self.connector.clone(),
        }
    }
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
    /// The last workspace belonging to it that it showed.
    pub own: Option<WorkspaceId>,
    /// What it showed when last updated, to see a switch.
    pub showing: Option<WorkspaceId>,
    pub switch: Option<crate::motion::Switch>,
}

impl Monitor {
    /// Whether it draws this workspace's windows as they should be: the one
    /// it shows, or one fingers are dragging into sight.
    pub fn shows(&self, ws: WorkspaceId) -> bool {
        let dragged = |s: crate::motion::Switch| s.spring.is_none() && s.from == Some(ws);
        self.active == Some(ws) || self.switch.is_some_and(dragged)
    }
}

impl Layout {
    fn sharing<'a>(&'a self, id: &'a MonitorId) -> impl Iterator<Item = (usize, &'a str)> {
        let monitors = self.monitors.iter().enumerate();
        monitors
            .filter(move |(_, m)| &m.info.id == id)
            .map(|(i, m)| (i, m.info.connector.as_str()))
    }

    fn exact(&self, id: &MonitorId, connector: &str) -> Option<usize> {
        self.sharing(id).find(|m| m.1 == connector).map(|m| m.0)
    }

    /// The monitor of that identity. Among several, the one on the `tie`
    /// connector, else the one plugged in first.
    fn preferred(&self, id: &MonitorId, tie: Option<&str>) -> Option<usize> {
        let tied = tie.and_then(|connector| self.exact(id, connector));
        tied.or_else(|| self.sharing(id).next().map(|m| m.0))
    }

    pub(crate) fn monitor_index(&self, id: &MonitorId) -> Option<usize> {
        self.preferred(id, None)
    }

    /// The one monitor a name means; `None` if that's ambiguous or missing.
    pub(crate) fn monitor_named(&self, name: &MonitorName) -> Option<usize> {
        let mut same = self.sharing(&name.id);
        match (same.next(), same.next()) {
            (Some(only), None) => Some(only.0),
            _ => self.exact(&name.id, &name.connector),
        }
    }

    fn primary_index(&self) -> Option<usize> {
        let primary = self.config.primary.as_ref();
        primary
            .and_then(|id| self.preferred(id, self.config.primary_on.as_deref()))
            .or_else(|| (!self.monitors.is_empty()).then_some(0))
    }

    /// Whether the config gives workspaces to a monitor of this identity.
    fn declared(&self, id: &MonitorId) -> bool {
        let mut all = self.config.workspaces.iter();
        all.any(|w| w.monitor.as_ref() == Some(id))
    }

    /// The monitor that has the workspaces of `home` while that is missing:
    /// one the config does not know, which would have none. The first of the
    /// config's that is missing has the first of those stand in for it, the
    /// primary before the others. By the config's homes, not by who hosts
    /// what now: a workspace moved to such a monitor would else send the ones
    /// it has away.
    fn stand_in(&self, home: &MonitorId) -> Option<usize> {
        let strange = |&i: &usize| !self.declared(&self.monitors[i].info.id);
        let all = 0..self.monitors.len();
        let first = self.primary_index().filter(strange);
        let others = all.filter(strange).filter(|&i| Some(i) != first);
        let mut strangers = first.into_iter().chain(others).peekable();
        strangers.peek()?;
        let homes = || {
            let all = self.config.workspaces.iter();
            all.filter_map(|w| w.monitor.as_ref())
        };
        let anew = |&(at, id): &(usize, &MonitorId)| !homes().take(at).any(|h| h == id);
        let mut missing = homes()
            .enumerate()
            .filter(anew)
            .filter(|(_, id)| self.sharing(id).next().is_none());
        strangers.nth(missing.position(|(_, id)| id == home)?)
    }

    /// The monitor a workspace lives on now: its home, while that is missing
    /// the one standing in for it, or else the primary. `None` only with no
    /// monitor connected.
    pub(crate) fn host_index(&self, ws: WorkspaceId) -> Option<usize> {
        let strip = self.workspaces.get(ws.0)?;
        let home = strip.home.as_ref();
        home.and_then(|id| {
            let there = self.preferred(id, strip.tie.as_deref());
            there.or_else(|| self.stand_in(id))
        })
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

    /// Whether a workspace belongs to this monitor rather than being a guest.
    fn is_own(&self, monitor: usize, ws: WorkspaceId) -> bool {
        let home = self.workspaces[ws.0].home.as_ref();
        home.is_none_or(|id| id == &self.monitors[monitor].info.id)
    }

    /// The workspace a monitor should show when its current one left it: the
    /// last of its own that it showed, now or before it was unplugged.
    fn fallback_active(&self, monitor: usize) -> Option<WorkspaceId> {
        let m = &self.monitors[monitor];
        let hosted = || {
            (0..self.workspaces.len())
                .map(WorkspaceId)
                .filter(move |&ws| self.host_index(ws) == Some(monitor))
        };
        [m.own, self.showed(monitor)]
            .into_iter()
            .flatten()
            .find(|&ws| hosted().any(|h| h == ws))
            .or_else(|| hosted().find(|&ws| self.is_own(monitor, ws)))
            .or_else(|| hosted().next())
    }

    /// What the monitor showed when it was last unplugged.
    pub(crate) fn showed(&self, monitor: usize) -> Option<WorkspaceId> {
        let name = self.monitors[monitor].info.name();
        let exact = self.remembered.iter().find(|r| r.0 == name);
        let alike = || self.remembered.iter().find(|r| r.0.id == name.id);
        exact.or_else(alike).map(|r| r.1)
    }

    /// Restores what must hold after monitors or homes changed: every monitor
    /// shows a workspace it hosts, and focus is on a monitor that shows one.
    pub(crate) fn settle_monitors(&mut self) {
        for i in 0..self.monitors.len() {
            let active = self.monitors[i].active;
            if active.is_none_or(|ws| self.host_index(ws) != Some(i)) {
                self.monitors[i].active = match self.config.free_workspaces {
                    true => self.take_free(i),
                    false => self.fallback_active(i),
                };
            }
            if let Some(ws) = self.monitors[i].active.filter(|&ws| self.is_own(i, ws)) {
                self.monitors[i].own = Some(ws);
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
        self.lead_free();
    }

    /// Before a second monitor of an identity arrives, the workspaces of that
    /// identity are tied to the one that has them, so the newcomer takes none.
    fn tie_to_present(&mut self, id: &MonitorId) {
        let Some(present) = self.monitor_index(id) else {
            return;
        };
        let connector = &self.monitors[present].info.connector;
        for ws in &mut self.workspaces {
            if ws.home.as_ref() == Some(id) && ws.tie.is_none() {
                ws.tie = Some(connector.clone());
            }
        }
    }

    /// Plugs a monitor in, or updates the geometry of a connected one. When
    /// the focused workspace goes home to it, focus goes along.
    pub(crate) fn connect(&mut self, info: MonitorInfo) {
        if let Some(i) = self.exact(&info.id, &info.connector) {
            self.monitors[i].info = info;
            return;
        }
        self.tie_to_present(&info.id);
        let key = MonitorKey(self.next_key);
        self.next_key = self.next_key.wrapping_add(1);
        self.monitors.push(Monitor {
            key,
            info,
            active: None,
            own: None,
            showing: None,
            switch: None,
        });
        let new = self.monitors.len() - 1;
        if self.host_index(self.current) == Some(new) {
            self.monitors[new].active = Some(self.current);
            self.focused = new;
        }
    }

    pub(crate) fn disconnect(&mut self, name: &MonitorName) {
        let Some(i) = self.monitor_named(name) else {
            return;
        };
        let focused = self.monitors.get(self.focused).map(|m| m.key);
        let gone = self.monitors.remove(i);
        if let Some(ws) = gone.own.or(gone.active) {
            let name = gone.info.name();
            self.remembered.retain(|r| r.0 != name);
            self.remembered.push((name, ws));
        }
        // An index past the end makes `settle_monitors` choose the primary.
        self.focused = self
            .monitors
            .iter()
            .position(|m| Some(m.key) == focused)
            .unwrap_or(usize::MAX);
    }
}
