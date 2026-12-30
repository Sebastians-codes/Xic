//! The whole layout state and the questions the shell asks it.

use crate::actions::{Carried, Dragged, Fill, Minimized};
use std::time::Duration;

use crate::config::Config;
use crate::handle::{Handle, Slots};
use crate::monitor::{Monitor, MonitorId, MonitorInfo, MonitorKey, MonitorName};
use crate::workspace::Workspace;

pub type WindowId = Handle<Window>;

/// An index into the configured workspaces, which never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceId(pub usize);

/// What was last told to the shell about a window, to report only changes.
#[derive(Debug, Default)]
pub struct Window {
    pub(crate) reported: crate::effects::Reported,
    pub(crate) slide: crate::motion::Slide,
    pub(crate) limits: crate::floating::Limits,
    /// Where it floats, or floated last.
    pub(crate) spot: Option<crate::floating::Spot>,
    /// As a float put against an edge of the screen: what it takes of it,
    /// rather than its spot.
    pub(crate) fill: Option<Fill>,
    /// Where in the strip it was lifted from.
    pub(crate) home: Option<crate::floating::Home>,
    /// It was floating before it went fullscreen.
    pub(crate) from_float: bool,
    /// The window it was opened for, which gets the focus back.
    pub(crate) parent: Option<WindowId>,
    /// It is of the scratchpad, hidden or in sight.
    pub(crate) scratched: bool,
    /// The place it was opened with, had before xic was started anew.
    pub(crate) seat: Option<crate::seat::Seat>,
}

pub struct Layout {
    pub(crate) config: Config,
    pub(crate) windows: Slots<Window>,
    /// One per configured workspace, same order.
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) monitors: Vec<Monitor>,
    /// The windows the scratchpad hides, the next to be shown first.
    pub(crate) scratch: Vec<WindowId>,
    pub(crate) minimized: Vec<Minimized>,
    /// Index of the monitor with keyboard focus.
    pub(crate) focused: usize,
    /// The focused workspace; still meaningful with no monitor connected.
    pub(crate) current: WorkspaceId,
    /// What each unplugged monitor was showing.
    pub(crate) remembered: Vec<(MonitorName, WorkspaceId)>,
    /// When the wheel last stepped, up and down.
    pub(crate) wheel: [Option<Duration>; 2],
    pub(crate) reported_focus: Option<(WindowId, Option<MonitorKey>)>,
    pub(crate) next_key: u32,
    /// What fingers hold.
    pub(crate) hold: Option<crate::gesture::Hold>,
    /// Where a column's row heights are written while the pointer drags
    /// them, kept so that a drag allocates nothing.
    pub(crate) spare: Vec<(WindowId, f64)>,
    /// The tile the pointer has lifted out of its strip.
    pub(crate) carried: Option<Carried>,
    /// The float the pointer is moving.
    pub(crate) dragged: Option<Dragged>,
    pub(crate) overview: Option<crate::overview::Overview>,
}

impl Window {
    /// A float gets a place of its own.
    pub(crate) fn put(&mut self, spot: crate::floating::Spot) {
        (self.spot, self.fill) = (Some(spot), None);
    }
}

impl Layout {
    /// `config.workspaces` must not be empty.
    pub fn new(mut config: Config) -> Self {
        if config.workspaces.is_empty() {
            config.workspaces.push(crate::config::WorkspaceDecl {
                name: "1".into(),
                monitor: None,
            });
        }
        let workspaces = config
            .workspaces
            .iter()
            .map(|d| {
                let home = d.monitor.clone().filter(|_| !config.free_workspaces);
                Workspace::new(d.name.clone(), home)
            })
            .collect();
        Layout {
            config,
            windows: Slots::default(),
            workspaces,
            monitors: Vec::new(),
            scratch: Vec::new(),
            minimized: Vec::new(),
            focused: 0,
            current: WorkspaceId(0),
            remembered: Vec::new(),
            wheel: [None; 2],
            hold: None,
            reported_focus: None,
            next_key: 0,
            spare: Vec::new(),
            carried: None,
            dragged: None,
            overview: None,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    pub fn workspace(&self, id: WorkspaceId) -> Option<&Workspace> {
        self.workspaces.get(id.0)
    }

    pub fn workspace_by_name(&self, name: &str) -> Option<WorkspaceId> {
        let found = self.workspaces.iter().position(|w| w.name == name);
        found.map(WorkspaceId)
    }

    /// The workspace that has keyboard focus and receives new windows.
    pub fn current_workspace(&self) -> WorkspaceId {
        self.current
    }

    /// The window with keyboard focus.
    pub fn focus(&self) -> Option<WindowId> {
        self.monitors.get(self.focused)?;
        self.workspace(self.current)?.focused_window()
    }

    pub fn focused_monitor(&self) -> Option<&MonitorId> {
        self.monitors.get(self.focused).map(|m| &m.info.id)
    }

    pub fn active_workspace(&self, monitor: &MonitorId) -> Option<WorkspaceId> {
        self.monitors[self.monitor_index(monitor)?].active
    }

    /// The monitor a workspace lives on now.
    pub fn workspace_monitor(&self, ws: WorkspaceId) -> Option<&MonitorId> {
        Some(&self.monitors[self.host_index(ws)?].info.id)
    }

    /// The workspace the monitor of this name shows; unlike
    /// [`active_workspace`](Self::active_workspace) it tells alike ones apart.
    pub fn shown_on(&self, monitor: &MonitorName) -> Option<WorkspaceId> {
        self.monitors[self.monitor_named(monitor)?].active
    }

    /// The connected monitor an effect or a placement names.
    pub fn monitor_info(&self, key: MonitorKey) -> Option<&MonitorInfo> {
        let found = self.monitors.iter().find(|m| m.key == key);
        found.map(|m| &m.info)
    }

    /// The monitor with keyboard focus.
    pub fn focused_info(&self) -> Option<&MonitorInfo> {
        self.monitors.get(self.focused).map(|m| &m.info)
    }

    /// The monitor a workspace lives on now.
    pub fn host_info(&self, ws: WorkspaceId) -> Option<&MonitorInfo> {
        Some(&self.monitors[self.host_index(ws)?].info)
    }

    /// The workspaces some monitor shows, in their order among monitors.
    pub fn shown(&self) -> impl Iterator<Item = WorkspaceId> {
        self.monitors.iter().filter_map(|m| m.active)
    }

    pub fn monitor_key(&self, monitor: &MonitorId) -> Option<MonitorKey> {
        Some(self.monitors[self.monitor_index(monitor)?].key)
    }

    pub fn contains(&self, window: WindowId) -> bool {
        self.windows.get(window).is_some()
    }

    pub fn workspace_of(&self, window: WindowId) -> Option<WorkspaceId> {
        let holds = |w: &Workspace| {
            w.floating.contains(&window) || w.columns.iter().any(|c| c.windows.contains(&window))
        };
        self.workspaces.iter().position(holds).map(WorkspaceId)
    }
}
