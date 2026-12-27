//! Floating windows: where each one is relative to its work area, how that is
//! kept in reach on whatever screen shows it, and moving one between a
//! workspace's strip and the floats above it.

use crate::column::{Column, Width};
use crate::geom::{Logical, Point, Rect, Size};
use crate::model::WindowId;
use crate::workspace::Workspace;

/// How much of a float stays on its work area, so it can be taken hold of.
pub(crate) const REACH: Logical = 64;
/// A window floated for the first time takes at most this share of the work
/// area, keeping the size it had if that is smaller.
const FIRST: (f64, f64) = (0.6, 0.7);

/// No size a client names counts for more: far past any screen, and small
/// enough that places and steps on it cannot overflow.
const MOST: Logical = 1 << 16;

/// A place on a work area of size `area`, near enough to be taken hold of.
fn in_reach(at: Point, size: Size, area: Size) -> Point {
    Point {
        x: at
            .x
            .clamp(REACH.saturating_sub(size.w).min(0), (area.w - REACH).max(0)),
        y: at.y.clamp(0, (area.h - REACH).max(0)),
    }
}

/// A client's size, within bounds.
pub(crate) fn bounded(size: Size) -> Size {
    Size {
        w: size.w.min(MOST),
        h: size.h.min(MOST),
    }
}

/// Where a float was put: relative to the work area, whose size then tells
/// whether it is still on the screen it was put on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spot {
    pub at: Point,
    pub size: Size,
    pub area: Size,
    /// A dialog the user has not moved or sized keeps to the middle.
    pub centred: Option<Centred>,
    /// The right and lower edge, on the work area, that a drag of the sides
    /// across from them left where they were.
    pub far: (Option<Logical>, Option<Logical>),
    /// The largest that answers that drag.
    pub asked: Size,
}

/// What a float that keeps to the middle was last put there by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Centred {
    /// The size its client made it, which may not fit.
    pub wanted: Size,
    /// The size its parent had, where they were together.
    pub over: Option<Size>,
}

/// What a client will take for a size; 0 is no limit.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Limits {
    pub min: Size,
    pub max: Size,
}

impl Limits {
    /// The minimum wins over a maximum below it.
    pub fn clamp(&self, size: Size) -> Size {
        let axis = |v: Logical, min: Logical, max: Logical| {
            let v = if max > 0 { v.min(max) } else { v };
            v.max(min).max(1)
        };
        Size {
            w: axis(size.w, self.min.w, self.max.w),
            h: axis(size.h, self.min.h, self.max.h),
        }
    }
}

impl Spot {
    /// A rectangle of the global space, kept in reach of `work`.
    pub fn of(rect: Rect, work: Rect) -> Spot {
        let size = rect.size;
        let x = rect.loc.x.saturating_sub(work.loc.x);
        let y = rect.loc.y.saturating_sub(work.loc.y);
        Spot::on(Point { x, y }, size, work.size)
    }

    /// A place on a work area of size `area`, kept in reach.
    pub fn on(at: Point, size: Size, area: Size) -> Spot {
        Spot {
            at: in_reach(at, size, area),
            size,
            area,
            centred: None,
            far: (None, None),
            asked: size,
        }
    }

    /// Where it lies when its client's picture is `drawn` large: a far edge
    /// stays where it is however much less than asked that is.
    pub fn lying(self, drawn: Size) -> Spot {
        let along = |at, far: Option<Logical>, asked, had: Logical| {
            far.map_or(at, |far| far.saturating_sub(had.min(asked)))
        };
        let at = Point {
            x: along(self.at.x, self.far.0, self.size.w, drawn.w),
            y: along(self.at.y, self.far.1, self.size.h, drawn.h),
        };
        // It stays in reach, as what it is asked to be.
        let at = in_reach(at, self.size, self.area);
        Spot { at, ..self }
    }

    pub fn centred(size: Size, over: Rect, work: Rect) -> Spot {
        let x = over.loc.x + (over.size.w - size.w) / 2;
        let y = over.loc.y + (over.size.h - size.h) / 2;
        let inside = |v: Logical, len: Logical, start: Logical, room: Logical| {
            v.min(start + room - len).max(start)
        };
        let rect = Rect::new(
            inside(x, size.w, work.loc.x, work.size.w),
            inside(y, size.h, work.loc.y, work.size.h),
            size.w,
            size.h,
        );
        Spot::of(rect, work)
    }

    /// Where it is shown on `work`. On a work area of another size than it was
    /// put on, it is wholly inside, smaller if need be and the client allows.
    pub fn rect(&self, work: Rect, limits: Limits) -> Rect {
        let (mut at, mut size) = (self.at, self.size);
        if self.area != work.size {
            size = limits.clamp(Size {
                w: size.w.min(work.size.w),
                h: size.h.min(work.size.h),
            });
            at.x = at.x.min(work.size.w - size.w).max(0);
            at.y = at.y.min(work.size.h - size.h).max(0);
        }
        Rect::new(work.loc.x + at.x, work.loc.y + at.y, size.w, size.h)
    }
}

/// The size a tiled window of size `had` floats at the first time.
pub(crate) fn first_size(had: Size, work: Rect) -> Size {
    let most = |len: Logical, share: f64| (f64::from(len) * share) as Logical;
    Size {
        w: had.w.min(most(work.size.w, FIRST.0)),
        h: had.h.min(most(work.size.h, FIRST.1)),
    }
}

/// Where a floated window came from in the strip.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Home {
    /// A window it shared its column with, and its row there.
    stacked: Option<(WindowId, usize)>,
    pub(crate) left: Option<WindowId>,
    right: Option<WindowId>,
    /// Its column and its row then, to tell the order of several.
    pub(crate) at: (usize, usize),
    pub(crate) width: Width,
    pub(crate) pinned: bool,
}

impl Home {
    /// Whether it was all of the work area that it had there.
    pub(crate) fn fills(&self) -> bool {
        self.pinned && self.stacked.is_none()
    }
}

impl Workspace {
    fn column_of(&self, window: WindowId) -> Option<usize> {
        self.columns
            .iter()
            .position(|c| c.windows.contains(&window))
    }

    /// Where a tiled window is in the strip, to find back there.
    pub(crate) fn home_of(&self, window: WindowId) -> Option<Home> {
        let c = self.column_of(window)?;
        let beside = |at: Option<usize>| at.and_then(|at| self.columns.get(at)?.focused());
        let column = &self.columns[c];
        let row = column.windows.iter().position(|&w| w == window)?;
        let sibling = column.windows.iter().find(|&&w| w != window);
        Some(Home {
            stacked: sibling.map(|&w| (w, row)),
            left: beside(c.checked_sub(1)),
            right: beside(Some(c + 1)),
            at: (c, row),
            width: column.width,
            pinned: column.pinned,
        })
    }

    /// Lifts a tiled window out of the strip onto the floats. Had it the
    /// focus, it keeps it.
    pub(crate) fn lift(&mut self, window: WindowId) -> Option<Home> {
        let home = self.home_of(window)?;
        let c = self.column_of(window)?;
        let focused = self.focused_window() == Some(window);
        if c == self.focus {
            self.view.follow();
        }
        if self.columns[c].remove(home.at.1) {
            self.take(c);
        }
        self.floating.push(window);
        if focused {
            self.float_focus = Some(window);
        }
        Some(home)
    }

    /// Puts a float back into the strip, next to where it came from if that is
    /// still here, else right of the focused column. A float that had the
    /// focus keeps it.
    pub(crate) fn dock(&mut self, window: WindowId, home: Option<Home>, fullscreen: bool) {
        let Some(at) = self.floating.iter().position(|&w| w == window) else {
            return;
        };
        self.floating.remove(at);
        let focused = self.float_focus == Some(window);
        let stacked = home.and_then(|h| h.stacked);
        let stack = stacked.and_then(|(w, row)| Some((self.column_of(w)?, row)));
        let stack = stack.filter(|&(c, _)| !fullscreen && !self.columns[c].fullscreen);
        let c = match stack {
            Some((c, row)) => {
                let column = &mut self.columns[c];
                let row = row.min(column.windows.len());
                column.windows.insert(row, window);
                if focused {
                    column.focus = row;
                } else if column.focus >= row {
                    column.focus += 1;
                }
                c
            }
            None => self.dock_column(window, home, fullscreen),
        };
        if focused {
            self.focus = c;
            self.float_focus = None;
        }
        self.view.follow();
    }

    /// Where a column of its own goes that was lifted from `home`, if that is
    /// still here.
    pub(crate) fn column_for(&self, home: Home) -> Option<usize> {
        let after = home.left.and_then(|w| Some(self.column_of(w)? + 1));
        after.or_else(|| self.column_of(home.right?))
    }

    /// Whether anything of what was around it there is still here.
    pub(crate) fn has_place_for(&self, home: &Home) -> bool {
        let stacked = home.stacked.and_then(|(w, _)| self.column_of(w));
        stacked.is_some() || self.column_for(*home).is_some()
    }

    /// A column of its own for a docked window; focus stays where it is.
    fn dock_column(&mut self, window: WindowId, home: Option<Home>, fullscreen: bool) -> usize {
        let next = (self.focus + 1).min(self.columns.len());
        let at = home.and_then(|h| self.column_for(h)).unwrap_or(next);
        let mut column = Column::new(window);
        column.fullscreen = fullscreen;
        if let Some(home) = home {
            (column.width, column.pinned) = (home.width, home.pinned);
        }
        if at <= self.focus && !self.columns.is_empty() {
            self.focus += 1;
        }
        self.columns.insert(at, column);
        at
    }

    /// Whether the strip has the focus on a fullscreen column: that lies over
    /// the floats and the top layer.
    pub fn strip_fullscreen(&self) -> bool {
        self.focused_column().is_some_and(|c| c.fullscreen())
    }

    /// Gives the focus to a window, if it is here.
    pub(crate) fn return_to(&mut self, window: WindowId) {
        if self.floating.contains(&window) {
            return self.focus_float(window);
        }
        if let Some(c) = self.column_of(window) {
            let column = &mut self.columns[c];
            let row = column.windows.iter().position(|&w| w == window);
            column.focus = row.unwrap_or(column.focus);
            (self.focus, self.float_focus) = (c, None);
            self.view.follow();
        }
    }

    /// The topmost last.
    pub(crate) fn raise(&mut self, window: WindowId) {
        if let Some(at) = self.floating.iter().position(|&w| w == window) {
            self.floating.remove(at);
            self.floating.push(window);
        }
    }

    pub(crate) fn focus_float(&mut self, window: WindowId) {
        self.raise(window);
        self.float_focus = Some(window);
    }

    /// The focus is on a float that is here, and on one if there is nothing
    /// else.
    pub(crate) fn settle_focus(&mut self) {
        if self
            .float_focus
            .is_some_and(|w| !self.floating.contains(&w))
        {
            self.float_focus = None;
        }
        if self.float_focus.is_none() && self.columns.is_empty() {
            self.float_focus = self.floating.last().copied();
        }
    }
}
