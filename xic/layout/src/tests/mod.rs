//! The M2 layout tests (LAYOUT-TESTS.md) and their shared fixture: monitor A
//! (the laptop panel) with B (the ASUS) to its right, workspaces 1-10.

mod autofull;
mod carry;
mod centred;
mod drag;
mod effects;
mod floating;
mod focus;
mod frame;
mod free;
mod fullscreen;
mod gesture;
mod invariants;
mod minimize;
mod monitors;
mod motion;
mod movement;
mod opening;
mod overview;
mod overview_room;
mod pin;
mod placement;
mod random;
mod scratch;
mod seat;
mod snap;
mod snapshot;
mod turn;
mod view;
mod widths;
mod workspaces;

use std::time::Duration;

use crate::*;

pub(crate) const BAR: i32 = 32;

pub(crate) fn id_a() -> MonitorId {
    MonitorId::new("AU Optronics", "0xC1A5", "0x0000C1A5")
}

pub(crate) fn id_b() -> MonitorId {
    MonitorId::new("Ancor Communications Inc", "ASUS VG278HV", "F9LMTF146155")
}

pub(crate) fn monitor(id: MonitorId, connector: &str, rect: Rect) -> MonitorInfo {
    let work = Rect::new(rect.loc.x, rect.loc.y + BAR, rect.size.w, rect.size.h - BAR);
    MonitorInfo {
        id,
        connector: connector.into(),
        rect,
        work,
    }
}

pub(crate) fn name_a() -> MonitorName {
    monitor_a().name()
}

pub(crate) fn name_b() -> MonitorName {
    monitor_b().name()
}

pub(crate) fn monitor_a() -> MonitorInfo {
    monitor(id_a(), "eDP-2", Rect::new(0, 0, 2560, 1600))
}

pub(crate) fn monitor_b() -> MonitorInfo {
    monitor(id_b(), "HDMI-A-1", Rect::new(2560, 0, 1920, 1080))
}

/// Workspaces "1".."10", the first `on_a` of them on A, the rest on B.
pub(crate) fn config(on_a: usize) -> Config {
    let decl = |n: usize| WorkspaceDecl {
        name: n.to_string(),
        monitor: Some(if n <= on_a { id_a() } else { id_b() }),
    };
    Config {
        workspaces: (1..=10).map(decl).collect(),
        primary: Some(id_a()),
        ..Config::default()
    }
}

/// The workspace named `n`.
pub(crate) fn ws(n: usize) -> WorkspaceId {
    WorkspaceId(n - 1)
}

/// A layout that has its invariants checked after every action.
pub(crate) struct Desk {
    pub layout: Layout,
    /// What the last action reported.
    pub effects: Vec<Effect>,
    pub now: Duration,
}

impl Desk {
    pub fn unplugged(config: Config) -> Self {
        Desk {
            layout: Layout::new(config),
            effects: Vec::new(),
            now: Duration::ZERO,
        }
    }

    pub fn with(config: Config) -> Self {
        let mut desk = Desk::unplugged(config);
        desk.act(Action::ConnectMonitor(monitor_a()));
        desk.act(Action::ConnectMonitor(monitor_b()));
        desk
    }

    pub fn new() -> Self {
        Desk::with(config(5))
    }

    /// Applies the action and lets any animation finish; `effects` keeps what
    /// the action itself reported.
    pub fn act(&mut self, action: Action) -> &[Effect] {
        self.act_moving(action);
        let effects = std::mem::take(&mut self.effects);
        self.tick(Duration::from_secs(5));
        assert!(!self.layout.animating(), "{}", self.layout.dump());
        self.effects = effects;
        &self.effects
    }

    /// Applies the action at the current time, leaving animations running.
    pub fn act_moving(&mut self, action: Action) -> &[Effect] {
        self.effects.clear();
        self.layout
            .apply(action.clone(), self.now, &mut self.effects);
        if let Err(violation) = self.layout.check() {
            panic!("after {action:?}: {violation:?}\n{}", self.layout.dump());
        }
        &self.effects
    }

    pub fn tick(&mut self, after: Duration) -> &[Effect] {
        self.now += after;
        self.act_moving(Action::Tick)
    }

    pub fn open(&mut self) -> WindowId {
        let opened = self.act(Action::OpenWindow).iter().find_map(|e| match e {
            Effect::Opened(w) => Some(*w),
            _ => None,
        });
        opened.expect("OpenWindow reports the new window")
    }

    /// Opens `N` windows, each right of the one before.
    pub fn open_n<const N: usize>(&mut self) -> [WindowId; N] {
        std::array::from_fn(|_| self.open())
    }

    pub fn go(&mut self, n: usize) {
        self.act(Action::FocusWorkspace(ws(n)));
    }

    pub fn left(&mut self) {
        self.act(Action::FocusColumn(Horizontal::Left));
    }

    pub fn right(&mut self) {
        self.act(Action::FocusColumn(Horizontal::Right));
    }

    pub fn focus(&self) -> Option<WindowId> {
        self.layout.focus()
    }

    /// The strip of workspace `n` as window ids per column.
    pub fn strip(&self, n: usize) -> Vec<Vec<WindowId>> {
        let columns = self.layout.workspace(ws(n)).unwrap().columns();
        columns.iter().map(|c| c.windows().to_vec()).collect()
    }

    pub fn view(&self, n: usize) -> i32 {
        self.layout.workspace(ws(n)).unwrap().view()
    }

    pub fn offset(&self, n: usize) -> i32 {
        self.layout.workspace(ws(n)).unwrap().offset()
    }

    pub fn rect(&self, window: WindowId) -> Rect {
        self.layout.placement(window).expect("placed").rect
    }

    pub fn width(&self, window: WindowId) -> i32 {
        self.rect(window).size.w
    }

    pub fn active(&self, id: &MonitorId) -> Option<WorkspaceId> {
        self.layout.active_workspace(id)
    }
}

/// Widths on A (2560 wide, gaps 4).
pub(crate) const THIRD: i32 = 848;
pub(crate) const HALF: i32 = 1274;
pub(crate) const TWO_THIRDS: i32 = 1700;
pub(crate) const WHOLE: i32 = 2552;
