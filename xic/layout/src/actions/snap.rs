//! Windows put against an edge of the screen: at the top one takes all of the
//! work area, at a side that half of it. A tile becomes a column there; a
//! float stays one, and has its own place again once it is taken away.

use super::Horizontal;
use crate::column::{Column, Width};
use crate::floating::{Home, Spot, first_size};
use crate::geom::{Logical, Point, Rect, Size};
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::strip::Screen;
use crate::workspace::Workspace;

/// How near an edge of its monitor the pointer puts a window against it.
const NEAR: Logical = 16;
/// The share of the work area half of the screen is.
const HALF: f64 = 0.5;

/// What of the work area a window put against an edge takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    All,
    Half(Horizontal),
}

/// A float the pointer moves about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Dragged {
    pub(super) window: WindowId,
    /// Where the pointer is.
    at: Point,
    /// Where it lay before: its own place, for when it is put against an edge.
    before: Option<Spot>,
}

impl Screen<'_> {
    /// The place `fill` stands for, the same a column there has.
    pub(crate) fn filled(&self, fill: Fill) -> Rect {
        let (gaps, work) = (self.config.gaps, self.work);
        let width = self.share_width(match fill {
            Fill::All => crate::column::FULL,
            Fill::Half(_) => HALF,
        });
        let x = match fill {
            Fill::Half(Horizontal::Right) => work.right() - gaps - width,
            _ => work.loc.x + gaps,
        };
        let height = (work.size.h - 2 * gaps).max(1);
        Rect::new(x, work.loc.y + gaps, width, height)
    }

    /// Where among the columns one half the screen wide goes to be on that
    /// side with no blank beside it, as near as can be to what the view shows
    /// now; and the view that then has it there.
    fn half_among(&self, ws: &Workspace, side: Horizontal) -> (usize, Logical) {
        let (gaps, room) = (self.config.gaps, self.work.size.w);
        let (view, own) = (ws.view.target, self.share_width(HALF) + gaps);
        // Next to it none of the others is alone.
        let widths = ws
            .columns
            .iter()
            .map(|c| self.column_width(c, false) + gaps);
        let all = gaps + own + widths.clone().sum::<Logical>();
        // The strip's length before the column of this index.
        let before = |at: usize| widths.clone().take(at).sum::<Logical>();
        let mut spans = self.spans(ws);
        let last = ws.columns.len();
        match side {
            Horizontal::Left => {
                let first = spans.position(|(x, _)| x >= view).unwrap_or(last);
                let fits = |at: &usize| before(*at) <= all - room;
                let at = (0..=first).rev().find(fits).unwrap_or(0);
                (at, before(at))
            }
            Horizontal::Right => {
                let first = spans.position(|(x, w)| x + w > view + room).unwrap_or(last);
                let ends = |at: usize| gaps + before(at) + own;
                let at = (first..=last).find(|&at| ends(at) >= room).unwrap_or(last);
                (at, ends(at) - room)
            }
        }
    }
}

impl Layout {
    /// What a window the pointer lets go of at this point is to take of the
    /// monitor there, if it is by an edge. Not while the overview shows it.
    fn edge_at(&self, at: Point) -> Option<(WorkspaceId, Fill)> {
        let monitor = self.monitor_over(at)?;
        let (ws, rect) = (monitor.active?, monitor.info.rect);
        if self.zoom(ws).is_some() {
            return None;
        }
        let fill = if at.x < rect.loc.x + NEAR {
            Fill::Half(Horizontal::Left)
        } else if at.x >= rect.right() - NEAR {
            Fill::Half(Horizontal::Right)
        } else if at.y < rect.loc.y + NEAR {
            Fill::All
        } else {
            return None;
        };
        Some((ws, fill))
    }

    /// The place a window let go of at this point is to take by an edge.
    pub(super) fn edge_hint(&self, at: Point) -> Option<Rect> {
        let (ws, fill) = self.edge_at(at)?;
        Some(self.screen_of(ws)?.filled(fill))
    }

    /// Where a float the pointer moves is, while it is by an edge.
    pub(super) fn dragged_at_edge(&self) -> Option<Point> {
        let dragged = self.dragged?;
        self.edge_at(dragged.at).map(|_| dragged.at)
    }

    /// The window the pointer holds over where it may land: a carried tile,
    /// or a float by an edge.
    pub fn hovering(&self) -> Option<WindowId> {
        let float = || self.dragged_at_edge().and(self.dragged);
        self.carried().or_else(|| float().map(|d| d.window))
    }

    /// Docks the window the pointer carried by an edge there; false where it
    /// is by none.
    pub(super) fn drop_at_edge(&mut self, window: WindowId, at: Point) -> bool {
        let Some((to, fill)) = self.edge_at(at) else {
            return false;
        };
        let Some(from) = self.workspace_of(window) else {
            return false;
        };
        let home = self.windows.get(window).and_then(|s| s.home);
        let lifted_from = self.carried_from();
        self.forget_carry(window);
        let source = &mut self.workspaces[from.0];
        source.remove_window(window);
        source.float_focus.take_if(|w| *w == window);
        match fill {
            Fill::All => self.dock_whole(window, to, home.filter(|_| lifted_from == Some(to))),
            Fill::Half(side) => self.dock_half(window, to, side),
        }
        self.focus_workspace(to);
        true
    }

    /// A column pinned to full width, where the window came from if that was
    /// here.
    fn dock_whole(&mut self, window: WindowId, to: WorkspaceId, home: Option<Home>) {
        let strip = &mut self.workspaces[to.0];
        let at = home.and_then(|h| strip.column_for(h));
        let column = Column {
            pinned: true,
            ..Column::new(window)
        };
        match at {
            Some(at) => strip.insert(at, column),
            None => strip.insert_after_focus(column),
        }
    }

    fn dock_half(&mut self, window: WindowId, to: WorkspaceId, side: Horizontal) {
        let Some(screen) = self.screen_of(to) else {
            return;
        };
        let (at, view) = screen.half_among(&self.workspaces[to.0], side);
        let strip = &mut self.workspaces[to.0];
        let column = Column {
            width: Width::User(HALF),
            ..Column::new(window)
        };
        strip.insert(at, column);
        strip.view.put(view, side == Horizontal::Right);
    }

    /// The pointer, at `at`, has moved a float.
    pub(super) fn drag_float(&mut self, window: WindowId, rect: Rect, at: Point) {
        let had = self.dragged.filter(|d| d.window == window);
        let spot = self.windows.get(window).and_then(|s| s.spot);
        self.place_floating(window, rect, Some(at));
        self.dragged = self.is_floating(window).then_some(Dragged {
            window,
            at,
            before: had.map_or(spot, |d| d.before),
        });
    }

    /// The pointer lets go of a float it moved.
    pub(super) fn drop_dragged(&mut self, window: WindowId, rect: Rect, at: Point) {
        self.drag_float(window, rect, at);
        let Some(dragged) = self.dragged.take() else {
            return;
        };
        if let Some((_, fill)) = self.edge_at(at)
            && let Some(state) = self.windows.get_mut(window)
        {
            state.spot = dragged.before.or(state.spot);
            state.fill = Some(fill);
        }
    }

    pub(super) fn fill_floating(&mut self, window: WindowId, to: Option<Fill>) {
        self.set_floating(window, true);
        if self.is_floating(window)
            && let Some(state) = self.windows.get_mut(window)
        {
            state.fill = to;
        }
    }

    /// A float takes all of the work area, or has its own place back.
    pub(super) fn toggle_filled(&mut self, window: WindowId) {
        if let Some(state) = self.windows.get_mut(window) {
            let whole = state.fill == Some(Fill::All);
            state.fill = (!whole).then_some(Fill::All);
        }
    }

    /// Whether a float has been put against an edge.
    pub(super) fn is_filling(&self, window: WindowId) -> bool {
        self.windows.get(window).is_some_and(|s| s.fill.is_some())
    }

    /// The size a tile has once it is taken out of the strip to float: the
    /// one it floated with last, else at most a share of the screen.
    pub fn float_size(&self, window: WindowId) -> Option<Size> {
        let ws = self.workspace_of(window)?;
        let state = self.windows.get(window)?;
        let had = self.placement(window).filter(|p| !p.floating)?.rect.size;
        let work = self.screen_of(ws)?.work;
        Some(match state.spot {
            Some(spot) => spot.rect(work, state.limits).size,
            None => state.limits.clamp(first_size(had, work)),
        })
    }

    /// The size a float put against an edge has once it is taken from there.
    pub fn loose_size(&self, window: WindowId) -> Option<Size> {
        let state = self.windows.get(window).filter(|s| s.fill.is_some())?;
        let ws = self
            .workspace_of(window)
            .filter(|_| self.is_floating(window))?;
        let work = self.screen_of(ws)?.work;
        Some(state.spot?.rect(work, state.limits).size)
    }
}
