//! A whole workspace turned from tiles to floats, or back: what is in sight
//! stays as it lies, and the strip comes back in the order it had.

use super::Fill;
use crate::arrange::each_window;
use crate::floating::{Home, REACH, Spot, first_size};
use crate::geom::{Rect, Size};
use crate::model::{Layout, Window, WindowId, WorkspaceId};

/// A tile that is to float.
struct Tile {
    window: WindowId,
    home: Home,
    fullscreen: bool,
    /// Where it will lie once the view is at rest.
    rect: Rect,
    /// How far above the other tiles: those whole in sight, those partly,
    /// and those out of it; the one with the focus above all.
    rank: u8,
}

/// How much of a tile is within `work`, sideways.
fn rank(rect: Rect, work: Rect, focused: bool) -> u8 {
    let seen = rect.right().min(work.right()) - rect.loc.x.max(work.loc.x);
    match seen {
        _ if focused => 3,
        _ if seen >= rect.size.w => 2,
        _ if seen >= REACH.min(rect.size.w) => 1,
        _ => 0,
    }
}

impl Window {
    /// A place to float at, for one that never did.
    fn have_spot(&mut self, had: Size, work: Rect) {
        let size = self.limits.clamp(first_size(had, work));
        let spot = Spot::centred(size, work, work);
        self.spot.get_or_insert(spot);
    }
}

impl Layout {
    /// All windows of a workspace come to float, or are tiled, those minimized
    /// there too; but for `but`, and what is the scratchpad's.
    pub(super) fn turn(&mut self, on: WorkspaceId, float: bool, but: &[WindowId]) {
        if on.0 >= self.workspaces.len() {
            return;
        }
        match float {
            true => self.float_tiles(on, but),
            false => self.tile_floats(on, but),
        }
        self.turn_minimized(on, float, but);
        // What covers the monitor does so still, and is the other after that.
        let strip = &self.workspaces[on.0];
        let covering = strip.columns.iter().filter(|c| c.fullscreen);
        for window in covering.flat_map(|c| &c.windows) {
            if let Some(state) = self.windows.get_mut(*window)
                && !but.contains(window)
            {
                state.from_float = float;
            }
        }
    }

    /// Each tile floats where it lies and as large. One out of sight comes in
    /// to the side it is at, beneath the others; one alone in a column pinned
    /// to full width fills the screen as a float does.
    fn float_tiles(&mut self, on: WorkspaceId, but: &[WindowId]) {
        let Some(screen) = self.screen_of(on) else {
            return;
        };
        let (work, gaps) = (screen.work, screen.config.gaps);
        let strip = &self.workspaces[on.0];
        let ahead = strip.view.offset - strip.view.target;
        let focused = strip.focused_window();
        let covering = strip.focused_column().filter(|c| c.fullscreen);
        let covering = covering.and_then(|c| c.focused());
        let mut tiles = Vec::new();
        each_window(&screen, strip, |window, mut rect, fullscreen| {
            let stays = covering == Some(window) || but.contains(&window);
            let Some(home) = strip.home_of(window).filter(|_| !stays) else {
                return;
            };
            rect.loc.x += ahead;
            let rank = rank(rect, work, focused == Some(window));
            if rank == 0 {
                let last = work.right() - gaps - rect.size.w;
                rect.loc.x = rect.loc.x.min(last).max(work.loc.x + gaps);
            }
            tiles.push(Tile {
                window,
                home,
                fullscreen,
                rect,
                rank,
            });
        });
        tiles.sort_by_key(|t| t.rank);
        let strip = &mut self.workspaces[on.0];
        let above = std::mem::take(&mut strip.floating);
        for tile in tiles {
            let strip = &mut self.workspaces[on.0];
            strip.set_fullscreen(tile.window, false);
            strip.lift(tile.window);
            if let Some(state) = self.windows.get_mut(tile.window) {
                state.home = Some(tile.home);
                state.from_float = false;
                state.float_as(&tile, work);
            }
        }
        self.workspaces[on.0].floating.extend(above);
    }

    /// Each float goes back into the strip where it was lifted from; those
    /// that never were in it follow, in the order they were opened.
    fn tile_floats(&mut self, on: WorkspaceId, but: &[WindowId]) {
        let own = |w: &WindowId| {
            let scratched = self.windows.get(*w).is_some_and(|s| s.scratched);
            !scratched && !but.contains(w)
        };
        // Of two lifted from one place the later one goes there first.
        let floats = self.workspaces[on.0].floating.iter().rev().copied();
        let mut floats: Vec<WindowId> = floats.filter(own).collect();
        floats.sort_by_key(|w| {
            let home = self.windows.get(*w).and_then(|s| s.home);
            home.map_or((true, w.index() as usize, 0), |h| (false, h.at.0, h.at.1))
        });
        let mut before = None;
        for window in floats {
            let strip = &self.workspaces[on.0];
            if let Some(state) = self.windows.get_mut(window) {
                let home = state.home.get_or_insert_default();
                if !strip.has_place_for(home) {
                    home.left = before;
                }
            }
            self.set_floating(window, false);
            before = Some(window);
        }
    }

    fn turn_minimized(&mut self, on: WorkspaceId, float: bool, but: &[WindowId]) {
        let work = self.screen_of(on).map(|s| s.work);
        for minimized in &mut self.minimized {
            let window = minimized.window;
            let Some(state) = self.windows.get_mut(window) else {
                continue;
            };
            let same = minimized.workspace != on || minimized.is_tiled() != float;
            if same || state.scratched || but.contains(&window) {
                continue;
            }
            match (float, work) {
                // With no monitor there is nowhere to say it floats.
                (true, None) => continue,
                (true, Some(work)) => {
                    let whole = state.home.is_some_and(|h| h.fills());
                    state.fill = whole.then_some(Fill::All);
                    state.have_spot(minimized.size, work);
                }
                (false, _) => _ = state.home.get_or_insert_default(),
            }
            minimized.set_tiled(!float);
        }
    }
}

impl Window {
    fn float_as(&mut self, tile: &Tile, work: Rect) {
        let (whole, size) = (tile.home.fills(), self.limits.clamp(tile.rect.size));
        if !whole && !tile.fullscreen {
            return self.put(Spot::of(Rect { size, ..tile.rect }, work));
        }
        self.have_spot(size, work);
        self.fill = whole.then_some(Fill::All);
    }
}
