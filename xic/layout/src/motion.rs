//! Windows sliding to where the layout now puts them, and workspaces sliding
//! past each other on a switch. Only where they are drawn moves: placements,
//! sizes and input keep to where things rest.

use std::time::Duration;

use crate::anim::Spring;
use crate::arrange::each_window;
use crate::geom::{Logical, Point, Rect};
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::strip::Screen;

/// How far a window is drawn from where it rests, and how that shrinks.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Slide {
    /// Its strip position at rest: the column's x in the work area, without
    /// the view, and its y.
    /// A float's is where it is, the view not moving it.
    rest: Option<(WorkspaceId, Point, bool)>,
    /// Springs toward no distance, per axis.
    x: Option<Spring>,
    y: Option<Spring>,
    /// The distance now, rounded.
    pub away: Point,
}

/// An axis's distance and speed at `now`; nothing once settled.
fn sampled(spring: Option<Spring>, now: Duration) -> (f64, f64) {
    spring.and_then(|s| s.sample(now)).unwrap_or((0.0, 0.0))
}

/// The spring that carries on from `spring` after a jump of `by`.
fn bumped(spring: Option<Spring>, by: Logical, stiffness: f64, now: Duration) -> Option<Spring> {
    if by == 0 {
        return spring.filter(|s| s.sample(now).is_some());
    }
    let (distance, velocity) = sampled(spring, now);
    let next = Spring::new(distance + f64::from(by), velocity, 0.0, stiffness, now);
    next.sample(now).map(|_| next)
}

impl Slide {
    /// The window rests at `at` on workspace `ws` now, `shift` being how far
    /// the view moved with the strip to keep the focus still.
    fn rest_at(
        &mut self,
        ws: WorkspaceId,
        at: Point,
        (shift, offset, floating): (Logical, Logical, bool),
        animate: Option<f64>,
        now: Duration,
    ) {
        let before = self.rest.replace((ws, at, floating));
        let jump = before.filter(|b| b.0 == ws).map(|(_, old, floated)| {
            // Between the strip and the floats, in the places on screen.
            let x = match (floated, floating) {
                (false, false) => old.x + shift - at.x,
                (false, true) => old.x + shift - offset - at.x,
                (true, false) => old.x - (at.x - offset),
                (true, true) => old.x - at.x,
            };
            Point { x, y: old.y - at.y }
        });
        match (jump, animate) {
            (Some(jump), Some(stiffness)) => {
                self.x = bumped(self.x, jump.x, stiffness, now);
                self.y = bumped(self.y, jump.y, stiffness, now);
            }
            _ => (self.x, self.y) = (None, None),
        }
        let round = |spring| sampled(spring, now).0.round() as Logical;
        self.away = Point {
            x: round(self.x),
            y: round(self.y),
        };
    }

    pub fn moving(&self) -> bool {
        self.x.is_some() || self.y.is_some()
    }
}

/// One workspace taking another's place on a monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Switch {
    /// The one leaving; none past the last workspace, while held.
    pub from: Option<WorkspaceId>,
    /// None while fingers hold it.
    pub spring: Option<Spring>,
    /// How far down the shown workspace is drawn from where it rests; the
    /// one leaving is a monitor's height above or below it.
    pub away: Logical,
    /// The leaving one is above.
    pub down: bool,
}

impl Switch {
    fn new(
        from: WorkspaceId,
        to: WorkspaceId,
        height: Logical,
        stiffness: f64,
        now: Duration,
    ) -> Option<Self> {
        let down = to.0 > from.0;
        let start = if down { height } else { -height };
        let spring = Spring::new(f64::from(start), 0.0, 0.0, stiffness, now);
        let mut switch = Switch {
            from: Some(from),
            spring: Some(spring),
            away: start,
            down,
        };
        switch.at(now).then_some(switch)
    }

    /// Moves it to `now`; false once settled.
    fn at(&mut self, now: Duration) -> bool {
        let Some((distance, _)) = self.spring.and_then(|s| s.sample(now)) else {
            return false;
        };
        self.away = distance.round() as Logical;
        true
    }

    /// How far down the leaving workspace is drawn.
    fn leaving_away(&self, height: Logical) -> Logical {
        match self.down {
            true => self.away - height,
            false => self.away + height,
        }
    }
}

impl Layout {
    /// Moves the windows of a workspace shown on a monitor, `(rect, work)`,
    /// toward where they rest; `animate` while it stays on the same screen.
    pub(crate) fn slide_windows(
        &mut self,
        ws: WorkspaceId,
        (monitor, work): (Rect, Rect),
        shift: Logical,
        animate: bool,
        now: Duration,
    ) {
        let config = &self.config;
        let stiffness = (animate && config.animate_windows).then_some(config.spring_stiffness);
        let screen = &Screen {
            config,
            monitor,
            work,
        };
        let windows = &mut self.windows;
        let offset = self.workspaces[ws.0].view.offset;
        each_window(screen, &self.workspaces[ws.0], |window, rect, _| {
            if let Some(state) = windows.get_mut(window) {
                let at = Point {
                    x: rect.loc.x + offset,
                    y: rect.loc.y,
                };
                let view = (shift, offset, false);
                state.slide.rest_at(ws, at, view, stiffness, now);
            }
        });
        for at in 0..self.workspaces[ws.0].floating.len() {
            let window = self.workspaces[ws.0].floating[at];
            let Some(rect) = self.float_rect(ws, window) else {
                continue;
            };
            if let Some(state) = self.windows.get_mut(window) {
                let view = (shift, offset, true);
                state.slide.rest_at(ws, rect.loc, view, stiffness, now);
            }
        }
    }

    /// Starts, moves or ends each monitor's switch between workspaces.
    pub(crate) fn update_switches(&mut self, now: Duration) {
        let (animate, stiffness) = (self.config.animate_windows, self.config.spring_stiffness);
        // The overview shows both workspaces: nothing slides past.
        let zoomed = self.overview.map(|o| o.monitor);
        for monitor in &mut self.monitors {
            let before = std::mem::replace(&mut monitor.showing, monitor.active);
            if let Some(switch) = &mut monitor.switch
                && switch.spring.is_some()
                && (!animate
                    || zoomed == Some(monitor.key)
                    || !switch.at(now)
                    || switch.from == monitor.active)
            {
                monitor.switch = None;
            }
            if let (Some(from), Some(to)) = (before, monitor.active)
                && from != to
                && animate
                && zoomed != Some(monitor.key)
            {
                let height = monitor.info.rect.size.h;
                monitor.switch = Switch::new(from, to, height, stiffness, now);
            }
        }
    }

    /// Where a window is drawn now: where it rests, or on its way there.
    pub fn drawn(&self, window: WindowId) -> Option<Rect> {
        let rect = self.placement(window)?.rect;
        self.slid(window, rect, self.switched_by(self.workspace_of(window)?))
    }

    /// Each tiled window of `ws` in its columns' order, with where `drawn`
    /// has it and whether it is fullscreen, going over them once.
    pub fn each_tile_drawn(&self, ws: WorkspaceId, mut each: impl FnMut(WindowId, Rect, bool)) {
        let (Some(strip), Some(screen)) = (self.workspaces.get(ws.0), self.screen_of(ws)) else {
            return;
        };
        let switch = self.switched_by(ws);
        each_window(&screen, strip, |window, rect, fullscreen| {
            if let Some(rect) = self.slid(window, rect, switch) {
                each(window, rect, fullscreen);
            }
        });
    }

    /// Where `drawn` has `window`, which floats on `ws`, without looking for
    /// its workspace.
    pub fn float_drawn(&self, ws: WorkspaceId, window: WindowId) -> Option<Rect> {
        let rect = self.float_rect(ws, window)?;
        self.slid(window, rect, self.switched_by(ws))
    }

    /// A window resting at `rect`, on its way there, on a workspace drawn
    /// `switch` pixels down.
    fn slid(&self, window: WindowId, mut rect: Rect, switch: i32) -> Option<Rect> {
        let away = self.windows.get(window)?.slide.away;
        rect.loc.x += away.x;
        rect.loc.y += away.y + switch;
        Some(rect)
    }

    /// How far down a workspace is drawn while its monitor switches.
    pub(crate) fn switched_by(&self, ws: WorkspaceId) -> i32 {
        let Some(monitor) = self.host_index(ws).map(|i| &self.monitors[i]) else {
            return 0;
        };
        let height = monitor.info.rect.size.h;
        match monitor.switch {
            Some(switch) if monitor.active == Some(ws) => switch.away,
            Some(switch) if switch.from == Some(ws) => switch.leaving_away(height),
            _ => 0,
        }
    }

    /// The workspace sliding off a monitor while another takes its place.
    pub fn leaving(&self, monitor: &crate::MonitorName) -> Option<WorkspaceId> {
        let found = &self.monitors[self.monitor_named(monitor)?];
        found.switch.and_then(|s| s.from)
    }

    /// Whether anything shown on monitor `index` moves.
    pub(crate) fn moving_on(&self, index: usize) -> bool {
        let monitor = &self.monitors[index];
        if self.overview_moving(index) {
            return true;
        }
        let Some(active) = monitor.active else {
            return false;
        };
        let ws = &self.workspaces[active.0];
        let slides = ws.columns.iter().flat_map(|c| &c.windows);
        let slides = slides.chain(&ws.floating);
        let sliding = |&w: &WindowId| self.windows.get(w).is_some_and(|s| s.slide.moving());
        monitor.switch.is_some_and(|s| s.spring.is_some())
            || ws.view.motion.is_some()
            || slides.clone().any(sliding)
    }
}
