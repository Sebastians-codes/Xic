//! The overview: a monitor's workspaces stacked and drawn small, each strip
//! as it is. State and geometry only: windows keep their sizes and places,
//! and whoever draws them or points at them goes through a [`Zoom`].

use std::time::Duration;

use crate::anim::Spring;
use crate::arrange::each_window;
use crate::geom::{Point, Rect};
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::monitor::{MonitorKey, MonitorName};
use crate::zoom::Zoom;

/// The smallest and largest a workspace is drawn, and what of the monitor
/// those drawn are to take together: with more than fit at the
/// smallest, the rows scroll.
const SMALLEST: f64 = 0.3;
const LARGEST: f64 = 0.7;
const FILLED: f64 = 0.9;
/// Between workspaces, as a part of the monitor's height.
const APART: f64 = 0.04;
/// Tiles are drawn at least this many pixels apart, however small.
const SEEN_APART: f64 = 8.0;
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
    /// How small a workspace is once open, by what there is to show, on its
    /// way to `fit`.
    small: f64,
    fit: f64,
    fitting: Option<Spring>,
    /// The rows drawn and the one focused, when last looked.
    seen: Rows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rows {
    /// A bit for each of the monitor's workspaces, from the top, that the
    /// overview draws: those with windows, the focused one and, if that has
    /// windows, one empty one to drop on.
    drawn: u64,
    active: usize,
}

/// More of a monitor's workspaces than this are not drawn.
const MOST: usize = u64::BITS as usize;

impl Rows {
    fn drawn(&self, row: usize) -> bool {
        row < MOST && self.drawn & (1 << row) != 0
    }

    /// Where a row comes among those drawn.
    fn place(&self, row: usize) -> usize {
        let above = (1u64 << row.min(MOST - 1)) - 1;
        (self.drawn & above).count_ones() as usize
    }

    fn count(&self) -> usize {
        self.drawn.count_ones() as usize
    }
}

/// The empty row to drop on: the next under the last one drawn, or else over
/// the first. `None` if the focused row is empty, and is that one itself.
fn spare(occupied: u64, drawn: u64, active: usize, all: usize) -> Option<usize> {
    if active >= MOST || occupied & (1 << active) == 0 {
        return None;
    }
    let empty = |&row: &usize| drawn & (1 << row) == 0;
    let below = MOST - drawn.leading_zeros() as usize;
    let above = drawn.trailing_zeros() as usize;
    let all = all.min(MOST);
    (below..all)
        .find(empty)
        .or_else(|| (0..above.min(all)).rev().find(empty))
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

    fn occupied(&self, ws: WorkspaceId) -> bool {
        let strip = &self.workspaces[ws.0];
        !strip.columns.is_empty() || !strip.floating.is_empty()
    }

    /// What a workspace's row covers at full size: its monitor, and sideways
    /// what of its strip and floats lies beyond.
    fn extent(&self, ws: WorkspaceId) -> Option<Rect> {
        let screen = self.screen_of(ws)?;
        let (mut left, mut right) = (screen.monitor.loc.x, screen.monitor.right());
        let mut take = |rect: Rect| {
            (left, right) = (left.min(rect.loc.x), right.max(rect.right()));
        };
        let strip = &self.workspaces[ws.0];
        each_window(&screen, strip, |_, rect, _| take(rect));
        let resting = strip
            .floating
            .iter()
            .filter(|&&w| !self.carried_small_is(w));
        resting
            .filter_map(|&w| self.float_rect(ws, w))
            .for_each(take);
        let Rect { loc, size } = screen.monitor;
        Some(Rect::new(left, loc.y, right - left, size.h))
    }

    /// How small the rows of monitor `index` are to be, which rows those
    /// are, and the place among them to have in the middle.
    fn fitting(&self, index: usize) -> Option<(f64, Rows, f64)> {
        let monitor = &self.monitors[index];
        let active = self.row_of(index, monitor.active?)?;
        let (mut occupied, mut all) = (0u64, 0);
        let mut widest = monitor.info.rect.size.w;
        for (row, ws) in self.rows(index).enumerate().take(MOST) {
            all += 1;
            if self.occupied(ws) {
                occupied |= 1 << row;
                widest = widest.max(self.extent(ws)?.size.w);
            }
        }
        let mut drawn = occupied | 1u64.checked_shl(active as u32).unwrap_or(0);
        if let Some(row) = spare(occupied, drawn, active, all) {
            drawn |= 1 << row;
        }
        let rows = Rows { drawn, active };
        let span = rows.count().max(1) as f64;
        let across = FILLED * f64::from(monitor.info.rect.size.w) / f64::from(widest.max(1));
        let small = (FILLED / span).min(across).clamp(SMALLEST, LARGEST);
        // All of them at once, or else the one shown in the middle.
        let fits = span * small + (span - 1.0) * APART <= 1.0;
        let centre = match fits {
            true => (span - 1.0) / 2.0,
            false => rows.place(active) as f64,
        };
        Some((small, rows, centre))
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
        let p = overview.progress;
        let rect = monitor.info.rect;
        let height = f64::from(rect.size.h);
        let scale = 1.0 - p * (1.0 - overview.small);
        let step = height * (scale + APART * p);
        let row = self.row_of(index, ws)?;
        if !overview.seen.drawn(row) {
            return None;
        }
        let row = overview.seen.place(row) as f64;
        let active = monitor.active.and_then(|a| self.row_of(index, a))?;
        let active = overview.seen.place(active) as f64;
        let down = ((row - active) - p * (overview.centre - active)) * step;
        let middle = (
            f64::from(rect.loc.x) + f64::from(rect.size.w) / 2.0,
            f64::from(rect.loc.y) + height / 2.0,
        );
        // Each row with what it holds in the middle.
        let held = self.extent(ws)?;
        let off = f64::from(held.loc.x) + f64::from(held.size.w) / 2.0 - middle.0;
        Some(Zoom::about(middle, scale, (-off * scale * p, down)))
    }

    /// Where the overview draws what a workspace's row covers.
    pub fn overview_backdrop(&self, ws: WorkspaceId) -> Option<Rect> {
        Some(self.zoom(ws)?.rect(self.extent(ws)?))
    }

    /// How far inside its place a tile is drawn, so that the gaps still read
    /// as gaps once small; at full size, in pixels.
    pub fn overview_inset(&self, window: WindowId) -> i32 {
        let Some(zoom) = self.workspace_of(window).and_then(|ws| self.zoom(ws)) else {
            return 0;
        };
        if self.is_floating(window) {
            return 0;
        }
        let wanted = (SEEN_APART / zoom.scale - f64::from(self.config.gaps)) / 2.0;
        let progress = self.overview.map_or(0.0, |o| o.progress);
        (wanted.max(0.0) * progress).round() as i32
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
        let (small, seen, centre) = self.fitting(self.focused)?;
        Some(Overview {
            monitor: monitor.key,
            open: false,
            progress: 0.0,
            opening: None,
            centre,
            aim: centre,
            scrolling: None,
            small,
            fit: small,
            fitting: None,
            seen,
        })
    }

    /// Brings another row to the middle.
    pub(crate) fn scroll_overview(&mut self, rows: i32, now: Duration) {
        let Some((mut overview, _)) = self.overviewed() else {
            return;
        };
        let last = overview.seen.count().saturating_sub(1) as f64;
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

    fn fit_overview(&self, overview: &mut Overview, fit: f64, now: Duration) {
        let speed = run(&mut overview.fitting, overview.fit, now).1;
        overview.fit = fit;
        overview.fitting = None;
        if self.config.animate_windows {
            let stiffness = self.config.spring_stiffness;
            let spring = overview.toward(overview.small, speed, fit, stiffness, now);
            overview.fitting = spring.sample(now).map(|_| spring);
        }
        if overview.fitting.is_none() {
            overview.small = fit;
        }
    }

    /// Moves the overview on to `now`, follows the focus and what there is, and lets it go once
    /// closed or its monitor is gone.
    pub(crate) fn update_overview(&mut self, now: Duration) {
        let Some((mut overview, index)) = self.overviewed() else {
            self.overview = None;
            return;
        };
        let Some((fit, seen, centre)) = self.fitting(index) else {
            self.overview = None;
            return;
        };
        // Nothing moves under what the pointer carries.
        if self.carried_small().is_none() {
            if seen != overview.seen {
                // The focused row stays where it is as others come and go.
                let before = overview.seen.place(seen.active);
                let by = seen.place(seen.active) as f64 - before as f64;
                overview.centre += by;
                overview.aim += by;
                overview.scrolling = None;
                overview.seen = seen;
                self.aim_overview(&mut overview, centre, now);
            }
            if (fit - overview.fit).abs() > 1e-6 {
                self.fit_overview(&mut overview, fit, now);
            }
        }
        let rest = overview.rest();
        if overview.opening.is_some() {
            overview.progress = run(&mut overview.opening, rest, now).0.clamp(0.0, 1.0);
        }
        if overview.scrolling.is_some() {
            overview.centre = run(&mut overview.scrolling, overview.aim, now).0;
        }
        if overview.fitting.is_some() {
            overview.small = run(&mut overview.fitting, overview.fit, now).0;
        }
        let gone = !overview.open && overview.opening.is_none() && overview.progress <= 0.0;
        self.overview = (!gone).then_some(overview);
    }

    /// Whether the overview on monitor `index` is on its way somewhere.
    pub(crate) fn overview_moving(&self, index: usize) -> bool {
        self.overview.is_some_and(|o| {
            o.monitor == self.monitors[index].key
                && (o.opening.is_some() || o.scrolling.is_some() || o.fitting.is_some())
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
