//! A tile the pointer carries: lifted out of the strip, floating under the
//! pointer until it is dropped between two columns or into one, and the hint
//! that shows where that is.

use super::Horizontal;
use crate::arrange::joined;
use crate::column::{Column, Width};
use crate::floating::Spot;
use crate::geom::{Logical, Point, Rect};
use crate::model::{Layout, WindowId, WorkspaceId};

/// How near a monitor's side the pointer scrolls the strip from.
const EDGE: Logical = 48;
/// The width of the hint for a column of its own.
const BAR: Logical = 40;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Carried {
    pub window: WindowId,
    /// The workspace it was lifted from.
    from: WorkspaceId,
    /// How far that strip was scrolled then.
    view: Logical,
    /// Where the pointer is.
    at: Point,
    /// Where it floated before it was last docked, to float there again.
    before: Option<Spot>,
    /// Taken from the overview: drawn here, small, under the pointer.
    small: Option<Rect>,
    /// It was a float when taken, and stays one.
    float: bool,
}

/// Where a carried window would land.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Slot {
    /// A column of its own, before the column of this index.
    Column(usize),
    /// Into that column, at this row.
    Stack(usize, usize),
}

impl Layout {
    /// The window the pointer has lifted out of the strip.
    pub fn carried(&self) -> Option<WindowId> {
        self.carried.map(|c| c.window)
    }

    /// The workspace the carried window was lifted from.
    pub(super) fn carried_from(&self) -> Option<WorkspaceId> {
        self.carried.map(|c| c.from)
    }

    /// Whether the pointer carries this window across the overview.
    pub(crate) fn carried_small_is(&self, window: WindowId) -> bool {
        self.carried
            .is_some_and(|c| c.window == window && c.small.is_some())
    }

    /// The window the pointer carries across the overview, with where it is
    /// at full size and where it is drawn instead, both in global places.
    pub fn carried_small(&self) -> Option<(WindowId, Rect, Rect)> {
        let carried = self.carried?;
        let drawn = carried.small?;
        let full = self.placement(carried.window)?.rect;
        Some((carried.window, full, drawn))
    }

    pub(super) fn carry(&mut self, window: WindowId, rect: Rect, at: Point) {
        let had = self.carried.filter(|c| c.window == window);
        let (from, view, before, float, small) = match had {
            Some(c) => (c.from, c.view, c.before, c.float, c.small.is_some()),
            None => {
                let Some(from) = self.workspace_of(window) else {
                    return;
                };
                let view = self.workspaces[from.0].view.target;
                let spot = self.windows.get(window).and_then(|s| s.spot);
                let float = self.is_floating(window);
                (from, view, spot, float, self.zoom(from).is_some())
            }
        };
        // Across the overview it stays on its workspace, and only where it is
        // drawn moves.
        if small && had.is_none() && !float {
            // A float of its own size, as it was in the strip.
            let size = self.placement(window).map(|p| p.rect.size);
            self.set_floating(window, true);
            let work = self.screen_of(from).map(|s| s.work);
            let state = self.windows.get_mut(window);
            if let (Some(size), Some(work), Some(state)) = (size, work, state) {
                state.spot = Some(Spot::of(Rect { size, ..work }, work));
            }
        } else if !small {
            self.place_floating(window, rect, Some(at));
        }
        // With no monitor nothing lifts.
        if self.is_floating(window) {
            self.carried = Some(Carried {
                window,
                from,
                view,
                at,
                before,
                small: small.then_some(rect),
                float,
            });
        }
    }

    /// Lets go of the carried window where the pointer is.
    pub(super) fn drop_carried(&mut self, window: WindowId, at: Point) {
        if self.carried() != Some(window) {
            return;
        }
        let float = self.carried.is_some_and(|c| c.float);
        if !float && self.drop_at_edge(window, at) {
            return;
        }
        let Some((to, slot, point)) = self.slot_at(at) else {
            return self.put_back(window);
        };
        if float {
            return self.drop_float(window, to, at, point);
        }
        let Some(from) = self.workspace_of(window) else {
            return;
        };
        let home = self.windows.get(window).and_then(|s| s.home);
        let width = home.map_or(Width::Auto, |h| h.width);
        self.forget_carry(window);
        let source = &mut self.workspaces[from.0];
        source.floating.retain(|&w| w != window);
        if source.float_focus == Some(window) {
            source.float_focus = None;
        }
        let strip = &mut self.workspaces[to.0];
        match slot {
            Slot::Column(at) => {
                let mut column = Column::new(window);
                column.width = width;
                strip.columns.insert(at, column);
                strip.focus = at;
            }
            Slot::Stack(c, row) => {
                let column = &mut strip.columns[c];
                column.windows.insert(row, window);
                column.focus = row;
                strip.focus = c;
            }
        }
        strip.float_focus = None;
        strip.view.follow();
        self.focus_workspace(to);
    }

    /// Lets go of a float carried across the overview: onto a workspace, at
    /// the place of it the pointer is on.
    fn drop_float(&mut self, window: WindowId, to: WorkspaceId, at: Point, point: Point) {
        let Some((_, full, drawn)) = self.carried_small() else {
            return;
        };
        let (Some(from), Some(work)) = (
            self.workspace_of(window),
            self.screen_of(to).map(|s| s.work),
        ) else {
            return;
        };
        self.carried = None;
        // The pointer keeps its place on the window.
        let back = |to: Logical, grabbed: Logical| {
            let scale = f64::from(drawn.size.w.max(1)) / f64::from(full.size.w.max(1));
            to - (f64::from(grabbed) / scale).round() as Logical
        };
        let loc = Point {
            x: back(point.x, at.x - drawn.loc.x),
            y: back(point.y, at.y - drawn.loc.y),
        };
        if from != to {
            self.move_float(window, from, to);
        }
        if let Some(state) = self.windows.get_mut(window)
            && state.fill.is_none()
        {
            state.spot = Some(Spot::of(Rect { loc, ..full }, work));
        }
        self.workspaces[to.0].focus_float(window);
        self.focus_workspace(to);
    }

    /// The carried window goes back where it was lifted from.
    pub(super) fn put_back(&mut self, window: WindowId) {
        let Some(carried) = self.carried.filter(|c| c.window == window) else {
            return;
        };
        self.send_back(window, carried.from);
        if carried.float {
            self.forget_carry(window);
            return;
        }
        self.set_floating(window, false);
        // The strip is scrolled as before: what kept the neighbours still
        // while it was out would now scroll them by its width.
        let view = &mut self.workspaces[carried.from.0].view;
        view.restore(carried.view);
    }

    /// Takes a float that went to another monitor's workspace to `to` again,
    /// and the focus with it if it had that.
    fn send_back(&mut self, window: WindowId, to: WorkspaceId) {
        let Some(on) = self.workspace_of(window).filter(|&on| on != to) else {
            return;
        };
        let source = &mut self.workspaces[on.0];
        source.floating.retain(|&w| w != window);
        let focused = source.float_focus == Some(window);
        if focused {
            source.float_focus = None;
        }
        self.workspaces[to.0].floating.push(window);
        if focused {
            self.workspaces[to.0].focus_float(window);
            self.focus_workspace(to);
        }
    }

    /// Ends carrying a window, which then floats or docks like any other; its
    /// place as a float is what it was.
    pub(super) fn forget_carry(&mut self, window: WindowId) {
        let Some(carried) = self.carried.take_if(|c| c.window == window) else {
            return;
        };
        if let Some(state) = self.windows.get_mut(window) {
            state.spot = carried.before;
        }
    }

    /// The carried window stays a float, where it is.
    pub(super) fn keep_floating(&mut self, window: WindowId) {
        self.carried.take_if(|c| c.window == window);
    }

    /// The workspace and place in its strip that a point is over, and the
    /// point of that workspace it is: another where the overview draws it.
    fn slot_at(&self, at: Point) -> Option<(WorkspaceId, Slot, Point)> {
        let shown = self.monitor_over(at)?.active?;
        let (ws, at) = match self.zoom(shown) {
            Some(_) => self.overview_hit(at)?,
            None => (shown, at),
        };
        let screen = self.screen_of(ws)?;
        let strip = &self.workspaces[ws.0];
        let gaps = self.config.gaps;
        let spans = screen.spans(strip).zip(&strip.columns);
        for (c, ((x, width), column)) in spans.enumerate() {
            let left = screen.work.loc.x + x - strip.view.offset;
            if at.x < left + width / 4 {
                return Some((ws, Slot::Column(c), at));
            }
            if at.x >= left + width + gaps {
                continue;
            }
            if at.x >= left + width - width / 4 || column.fullscreen {
                return Some((ws, Slot::Column(c + 1), at));
            }
            let below = |&&w: &&WindowId| {
                let rect = self.placement(w).map(|p| p.rect);
                rect.is_some_and(|r| r.loc.y + r.size.h / 2 < at.y)
            };
            let row = column.windows.iter().filter(below).count();
            return Some((ws, Slot::Stack(c, row), at));
        }
        Some((ws, Slot::Column(strip.columns.len()), at))
    }

    /// Where the window the pointer holds would land, to show it: a bar
    /// between two columns, or the place it would have in one or by an edge.
    pub fn drop_hint(&self) -> Option<Rect> {
        let Some(carried) = self.carried else {
            return self.edge_hint(self.dragged_at_edge()?);
        };
        if let Some(edge) = self.edge_hint(carried.at).filter(|_| !carried.float) {
            return Some(edge);
        }
        let (ws, slot, _) = self.slot_at(carried.at)?;
        let screen = self.screen_of(ws)?;
        let strip = &self.workspaces[ws.0];
        let (gaps, work) = (self.config.gaps, screen.work);
        let hint = match slot {
            Slot::Column(c) => {
                let mut spans = screen.spans(strip);
                let before = c.checked_sub(1).and_then(|c| screen.spans(strip).nth(c));
                let boundary = match spans.nth(c) {
                    Some((x, _)) => x - gaps / 2,
                    None => before.map_or(work.size.w / 2, |(x, w)| x + w + gaps / 2),
                };
                let x = work.loc.x + boundary - strip.view.offset - BAR / 2;
                let x = x.clamp(work.loc.x, work.right() - BAR);
                let height = work.size.h - 2 * gaps;
                Some(Rect::new(x, work.loc.y + gaps, BAR, height.max(1)))
            }
            Slot::Stack(c, row) => joined(&screen, strip, c, row, carried.window),
        }?;
        Some(self.zoom(ws).map_or(hint, |zoom| zoom.rect(hint)))
    }

    /// The side of its monitor the carrying pointer is at, where the strip has
    /// more to show there.
    pub fn carry_edge(&self) -> Option<Horizontal> {
        let at = self.carried.filter(|c| c.small.is_none())?.at;
        let monitor = self.monitor_over(at)?;
        let rect = monitor.info.rect;
        let side = if at.x < rect.loc.x + EDGE {
            Horizontal::Left
        } else if at.x >= rect.right() - EDGE {
            Horizontal::Right
        } else {
            return None;
        };
        self.hidden_column(monitor.active?, side).map(|_| side)
    }

    /// The nearest column not wholly in sight on one side.
    fn hidden_column(&self, ws: WorkspaceId, side: Horizontal) -> Option<usize> {
        let screen = self.screen_of(ws)?;
        let strip = &self.workspaces[ws.0];
        let view = strip.view.target;
        let spans = screen.spans(strip).enumerate();
        match side {
            Horizontal::Left => spans.filter(|&(_, (x, _))| x < view).last(),
            Horizontal::Right => {
                let mut past = spans.filter(|&(_, (x, w))| x + w > view + screen.work.size.w);
                past.next()
            }
        }
        .map(|(c, _)| c)
    }

    /// Scrolls the strip under the carried window a column further.
    pub(super) fn scroll_carried(&mut self) {
        let (Some(side), Some(carried)) = (self.carry_edge(), self.carried) else {
            return;
        };
        let Some(ws) = self.monitor_over(carried.at).and_then(|m| m.active) else {
            return;
        };
        let Some(column) = self.hidden_column(ws, side) else {
            return;
        };
        let strip = &mut self.workspaces[ws.0];
        strip.focus = column;
        strip.view.follow();
    }
}
