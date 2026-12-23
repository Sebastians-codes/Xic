//! Sizes the pointer gives: a tiled window's column width and its height in
//! a stack, and giving them back.

use super::{Horizontal, Vertical};
use crate::arrange::each_window;
use crate::column::{FULL, Width};
use crate::floating::{Spot, first_size};
use crate::geom::{Logical, Rect, Size};
use crate::model::{Layout, WindowId, WorkspaceId};

/// Rows are not made lower than this by the pointer, where there is room.
const LOWEST: Logical = 40;

/// A rectangle of `size` around the middle of `over`.
fn centred(size: Size, over: Rect) -> Rect {
    let x = over.loc.x + (over.size.w - size.w) / 2;
    let y = over.loc.y + (over.size.h - size.h) / 2;
    Rect::new(x, y, size.w, size.h)
}

impl Layout {
    /// The workspace, column and row of a tiled window.
    fn tile_of(&self, window: WindowId) -> Option<(WorkspaceId, usize, usize)> {
        let ws = self.workspace_of(window)?;
        let columns = &self.workspaces[ws.0].columns;
        columns.iter().enumerate().find_map(|(c, column)| {
            let row = column.windows.iter().position(|&w| w == window)?;
            Some((ws, c, row))
        })
    }

    pub(super) fn resize_tiled(
        &mut self,
        window: WindowId,
        width: Option<(Horizontal, Logical)>,
        height: Option<(Vertical, Logical)>,
    ) {
        let Some((ws, c, row)) = self.tile_of(window) else {
            return;
        };
        // Taken out to be written; put back below.
        let mut heights = std::mem::take(&mut self.spare);
        heights.clear();
        let Some(screen) = self.screen_of(ws) else {
            return;
        };
        let strip = &self.workspaces[ws.0];
        let column = &strip.columns[c];
        if column.fullscreen {
            return;
        }
        let before = screen.column_width(column, strip.is_alone());
        let width = width.map(|(edge, px)| {
            let share = screen.share_of(px).clamp(self.config.min_width, FULL);
            (edge, share, screen.share_width(share))
        });
        // The heights as they are now, then the two the edge is between.
        let other = height.and_then(|(edge, _)| match edge {
            Vertical::Up => row.checked_sub(1),
            Vertical::Down => Some(row + 1).filter(|&r| r < column.windows.len()),
        });
        if let (Some((_, px)), Some(other)) = (height, other) {
            each_window(&screen, strip, |w, rect, _| {
                if column.windows.contains(&w) {
                    heights.push((w, f64::from(rect.size.h)));
                }
            });
            let pair = (heights[row].1 + heights[other].1) as Logical;
            let lowest = LOWEST.min(pair / 2).max(1);
            let px = px.clamp(lowest, (pair - lowest).max(lowest));
            heights[row].1 = f64::from(px);
            heights[other].1 = f64::from(pair - px);
        }
        let strip = &mut self.workspaces[ws.0];
        let column = &mut strip.columns[c];
        if !heights.is_empty() {
            std::mem::swap(&mut column.heights, &mut heights);
        }
        self.spare = heights;
        if let Some((edge, share, after)) = width {
            column.width = Width::User(share);
            column.pinned = false;
            if edge == Horizontal::Left {
                strip.view.target += after - before;
            }
        }
        // Where the pointer put it: the view does not follow, nothing glides.
        strip.view.held = true;
        strip.view.stay();
    }

    pub(super) fn size_floating(
        &mut self,
        window: WindowId,
        rect: Rect,
        from: (Option<Horizontal>, Option<Vertical>),
    ) {
        let Some(ws) = self.workspace_of(window) else {
            return;
        };
        let Some(work) = self.screen_of(ws).map(|s| s.work) else {
            return;
        };
        if !self.is_floating(window) {
            return;
        }
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        let size = state.limits.clamp(rect.size);
        let mut loc = rect.loc;
        if from.0 == Some(Horizontal::Left) {
            loc.x = rect.right().saturating_sub(size.w);
        }
        if from.1 == Some(Vertical::Up) {
            loc.y = rect.bottom().saturating_sub(size.h);
        }
        let mut spot = Spot::of(Rect { loc, size }, work);
        let far = |held: bool, end: i32, start: i32| held.then_some(end.saturating_sub(start));
        spot.far = (
            far(from.0 == Some(Horizontal::Left), rect.right(), work.loc.x),
            far(from.1 == Some(Vertical::Up), rect.bottom(), work.loc.y),
        );
        state.spot = Some(spot);
        // It is that at once: the pointer says each step.
        state.slide = Default::default();
    }

    /// A float's default size, around the middle it has.
    fn reset_float(&mut self, window: WindowId) {
        let Some(ws) = self.workspace_of(window) else {
            return;
        };
        let (Some(rect), Some(screen)) = (self.float_rect(ws, window), self.screen_of(ws)) else {
            return;
        };
        let work = screen.work;
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        let size = state.limits.clamp(first_size(work.size, work));
        state.spot = Some(Spot::of(centred(size, rect), work));
    }

    pub(super) fn reset_size(&mut self, window: WindowId) {
        if self.is_floating(window) {
            return self.reset_float(window);
        }
        let Some((ws, c, _)) = self.tile_of(window) else {
            return;
        };
        let column = &mut self.workspaces[ws.0].columns[c];
        column.width = Width::Auto;
        column.pinned = false;
        column.heights.clear();
        self.workspaces[ws.0].view.follow();
    }
}
