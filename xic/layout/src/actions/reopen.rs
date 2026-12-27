//! A window opening where one like it was before: among the windows that are
//! there already, by the order they had, and without the focus unless told.

use crate::column::Column;
use crate::effects::Effect;
use crate::model::{Layout, Window, WindowId, WorkspaceId};
use crate::seat::{Lying, Seat, Stand, sound_share, sound_width};

impl Layout {
    pub(super) fn reopen(&mut self, seat: Seat, out: &mut Vec<Effect>) {
        let known = self.workspace(seat.workspace).is_some();
        let ws = if known { seat.workspace } else { self.current };
        let window = self.windows.insert(Window {
            seat: Some(seat),
            ..Window::default()
        });
        match seat.stand {
            Stand::Tiled { .. } => self.reopen_tile(window, ws, seat),
            Stand::Floating {
                rank,
                lying,
                fill,
                scratched,
            } => {
                self.lay(window, lying, scratched);
                if let Some(state) = self.windows.get_mut(window) {
                    state.fill = fill;
                }
                let floats = &self.workspaces[ws.0].floating;
                let at = self.place_by_rank(floats, rank);
                self.workspaces[ws.0].floating.insert(at, window);
            }
            Stand::Scratchpad { rank, lying } => {
                self.lay(window, lying, true);
                let at = self.place_by_rank(&self.scratch, rank);
                self.scratch.insert(at, window);
            }
        }
        if seat.fullscreen {
            self.set_fullscreen(window, true);
        }
        if seat.focused {
            self.workspaces[ws.0].return_to(window);
        }
        out.push(Effect::Opened(window));
    }

    fn lay(&mut self, window: WindowId, lying: Lying, scratched: bool) {
        if let Some(state) = self.windows.get_mut(window) {
            (state.spot, state.scratched) = (Some(lying.spot()), scratched);
        }
    }

    /// Where among these a window goes that had `rank`: before the first that
    /// came after it, else last.
    fn place_by_rank(&self, among: &[WindowId], rank: usize) -> usize {
        let of = |&w: &WindowId| match self.windows.get(w)?.seat?.stand {
            Stand::Floating { rank, .. } | Stand::Scratchpad { rank, .. } => Some(rank),
            Stand::Tiled { .. } => None,
        };
        let later = among.iter().position(|w| of(w).is_some_and(|r| r > rank));
        later.unwrap_or(among.len())
    }

    /// The column and row a tiled window had, if it came back by its seat.
    fn seat_in(&self, window: WindowId) -> Option<(usize, usize)> {
        match self.windows.get(window)?.seat?.stand {
            Stand::Tiled { column, row, .. } => Some((column, row)),
            _ => None,
        }
    }

    fn reopen_tile(&mut self, window: WindowId, ws: WorkspaceId, seat: Seat) {
        let Stand::Tiled {
            column,
            row,
            width,
            pinned,
            share,
        } = seat.stand
        else {
            return;
        };
        let share = share.and_then(sound_share);
        let columns = &self.workspaces[ws.0].columns;
        let had = |c: &Column| {
            let mut seats = c.windows.iter().filter_map(|&w| self.seat_in(w));
            seats.next().map(|(column, _)| column)
        };
        let stack = |c: &Column| !seat.fullscreen && !c.fullscreen && had(c) == Some(column);
        if let Some(c) = columns.iter().position(stack) {
            let rows = &columns[c].windows;
            let later =
                |&w: &WindowId| self.seat_in(w).is_some_and(|(c, r)| c == column && r > row);
            let at = rows.iter().position(later).unwrap_or(rows.len());
            return self.workspaces[ws.0].join(c, at, window, share);
        }
        let later = columns.iter().position(|c| had(c) > Some(column));
        let earlier = columns.iter().rposition(|c| had(c).is_some());
        let at = later.or(earlier.map(|c| c + 1)).unwrap_or(columns.len());
        let own = Column {
            width: sound_width(width, self.config.min_width),
            pinned,
            heights: share.map(|s| (window, s)).into_iter().collect(),
            ..Column::new(window)
        };
        self.workspaces[ws.0].slip_in(at, own);
    }
}
