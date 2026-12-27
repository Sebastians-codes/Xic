//! Where each workspace's view sits on its strip: the offset it should rest at
//! and how it gets there.

use std::time::Duration;

use crate::anim::Spring;
use crate::geom::{Logical, Rect};
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::monitor::MonitorKey;
use crate::strip::Screen;
use crate::workspace::Workspace;

/// How the view follows the focused column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// The least movement that shows it.
    #[default]
    SnapToEdge,
    /// In the middle, as far as that leaves no blank space.
    Center,
}

/// Where a view is shown. While this stays the same, changes of its target
/// are animated; otherwise it jumps.
type Shown = (MonitorKey, Rect, Rect);

/// The state of one workspace's view.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct View {
    /// Where it rests: the strip coordinate at the work area's left edge.
    pub target: Logical,
    /// Where it is now.
    pub offset: Logical,
    pub motion: Option<Spring>,
    /// The pointer gave the focus: don't move for it, unless to a column that
    /// takes all of the screen.
    pub held: bool,
    /// Where the strip is shorter than the screen it is at its right side.
    pub right: bool,
    /// The focused window and its strip x, to keep it still on screen when
    /// columns left of it change.
    anchor: Option<(WindowId, Logical)>,
    shown: Option<Shown>,
}

impl View {
    /// Whatever changes next is where it is to be at once.
    pub fn stay(&mut self) {
        self.shown = None;
    }

    /// Scroll to the focused column again: the user is acting on the strip.
    pub fn follow(&mut self) {
        self.held = false;
    }

    /// Rests at `target` until the user acts on the strip; one shorter than the
    /// screen at its right side or its left.
    pub fn put(&mut self, target: Logical, right: bool) {
        (self.target, self.anchor) = (target, None);
        (self.held, self.right) = (true, right);
    }

    /// Back to being scrolled to `target`, whatever the strip's columns have
    /// done since: nothing is to stay where it is on screen.
    pub fn restore(&mut self, target: Logical) {
        (self.target, self.anchor) = (target, None);
    }

    /// Moves toward the target from where it is, or jumps there.
    fn steer(&mut self, shift: Logical, animate: bool, stiffness: f64, now: Duration) {
        let to = f64::from(self.target);
        let moving = self.motion.and_then(|m| m.sample(now));
        let keep = shift == 0 && self.motion.is_some_and(|m| m.target == to);
        if !animate || (keep && moving.is_none()) {
            self.motion = None;
        } else if !keep {
            let (from, velocity) = moving.unwrap_or((f64::from(self.offset), 0.0));
            let from = from + f64::from(shift);
            let spring = Spring::new(from, velocity, to, stiffness, now);
            self.motion = spring.sample(now).map(|_| spring);
        }
        let position = self.motion.and_then(|m| m.sample(now));
        self.offset = position.map_or(self.target, |(p, _)| p.round() as Logical);
    }
}

/// The strip x of the column holding a window.
fn column_x(screen: &Screen, ws: &Workspace, window: WindowId) -> Option<Logical> {
    let holds = |c: &crate::column::Column| c.windows.contains(&window);
    let index = ws.columns.iter().position(holds)?;
    screen.spans(ws).nth(index).map(|(x, _)| x)
}

impl Screen<'_> {
    /// Where the view should rest, and whether it stays held by the pointer.
    /// Never leaves blank space while columns hide off-screen. A fullscreen
    /// column, or one pinned to full width, is shown whole however it got the
    /// focus: the pointer is then over it wherever it is, so scrolling takes no
    /// window from under it.
    pub fn target_view(&self, ws: &Workspace) -> (Logical, bool) {
        let Some((x, width)) = self.spans(ws).nth(ws.focus) else {
            return (0, false);
        };
        let (least, most) = self.ends(ws);
        let fullscreen = ws.focused_column().is_some_and(|c| c.fullscreen);
        if fullscreen {
            return (self.fullscreen_view(x), false);
        }
        if ws.view.held && !ws.focused_column().is_some_and(|c| c.pinned) {
            // Held for as long as any of the column shows: it stays put.
            let view = ws.view.target.clamp(least, most);
            if x < view + self.work.size.w && view < x + width {
                return (view, true);
            }
        }
        let gaps = self.config.gaps;
        let view = match self.config.view_mode {
            ViewMode::SnapToEdge => {
                let right = x + width + gaps - self.work.size.w;
                ws.view.target.max(right).min(x - gaps)
            }
            ViewMode::Center => x - (self.work.size.w - width) / 2,
        };
        (view.clamp(least, most), false)
    }

    /// The views between which no blank space is left: one where all fits.
    pub fn ends(&self, ws: &Workspace) -> (Logical, Logical) {
        match self.strip_width(ws) - self.work.size.w {
            short @ ..0 if ws.view.right => (short, short),
            most => (0, most.max(0)),
        }
    }
}

impl Layout {
    pub(crate) fn update_views(&mut self, now: Duration) {
        for i in 0..self.workspaces.len() {
            self.update_view(WorkspaceId(i), now);
        }
        self.update_overview(now);
        self.update_switches(now);
    }

    fn update_view(&mut self, id: WorkspaceId, now: Duration) {
        let Some(host) = self.host_index(id) else {
            let view = &mut self.workspaces[id.0].view;
            (view.offset, view.motion, view.shown) = (view.target, None, None);
            (view.held, view.anchor) = (false, None);
            return;
        };
        let monitor = &self.monitors[host];
        let shown = (monitor.active == Some(id)).then_some((
            monitor.key,
            monitor.info.rect,
            monitor.info.work,
        ));
        let screen = Screen {
            config: &self.config,
            monitor: monitor.info.rect,
            work: monitor.info.work,
        };
        let held = self.held_offset(id, &screen);
        let ws = &mut self.workspaces[id.0];
        if let Some(at) = held {
            (ws.view.target, ws.view.offset, ws.view.motion) = (at, at, None);
            (ws.view.held, ws.view.shown) = (false, shown);
        }
        let anchor = ws.view.anchor;
        let shift = anchor.and_then(|(w, x)| Some(column_x(&screen, ws, w)? - x));
        let shift = shift.unwrap_or(0);
        // A view the pointer holds is let go on another screen.
        if shown.is_some() && ws.view.shown.is_some_and(|before| Some(before) != shown) {
            ws.view.held = false;
        }
        let animate = shown.is_some() && ws.view.shown == shown;
        if held.is_none() {
            ws.view.target += shift;
            (ws.view.target, ws.view.held) = screen.target_view(ws);
            // Once it fills the screen again it starts at the left as ever.
            let fills = screen.strip_width(ws) >= screen.work.size.w;
            ws.view.right &= ws.columns.is_empty() || !fills;
            let stiffness = self.config.spring_stiffness;
            ws.view.steer(shift, animate, stiffness, now);
            ws.view.shown = shown;
        }
        let focused = ws.focused_column().and_then(|c| c.focused());
        ws.view.anchor = focused.and_then(|w| Some((w, column_x(&screen, ws, w)?)));
        let (rect, work) = (screen.monitor, screen.work);
        self.centre_floats(id);
        self.slide_windows(id, (rect, work), shift, animate, now);
    }

    /// Whether anything shown is still moving.
    pub fn animating(&self) -> bool {
        (0..self.monitors.len()).any(|i| self.moving_on(i))
            || self.workspaces.iter().any(|w| w.view.motion.is_some())
    }
}
