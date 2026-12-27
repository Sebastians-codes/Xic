//! Floating windows: making one, placing it, and what the keys do while one has
//! the focus.

use super::{Action, Horizontal, Vertical};
use crate::effects::Effect;
use crate::floating::{Centred, Limits, Spot, bounded, first_size};
use crate::geom::{Logical, Point, Rect, Size};
use crate::model::{Layout, Window, WindowId, WorkspaceId};
use crate::monitor::Monitor;

/// How far a key moves a float.
const NUDGE: Logical = 50;

/// How far `to` lies from `from` in a direction, sideways distance counting
/// double; `None` if it is not that way. Floats on one spot (as the dialogs of
/// a window open) have no way between them: `newer`, whether `to`'s handle is
/// the later, puts it right of and below the others, at no distance.
fn toward(from: Rect, to: Rect, (dx, dy): (Logical, Logical), newer: bool) -> Option<i64> {
    let centre = |r: Rect| {
        let x = i64::from(r.loc.x) + i64::from(r.size.w / 2);
        (x, i64::from(r.loc.y) + i64::from(r.size.h / 2))
    };
    let ((fx, fy), (tx, ty)) = (centre(from), centre(to));
    let (x, y) = (tx - fx, ty - fy);
    // Centres a step apart are one spot: odd sizes round that far.
    if x.abs() <= 1 && y.abs() <= 1 {
        return (newer == (dx + dy > 0)).then_some(0);
    }
    let along = x * i64::from(dx) + y * i64::from(dy);
    let across = (x * i64::from(dy)).abs() + (y * i64::from(dx)).abs();
    (along > 0).then_some(along + 2 * across)
}

impl Layout {
    pub fn is_floating(&self, window: WindowId) -> bool {
        let floats = |w: &crate::workspace::Workspace| w.floating.contains(&window);
        self.workspaces.iter().any(floats)
    }

    /// Whether a float lies beneath the fullscreen window its workspace is
    /// turned to, out of sight and reach. That window's own dialogs stay above.
    pub fn float_hidden(&self, ws: WorkspaceId, float: WindowId) -> bool {
        let Some(ws) = self.workspace(ws) else {
            return false;
        };
        let carried = self.carried() == Some(float);
        if carried || ws.float_focus.is_some() || !ws.strip_fullscreen() {
            return false;
        }
        let over = ws.focused_window();
        self.windows.get(float).is_none_or(|s| s.parent != over)
    }

    /// Where a floating window lies now.
    pub(crate) fn float_rect(&self, ws: WorkspaceId, window: WindowId) -> Option<Rect> {
        let state = self.windows.get(window)?;
        let screen = self.screen_of(ws)?;
        match state.fill {
            Some(fill) => Some(screen.filled(fill)),
            None => Some(state.spot?.rect(screen.work, state.limits)),
        }
    }

    pub(super) fn open_floating(
        &mut self,
        parent: Option<WindowId>,
        size: Size,
        out: &mut Vec<Effect>,
    ) {
        let parent = parent.filter(|&p| self.contains(p));
        let ws = parent.and_then(|p| self.workspace_of(p));
        let ws = ws.unwrap_or(self.current);
        let window = self.windows.insert(Window {
            parent,
            // Until it is centred, below or once there is a monitor.
            spot: Some(Spot {
                at: Point::default(),
                size,
                area: size,
                centred: Some(Centred {
                    wanted: size,
                    over: None,
                }),
                far: (None, None),
                asked: size,
            }),
            ..Window::default()
        });
        let strip = &mut self.workspaces[ws.0];
        strip.floating.push(window);
        strip.focus_float(window);
        self.lay_new(ws, window, size);
        out.push(Effect::Opened(window));
    }

    pub(super) fn toggle_floating(&mut self) {
        let focused = self.workspaces[self.current.0].focused_window();
        if let Some(window) = focused {
            self.set_floating(window, !self.is_floating(window));
        }
    }

    pub(super) fn set_floating(&mut self, window: WindowId, on: bool) {
        let Some(ws) = self.workspace_of(window) else {
            return;
        };
        if self.is_floating(window) == on {
            return;
        }
        if let Some(state) = self.windows.get_mut(window) {
            state.from_float = false;
            // Docked, it is the scratchpad's no more.
            state.scratched &= on;
        }
        match on {
            true => self.lift(ws, window),
            false => {
                if let Some(state) = self.windows.get_mut(window) {
                    state.fill = None;
                }
                self.forget_carry(window);
                let home = self.windows.get(window).and_then(|s| s.home);
                if let Some(spot) = self.windows.get_mut(window).and_then(|s| s.spot.as_mut()) {
                    spot.centred = None;
                }
                self.workspaces[ws.0].dock(window, home, false);
            }
        }
    }

    /// Floats a tiled window where it was last, else centred; fullscreen ends.
    fn lift(&mut self, ws: WorkspaceId, window: WindowId) {
        // With no monitor there is nowhere to say it floats.
        let Some(work) = self.screen_of(ws).map(|s| s.work) else {
            return;
        };
        let had = self.placement(window);
        let Some(home) = self.workspaces[ws.0].lift(window) else {
            return;
        };
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        state.home = Some(home);
        if state.spot.is_none() {
            let had = had.map_or(work.size, |p| p.rect.size);
            let size = state.limits.clamp(first_size(had, work));
            state.spot = Some(Spot::centred(size, work, work));
        }
    }

    pub(super) fn set_fullscreen(&mut self, window: WindowId, on: bool) {
        let Some(ws) = self.workspace_of(window) else {
            return;
        };
        let floating = self.is_floating(window);
        let covering = self.placement(window).is_some_and(|p| p.fullscreen);
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        if on && !floating && !covering {
            state.from_float = false;
        }
        if on && floating {
            state.from_float = true;
            self.forget_carry(window);
            let Some(state) = self.windows.get_mut(window) else {
                return;
            };
            let home = state.home;
            return self.workspaces[ws.0].dock(window, home, true);
        }
        let back = !on && std::mem::take(&mut state.from_float);
        self.workspaces[ws.0].set_fullscreen(window, on);
        if back {
            self.lift(ws, window);
        }
    }

    pub(super) fn monitor_over(&self, at: Point) -> Option<&Monitor> {
        self.monitors.iter().find(|m| {
            let r = m.info.rect;
            (r.loc.x..r.right()).contains(&at.x) && (r.loc.y..r.bottom()).contains(&at.y)
        })
    }

    /// Floats a window at a place and size, on the monitor `over` is on, else
    /// the one its centre is over.
    pub(super) fn place_floating(&mut self, window: WindowId, rect: Rect, over: Option<Point>) {
        let Some(mut ws) = self.workspace_of(window) else {
            return;
        };
        self.set_floating(window, true);
        let centre = Point {
            x: rect.loc.x.saturating_add(rect.size.w / 2),
            y: rect.loc.y.saturating_add(rect.size.h / 2),
        };
        let under = over.and_then(|at| self.monitor_over(at));
        let under = under.or_else(|| self.monitor_over(centre));
        if let Some(to) = under.and_then(|m| m.active)
            && self.host_index(to) != self.host_index(ws)
        {
            self.move_float(window, ws, to);
            ws = to;
        }
        let Some(work) = self.screen_of(ws).map(|s| s.work) else {
            return;
        };
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        let size = state.limits.clamp(rect.size);
        state.put(Spot::of(Rect { size, ..rect }, work));
        // It goes there at once: whoever places it says each step.
        state.slide = Default::default();
    }

    /// To another workspace, where it stays in the same place of the work
    /// area; focus goes along if that workspace takes it over.
    pub(super) fn move_float(&mut self, window: WindowId, from: WorkspaceId, to: WorkspaceId) {
        let source = &mut self.workspaces[from.0];
        let focused = source.float_focus == Some(window);
        source.floating.retain(|&w| w != window);
        let target = &mut self.workspaces[to.0];
        target.floating.push(window);
        if focused {
            target.float_focus = Some(window);
            self.focus_workspace(to);
        }
    }

    pub(super) fn raise(&mut self, window: WindowId) {
        if let Some(ws) = self.workspace_of(window) {
            self.workspaces[ws.0].raise(window);
        }
    }

    /// The client has made itself this size.
    pub(super) fn client_resized(&mut self, window: WindowId, size: Size, answer: bool) {
        let own = self.is_floating(window) && !self.is_filling(window);
        if !own || size.w <= 0 || size.h <= 0 {
            return;
        }
        let size = bounded(size);
        let centred = self.centre_again(window, Some(size));
        let shown = self.placement(window).map(|p| p.rect);
        let ws = self.workspace_of(window);
        let work = ws.and_then(|ws| self.screen_of(ws)).map(|s| s.work);
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        if let (Some(shown), Some(work)) = (shown, work) {
            if !centred {
                let mut spot = Spot::of(Rect { size, ..shown }, work);
                // Less than it was asked for keeps the edges a drag left still.
                if let Some(had) = state.spot
                    && answer
                    && had.area == work.size
                    && size.w <= had.asked.w
                    && size.h <= had.asked.h
                {
                    (spot.far, spot.asked) = (had.far, had.asked);
                    spot = spot.lying(size);
                }
                state.spot = Some(spot);
            }
            // It has that size already: nothing to tell it, if it may keep it.
            state.reported.configure = Some((size, false, true));
        }
    }

    /// Where a float would move to, its client's picture being `size`.
    fn drawn_at(&self, window: WindowId, size: Size) -> Option<crate::floating::Spot> {
        let spot = self.windows.get(window)?.spot?;
        let ws = self.workspace_of(window)?;
        // Put on a screen of another size, its far edges mean nothing.
        let here = self.screen_of(ws)?.work.size == spot.area;
        let lying = spot.lying(size);
        let own = here && !self.is_filling(window);
        let moves = own && lying != spot && size.w > 0 && size.h > 0;
        (moves && self.is_floating(window)).then_some(lying)
    }

    /// Whether the size a float's client drew moves it.
    pub fn drew_off(&self, window: WindowId, size: Size) -> bool {
        self.drawn_at(window, size).is_some()
    }

    pub(super) fn client_drew(&mut self, window: WindowId, size: Size) {
        let lying = self.drawn_at(window, size);
        if let (Some(spot), Some(state)) = (lying, self.windows.get_mut(window)) {
            state.spot = Some(spot);
            state.slide = Default::default();
        }
    }

    pub(super) fn set_limits(&mut self, window: WindowId, min: Size, max: Size) {
        if let Some(state) = self.windows.get_mut(window) {
            let (min, max) = (bounded(min), bounded(max));
            state.limits = Limits { min, max };
        }
        self.centre_again(window, None);
    }

    /// From the strip to the top float, and back.
    pub(super) fn toggle_floating_focus(&mut self) {
        let ws = &mut self.workspaces[self.current.0];
        match ws.float_focus {
            Some(_) if !ws.columns.is_empty() => {
                ws.float_focus = None;
                ws.view.follow();
            }
            Some(_) => {}
            None => {
                if let Some(&top) = ws.floating.last() {
                    ws.focus_float(top);
                }
            }
        }
    }

    /// What a key of the strip does while a float has the focus; false for
    /// those that mean the same either way.
    pub(super) fn act_on_float(&mut self, action: &Action) -> bool {
        let ws = self.current;
        let Some(window) = self.workspaces[ws.0].float_focus else {
            return false;
        };
        let side = |to| match to {
            Horizontal::Left => (-1, 0),
            Horizontal::Right => (1, 0),
        };
        let upright = |to| match to {
            Vertical::Up => (0, -1),
            Vertical::Down => (0, 1),
        };
        match *action {
            Action::FocusColumn(to) => {
                if !self.focus_float_toward(window, side(to)) {
                    self.cross_to(to.into());
                }
            }
            Action::MoveAside(to) | Action::MoveColumn { to, .. } => {
                let stays = matches!(action, Action::MoveColumn { cross: false, .. });
                if !self.nudge(window, side(to)) && !stays {
                    self.float_across(window, to.into());
                }
            }
            Action::MoveWindow(to) => {
                if !self.nudge(window, upright(to)) {
                    self.float_on(window, to);
                }
            }
            Action::CyclePresetWidth => self.cycle_float_width(window),
            Action::GrowWidth => self.step_float_width(window, self.config.width_step),
            Action::ShrinkWidth => self.step_float_width(window, -self.config.width_step),
            Action::MoveColumnToWorkspace(to) => {
                if to != ws && self.workspace(to).is_some() {
                    self.workspaces[ws.0].floating.retain(|&w| w != window);
                    self.workspaces[to.0].floating.push(window);
                    self.workspaces[to.0].float_focus = Some(window);
                }
            }
            Action::TogglePinFull => self.toggle_filled(window),
            Action::ConsumeOrExpel(_) => {}
            _ => return false,
        }
        true
    }

    /// Focuses the nearest float that way of `from`; false if there is none.
    pub(super) fn focus_float_toward(&mut self, from: WindowId, way: (Logical, Logical)) -> bool {
        let ws = self.current;
        let Some(here) = self.float_rect(ws, from) else {
            return false;
        };
        let floats = self.workspaces[ws.0].floating.iter().copied();
        // Of floats equally far, the near end of their order comes first.
        let order = i64::from(way.0 + way.1);
        let nearest = floats
            .filter(|&w| w != from)
            .filter_map(|w| {
                let newer = w.index() > from.index();
                let far = toward(here, self.float_rect(ws, w)?, way, newer)?;
                Some((far, order * i64::from(w.index()), w))
            })
            .min_by_key(|&(far, rank, _)| (far, rank));
        if let Some((.., window)) = nearest {
            self.workspaces[ws.0].focus_float(window);
        }
        nearest.is_some()
    }

    /// Takes a float on to the workspace beside this one, or the monitor past
    /// the last, at the same place.
    fn float_on(&mut self, window: WindowId, to: Vertical) {
        if let Some(target) = self.workspace_on(to) {
            self.move_float(window, self.current, target);
        }
    }

    /// Moves a float one step; false if it is as far as it goes, as one put
    /// against an edge is.
    fn nudge(&mut self, window: WindowId, (dx, dy): (Logical, Logical)) -> bool {
        if self.is_filling(window) {
            return false;
        }
        let Some(mut rect) = self.float_rect(self.current, window) else {
            return false;
        };
        let Some(work) = self.screen_of(self.current).map(|s| s.work) else {
            return false;
        };
        let before = rect.loc;
        // A key leaves it wholly in sight, unlike a drag.
        let step = |v: Logical, by: Logical, low: Logical, high: Logical| match by {
            0 => v,
            1.. => (v + by).min(high.max(v)),
            _ => (v + by).max(low.min(v)),
        };
        let (right, bottom) = (work.right() - rect.size.w, work.bottom() - rect.size.h);
        rect.loc.x = step(rect.loc.x, dx * NUDGE, work.loc.x, right);
        rect.loc.y = step(rect.loc.y, dy * NUDGE, work.loc.y, bottom);
        if let Some(state) = self.windows.get_mut(window) {
            state.put(Spot::of(rect, work));
        }
        rect.loc != before
    }

    /// To the neighbouring monitor, entering from the side it came from.
    fn float_across(&mut self, window: WindowId, side: super::focus::Side) {
        let Some(monitor) = self.neighbour_monitor(side) else {
            return;
        };
        let Some(to) = self.monitors[monitor].active else {
            return;
        };
        let from = self.current;
        let work = self.screen(monitor).work;
        let Some(mut rect) = self.float_rect(from, window) else {
            return;
        };
        let height = self
            .screen_of(from)
            .map_or(0, |s| rect.loc.y - s.work.loc.y);
        rect.loc.x = match side {
            super::focus::Side::Right => work.loc.x,
            _ => work.right() - rect.size.w,
        };
        rect.loc.y = work.loc.y + height;
        if let Some(state) = self.windows.get_mut(window)
            && state.fill.is_none()
        {
            state.spot = Some(Spot::of(rect, work));
        }
        self.move_float(window, from, to);
    }

    /// Gives a float a width, around its middle.
    fn widen(&mut self, window: WindowId, width: Logical) {
        let ws = self.current;
        let (Some(rect), Some(screen)) = (self.float_rect(ws, window), self.screen_of(ws)) else {
            return;
        };
        let work = screen.work;
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        let size = state.limits.clamp(Size {
            w: width.min(work.size.w),
            h: rect.size.h,
        });
        let x = rect.loc.x + (rect.size.w - size.w) / 2;
        let loc = Point { x, y: rect.loc.y };
        state.put(Spot::of(Rect { loc, size }, work));
    }

    fn step_float_width(&mut self, window: WindowId, by: f64) {
        let ws = self.current;
        let (Some(rect), Some(screen)) = (self.float_rect(ws, window), self.screen_of(ws)) else {
            return;
        };
        let least = screen.share_width(self.config.min_width);
        let step = (f64::from(screen.work.size.w) * by) as Logical;
        self.widen(window, rect.size.w.saturating_add(step).max(least));
    }

    fn cycle_float_width(&mut self, window: WindowId) {
        let ws = self.current;
        let (Some(rect), Some(screen)) = (self.float_rect(ws, window), self.screen_of(ws)) else {
            return;
        };
        let widths = self.config.presets.iter().map(|&p| screen.share_width(p));
        let first = widths.clone().next();
        let next = widths.clone().find(|&w| w > rect.size.w).or(first);
        if let Some(width) = next {
            self.widen(window, width);
        }
    }
}
