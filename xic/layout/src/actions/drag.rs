//! Sizes the pointer gives: a tiled window's column width and its height in
//! a stack, and giving them back.

use super::{Horizontal, Vertical};
use crate::arrange::each_window;
use crate::column::{FULL, Width};
use crate::geom::Logical;
use crate::model::{Layout, WindowId, WorkspaceId};

/// Rows are not made lower than this by the pointer, where there is room.
const LOWEST: Logical = 40;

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

    pub(super) fn reset_size(&mut self, window: WindowId) {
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
