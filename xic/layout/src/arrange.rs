//! Where every window is: strip positions and column heights turned into
//! rectangles in global coordinates.

use crate::column::{Column, FULL};
use crate::geom::{Logical, Rect, Size};
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::monitor::MonitorKey;
use crate::strip::Screen;
use crate::workspace::Workspace;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub monitor: MonitorKey,
    pub rect: Rect,
    pub fullscreen: bool,
    /// It lies above the strip and doesn't scroll with it.
    pub floating: bool,
    /// Its workspace is shown and the rectangle reaches into the monitor.
    pub on_screen: bool,
}

/// Rows share the column's height by their shares; the first ones take the
/// leftover pixels.
fn rows(
    screen: &Screen,
    column: &Column,
    windows: impl Iterator<Item = WindowId> + Clone,
    mut each: impl FnMut(WindowId, Logical, Logical),
) {
    if column.fullscreen {
        let m = screen.monitor;
        windows.for_each(|w| each(w, m.loc.y, m.size.h));
        return;
    }
    let gaps = screen.config.gaps;
    let free = free_height(screen, windows.clone().count());
    let total: f64 = windows.clone().map(|w| column.share(w)).sum();
    let floor = |w| ((f64::from(free) * column.share(w) / total).floor() as Logical).max(1);
    let mut left = free - windows.clone().map(floor).sum::<Logical>();
    let mut y = screen.work.loc.y + gaps;
    for window in windows {
        let extra = Logical::from(left > 0);
        left -= extra;
        let height = floor(window) + extra;
        each(window, y, height);
        y += height + gaps;
    }
}

/// The height `rows` of a column have between them, gaps aside.
fn free_height(screen: &Screen, rows: usize) -> Logical {
    let count = rows as Logical;
    (screen.work.size.h - screen.config.gaps * (count + 1)).max(count)
}

/// Every tiled window of a workspace with its rectangle and fullscreen state.
pub(crate) fn each_window(
    screen: &Screen,
    ws: &Workspace,
    mut each: impl FnMut(WindowId, Rect, bool),
) {
    for ((x, width), column) in screen.spans(ws).zip(&ws.columns) {
        let left = screen.work.loc.x + x - ws.view.offset;
        let windows = column.windows.iter().copied();
        rows(screen, column, windows, |window, y, height| {
            each(window, Rect::new(left, y, width, height), column.fullscreen);
        });
    }
}

/// Where `window` would lie as row `row` of the column of this index, by the
/// same rules `each_window` places it once it is there.
pub(crate) fn joined(
    screen: &Screen,
    ws: &Workspace,
    index: usize,
    row: usize,
    window: WindowId,
) -> Option<Rect> {
    let column = ws.columns.get(index)?;
    // With two windows it is not alone on its workspace.
    let width = screen.column_width(column, false);
    let (x, _) = screen.spans(ws).nth(index)?;
    let left = screen.work.loc.x + x - ws.view.offset;
    let (above, below) = column.windows.split_at_checked(row)?;
    let windows = above.iter().chain([&window]).chain(below).copied();
    let mut found = None;
    rows(screen, column, windows, |w, y, height| {
        if w == window {
            found = Some(Rect::new(left, y, width, height));
        }
    });
    found
}

impl Layout {
    /// The size a window opened now would get; `None` with no monitor.
    pub fn new_window_size(&self) -> Option<Size> {
        let screen = self.screen_of(self.current)?;
        let alone = self.workspaces[self.current.0].columns.is_empty();
        let share = if alone {
            FULL
        } else {
            self.config.default_width
        };
        let width = screen.share_width(share);
        let height = (screen.work.size.h - 2 * screen.config.gaps).max(1);
        Some(Size {
            w: width,
            h: height,
        })
    }

    /// The size one opened now to cover its monitor would get.
    pub fn new_fullscreen_size(&self) -> Option<Size> {
        Some(self.screen_of(self.current)?.monitor.size)
    }

    /// `None` for unknown windows, or with no monitor connected.
    pub fn placement(&self, window: WindowId) -> Option<Placement> {
        let ws = self.workspace_of(window)?;
        let monitor = &self.monitors[self.host_index(ws)?];
        let screen = self.screen_of(ws)?;
        if self.workspaces[ws.0].floating.contains(&window) {
            let rect = self.float_rect(ws, window)?;
            return Some(Placement {
                monitor: monitor.key,
                rect,
                fullscreen: false,
                floating: true,
                // What the pointer carries is in sight wherever it was taken.
                on_screen: self.carried_small_is(window)
                    || self
                        .overview_sees(ws, rect)
                        .unwrap_or_else(|| visible(monitor.active, ws, &rect, 0, &screen))
                        && !self.float_hidden(ws, window),
            });
        }
        let mut found = None;
        let view = &self.workspaces[ws.0].view;
        let ahead = view.offset - view.target;
        let zoom = self.zoom(ws);
        each_window(&screen, &self.workspaces[ws.0], |w, rect, fullscreen| {
            if w == window {
                found = Some(Placement {
                    monitor: monitor.key,
                    rect,
                    fullscreen,
                    floating: false,
                    on_screen: match zoom {
                        Some(zoom) => zoom.rect(rect).intersects(&screen.monitor),
                        None => visible(monitor.active, ws, &rect, ahead, &screen),
                    },
                });
            }
        });
        found
    }
}

/// Shown, and reaching into the monitor either where it is now or, `ahead`
/// pixels further, where the view will rest.
pub(crate) fn visible(
    active: Option<WorkspaceId>,
    ws: WorkspaceId,
    rect: &Rect,
    ahead: Logical,
    screen: &Screen,
) -> bool {
    let mut resting = *rect;
    resting.loc.x += ahead;
    active == Some(ws) && (rect.intersects(&screen.monitor) || resting.intersects(&screen.monitor))
}
