//! The overview: a monitor's workspaces stacked and drawn small, each strip
//! as it is. State and geometry only: windows keep their sizes and places,
//! and whoever draws them or points at them goes through a [`Zoom`].

use std::time::Duration;

use crate::anim::Spring;
use crate::geom::{Logical, Point, Rect};
use crate::model::{Layout, WorkspaceId};
use crate::monitor::{MonitorKey, MonitorName};

/// The smallest and largest a workspace is drawn, and what of the monitor's
/// height they are to take together.
const SMALLEST: f64 = 0.25;
const LARGEST: f64 = 0.5;
const FILLED: f64 = 0.9;
/// Between workspaces, as a part of the monitor's height.
const APART: f64 = 0.04;
/// Springs work to half a unit: progress is sprung in thousandths, rows in
/// hundredths.
const FINE: f64 = 1000.0;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Overview {
    pub monitor: MonitorKey,
    /// Where it is going: open or closed.
    pub open: bool,
    /// From 0, closed, to 1, open.
    pub progress: f64,
    opening: Option<Spring>,
    /// The row in the middle once open, on its way to `aim`.
    pub centre: f64,
    aim: f64,
    scrolling: Option<Spring>,
    /// The row shown when last looked, to follow the focus to another.
    active: usize,
}

/// How one workspace is drawn: shrunk about its monitor's middle and moved
/// down by its row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub scale: f64,
    middle: (f64, f64),
    down: f64,
}

impl Zoom {
    fn x(&self, x: Logical) -> Logical {
        (self.middle.0 + self.scale * (f64::from(x) - self.middle.0)).round() as Logical
    }

    fn y(&self, y: Logical) -> Logical {
        let y = self.middle.1 + self.scale * (f64::from(y) - self.middle.1);
        (y + self.down).round() as Logical
    }

    /// Where a rectangle of the workspace is drawn. Edges are rounded, so
    /// that what touched still does.
    pub fn rect(&self, r: Rect) -> Rect {
        let (left, top) = (self.x(r.loc.x), self.y(r.loc.y));
        let size = (self.x(r.right()) - left, self.y(r.bottom()) - top);
        Rect::new(left, top, size.0, size.1)
    }

    /// The point of the workspace drawn at `at`.
    pub fn back(&self, at: Point) -> Point {
        let back = |v: f64, middle: f64| (middle + (v - middle) / self.scale).round() as Logical;
        Point {
            x: back(f64::from(at.x), self.middle.0),
            y: back(f64::from(at.y) - self.down, self.middle.1),
        }
    }
}

/// A spring's value now, or its target once settled.
fn run(spring: &mut Option<Spring>, rest: f64, now: Duration) -> (f64, f64) {
    let at = spring.and_then(|s| s.sample(now));
    if at.is_none() {
        *spring = None;
    }
    at.map_or((rest, 0.0), |(v, speed)| (v / FINE, speed / FINE))
}

impl Overview {
    fn toward(&self, from: f64, speed: f64, to: f64, stiffness: f64, now: Duration) -> Spring {
        Spring::new(from * FINE, speed * FINE, to * FINE, stiffness, now)
    }

    fn rest(&self) -> f64 {
        f64::from(u8::from(self.open))
    }
}

impl Layout {
    /// The workspaces a monitor hosts, top to bottom in the overview.
    fn rows(&self, index: usize) -> impl Iterator<Item = WorkspaceId> {
        let all = (0..self.workspaces.len()).map(WorkspaceId);
        all.filter(move |&ws| self.host_index(ws) == Some(index))
    }

    fn row_of(&self, index: usize, ws: WorkspaceId) -> Option<usize> {
        self.rows(index).position(|w| w == ws)
    }

    fn overviewed(&self) -> Option<(Overview, usize)> {
        let overview = self.overview?;
        let index = self
            .monitors
            .iter()
            .position(|m| m.key == overview.monitor)?;
        Some((overview, index))
    }

    /// How far open the overview of a monitor is; `None` with none there.
    pub fn overview_progress(&self, monitor: &MonitorName) -> Option<f64> {
        let (overview, index) = self.overviewed()?;
        (self.monitor_named(monitor) == Some(index)).then_some(overview.progress)
    }

    /// Whether an overview is open or opening.
    pub fn overview_open(&self) -> bool {
        self.overview.is_some_and(|o| o.open)
    }

    /// How a workspace is drawn while its monitor's overview shows.
    pub fn zoom(&self, ws: WorkspaceId) -> Option<Zoom> {
        let (overview, index) = self.overviewed()?;
        if self.host_index(ws) != Some(index) {
            return None;
        }
        let monitor = &self.monitors[index];
        let rows = self.rows(index).count().max(1) as f64;
        let small = (FILLED / rows).clamp(SMALLEST, LARGEST);
        let p = overview.progress;
        let rect = monitor.info.rect;
        let height = f64::from(rect.size.h);
        let scale = 1.0 - p * (1.0 - small);
        let step = height * (scale + APART * p);
        let row = self.row_of(index, ws)? as f64;
        let active = monitor.active.and_then(|a| self.row_of(index, a))? as f64;
        Some(Zoom {
            scale,
            middle: (
                f64::from(rect.loc.x) + f64::from(rect.size.w) / 2.0,
                f64::from(rect.loc.y) + height / 2.0,
            ),
            down: ((row - active) - p * (overview.centre - active)) * step,
        })
    }

    /// The workspaces a monitor's overview draws, top to bottom.
    pub fn overview_rows(&self, monitor: &MonitorName) -> impl Iterator<Item = WorkspaceId> {
        let index = self.monitor_named(monitor);
        let shown = index.filter(|_| self.overview_progress(monitor).is_some());
        shown.into_iter().flat_map(|index| self.rows(index))
    }

    /// The workspace drawn under a point, and the point of it there.
    pub fn overview_hit(&self, at: Point) -> Option<(WorkspaceId, Point)> {
        let (_, index) = self.overviewed()?;
        let rect = self.monitors[index].info.rect;
        let mut rows = self.rows(index);
        rows.find_map(|ws| {
            let zoom = self.zoom(ws)?;
            let drawn = zoom.rect(rect);
            let (y, x) = (drawn.loc.y..drawn.bottom(), rect.loc.x..rect.right());
            (y.contains(&at.y) && x.contains(&at.x)).then(|| (ws, zoom.back(at)))
        })
    }

    /// Opens or closes, on the focused monitor if none shows yet.
    pub(crate) fn set_overview(&mut self, open: bool, now: Duration) {
        let Some(mut overview) = self.overview.or_else(|| self.closed_overview()) else {
            return;
        };
        let rest = overview.rest();
        let speed = run(&mut overview.opening, rest, now).1;
        overview.open = open;
        let target = overview.rest();
        overview.opening = None;
        if self.config.animate_windows {
            let stiffness = self.config.spring_stiffness;
            let spring = overview.toward(overview.progress, speed, target, stiffness, now);
            overview.opening = spring.sample(now).map(|_| spring);
        }
        if overview.opening.is_none() {
            overview.progress = target;
        }
        self.overview = Some(overview);
    }

    /// Holds the overview part open, as a finger drags it.
    pub(crate) fn set_overview_progress(&mut self, progress: f64) {
        let Some(mut overview) = self.overview.or_else(|| self.closed_overview()) else {
            return;
        };
        overview.progress = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        (overview.open, overview.opening) = (overview.progress > 0.0, None);
        self.overview = Some(overview);
    }

    fn closed_overview(&self) -> Option<Overview> {
        let monitor = self.monitors.get(self.focused)?;
        let active = self.row_of(self.focused, monitor.active?)?;
        Some(Overview {
            monitor: monitor.key,
            open: false,
            progress: 0.0,
            opening: None,
            centre: active as f64,
            aim: active as f64,
            scrolling: None,
            active,
        })
    }

    /// Brings another row to the middle.
    pub(crate) fn scroll_overview(&mut self, rows: i32, now: Duration) {
        let Some((mut overview, index)) = self.overviewed() else {
            return;
        };
        let last = self.rows(index).count().saturating_sub(1) as f64;
        let aim = (overview.aim + f64::from(rows)).clamp(0.0, last);
        self.aim_overview(&mut overview, aim, now);
        self.overview = Some(overview);
    }

    fn aim_overview(&self, overview: &mut Overview, aim: f64, now: Duration) {
        let speed = run(&mut overview.scrolling, overview.aim, now).1;
        overview.aim = aim;
        overview.scrolling = None;
        if self.config.animate_windows {
            let stiffness = self.config.spring_stiffness;
            let spring = overview.toward(overview.centre, speed, aim, stiffness, now);
            overview.scrolling = spring.sample(now).map(|_| spring);
        }
        if overview.scrolling.is_none() {
            overview.centre = aim;
        }
    }

    /// Moves the overview on to `now`, follows the focus, and lets it go once
    /// closed or its monitor is gone.
    pub(crate) fn update_overview(&mut self, now: Duration) {
        let Some((mut overview, index)) = self.overviewed() else {
            self.overview = None;
            return;
        };
        let monitor = &self.monitors[index];
        let Some(active) = monitor.active.and_then(|a| self.row_of(index, a)) else {
            self.overview = None;
            return;
        };
        if active != overview.active {
            overview.active = active;
            self.aim_overview(&mut overview, active as f64, now);
        }
        let rest = overview.rest();
        if overview.opening.is_some() {
            overview.progress = run(&mut overview.opening, rest, now).0.clamp(0.0, 1.0);
        }
        if overview.scrolling.is_some() {
            overview.centre = run(&mut overview.scrolling, overview.aim, now).0;
        }
        let gone = !overview.open && overview.opening.is_none() && overview.progress <= 0.0;
        self.overview = (!gone).then_some(overview);
    }

    /// Whether the overview on monitor `index` is on its way somewhere.
    pub(crate) fn overview_moving(&self, index: usize) -> bool {
        self.overview.is_some_and(|o| {
            o.monitor == self.monitors[index].key && (o.opening.is_some() || o.scrolling.is_some())
        })
    }

    /// Whether a window of `ws` resting at `rect` is drawn in the overview:
    /// `None` with no overview over that workspace.
    pub(crate) fn overview_sees(&self, ws: WorkspaceId, rect: Rect) -> Option<bool> {
        let zoom = self.zoom(ws)?;
        let monitor = &self.monitors[self.host_index(ws)?];
        Some(zoom.rect(rect).intersects(&monitor.info.rect))
    }
}
