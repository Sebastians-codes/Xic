//! Where every window is: strip positions and column heights turned into
//! rectangles in global coordinates.

use crate::column::{Column, FULL};
use crate::geom::{Logical, Point, Rect, Size};
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::monitor::MonitorKey;
use crate::strip::Screen;
use crate::workspace::Workspace;
use crate::zoom::Zoom;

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

/// A window that is on screen, as `Placement` has it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sight {
    pub window: WindowId,
    pub rect: Rect,
    /// Its monitor's rectangle.
    pub screen: Rect,
    pub floating: bool,
    pub fullscreen: bool,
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
    let share = column.shares();
    let shared = || windows.clone().enumerate().map(|(row, w)| share(row, w));
    let total: f64 = shared().sum();
    let floor = |share: f64| ((f64::from(free) * share / total).floor() as Logical).max(1);
    let mut left = free - shared().map(floor).sum::<Logical>();
    let mut y = screen.work.loc.y + gaps;
    for (row, window) in windows.enumerate() {
        let extra = Logical::from(left > 0);
        left -= extra;
        let height = floor(share(row, window)) + extra;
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
        let shown = monitor.shows(ws);
        if self.workspaces[ws.0].floating.contains(&window) {
            let rect = self.float_rect(ws, window)?;
            return Some(Placement {
                monitor: monitor.key,
                rect,
                fullscreen: false,
                floating: true,
                on_screen: self.float_in_sight(ws, window, rect, shown, &screen),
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
                    on_screen: tile_in_sight(zoom, shown, &rect, ahead, &screen),
                });
            }
        });
        found
    }

    /// What will be on its monitor of `window` once its view is at rest.
    pub fn resting(&self, window: WindowId) -> Option<Rect> {
        let placed = self.placement(window)?;
        let ws = self.workspace_of(window)?;
        let mut rect = placed.rect;
        if !placed.floating {
            let view = &self.workspaces[ws.0].view;
            rect.loc.x += view.offset - view.target;
        }
        let screen = self.screen_of(ws)?.monitor;
        let left = rect.loc.x.max(screen.loc.x);
        let top = rect.loc.y.max(screen.loc.y);
        let width = rect.right().min(screen.right()) - left;
        let height = rect.bottom().min(screen.bottom()) - top;
        (width > 0 && height > 0).then(|| Rect::new(left, top, width, height))
    }

    /// The window of `ws` lying at a point: floats over tiles, the top one
    /// first, passing over those a fullscreen window hides. Whether it is on
    /// screen is not asked. Goes over the workspace once, however many
    /// windows it has.
    pub fn window_at(&self, ws: WorkspaceId, at: Point) -> Option<WindowId> {
        self.window_where(ws, at, |_| Point::default())
    }

    /// The same with each window where it is `drawn`, on its way to where it
    /// rests: what the overview's small picture of `ws` has at a point,
    /// mapped back to the monitor's places.
    pub fn window_drawn_at(&self, ws: WorkspaceId, at: Point) -> Option<WindowId> {
        let switch = self.switched_by(ws);
        self.window_where(ws, at, |window| {
            let slide = self.windows.get(window).map(|w| w.slide.away);
            let slide = slide.unwrap_or_default();
            Point {
                x: slide.x,
                y: slide.y + switch,
            }
        })
    }

    /// `window_at`, with each window moved by what `moved` says of it.
    fn window_where(
        &self,
        ws: WorkspaceId,
        at: Point,
        moved: impl Fn(WindowId) -> Point,
    ) -> Option<WindowId> {
        let strip = self.workspaces.get(ws.0)?;
        let screen = self.screen_of(ws)?;
        let under = |window: WindowId, r: Rect| {
            let by = moved(window);
            (r.loc.x + by.x..r.right() + by.x).contains(&at.x)
                && (r.loc.y + by.y..r.bottom() + by.y).contains(&at.y)
        };
        let mut floats = strip.floating.iter().rev().copied();
        let float = floats.find(|&w| {
            !self.float_hidden(ws, w) && self.float_rect(ws, w).is_some_and(|r| under(w, r))
        });
        float.or_else(|| {
            let mut found = None;
            each_window(&screen, strip, |window, rect, _| {
                if found.is_none() && under(window, rect) {
                    found = Some(window);
                }
            });
            found
        })
    }

    /// Every window that is on screen, as `placement` has it, going over the
    /// windows once. In the workspaces' order: not the order anything is drawn
    /// in.
    pub fn each_in_sight(&self, mut each: impl FnMut(Sight)) {
        for (index, strip) in self.workspaces.iter().enumerate() {
            let ws = WorkspaceId(index);
            if strip.floating.is_empty() && strip.columns.is_empty() {
                continue;
            }
            let Some(host) = self.host_index(ws) else {
                continue;
            };
            let monitor = &self.monitors[host];
            let (shown, zoom) = (monitor.shows(ws), self.zoom(ws));
            // Neither shown nor in an overview: nothing of it is on screen,
            // unless the pointer carries one of its windows.
            let carries = || strip.floating.iter().any(|&w| self.carried_small_is(w));
            if !shown && zoom.is_none() && !carries() {
                continue;
            }
            let screen = self.screen(host);
            for &window in &strip.floating {
                let seen = |&rect: &Rect| self.float_in_sight(ws, window, rect, shown, &screen);
                if let Some(rect) = self.float_rect(ws, window).filter(seen) {
                    each(Sight {
                        window,
                        rect,
                        screen: screen.monitor,
                        floating: true,
                        fullscreen: false,
                    });
                }
            }
            let ahead = strip.view.offset - strip.view.target;
            each_window(&screen, strip, |window, rect, fullscreen| {
                if tile_in_sight(zoom, shown, &rect, ahead, &screen) {
                    each(Sight {
                        window,
                        rect,
                        screen: screen.monitor,
                        floating: false,
                        fullscreen,
                    });
                }
            });
        }
    }

    /// Whether a float of `ws` lying at `rect` is on screen.
    fn float_in_sight(
        &self,
        ws: WorkspaceId,
        window: WindowId,
        rect: Rect,
        shown: bool,
        screen: &Screen,
    ) -> bool {
        // What the pointer carries is in sight wherever it was taken.
        self.carried_small_is(window)
            || self
                .overview_sees(ws, rect)
                .unwrap_or_else(|| visible(shown, &rect, 0, screen))
                && !self.float_hidden(ws, window)
    }
}

/// Whether a tile is on screen: in the overview's small picture of its
/// workspace, or as `visible` has it.
fn tile_in_sight(
    zoom: Option<Zoom>,
    shown: bool,
    rect: &Rect,
    ahead: Logical,
    screen: &Screen,
) -> bool {
    match zoom {
        Some(zoom) => zoom.rect(*rect).intersects(&screen.monitor),
        None => visible(shown, rect, ahead, screen),
    }
}

/// Shown, and reaching into the monitor either where it is now or, `ahead`
/// pixels further, where the view will rest.
pub(crate) fn visible(shown: bool, rect: &Rect, ahead: Logical, screen: &Screen) -> bool {
    let mut resting = *rect;
    resting.loc.x += ahead;
    shown && (rect.intersects(&screen.monitor) || resting.intersects(&screen.monitor))
}
