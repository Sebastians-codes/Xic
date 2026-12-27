//! Minimizing: a window goes out of sight and leaves its place to the others,
//! until something turns to it. Then it is back where it was.

use crate::floating::Home;
use crate::geom::Size;
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::seat::{Lying, Stand};

/// A window out of sight, and the workspace it comes back to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Minimized {
    pub window: WindowId,
    pub workspace: WorkspaceId,
    /// What it had last, and draws at still.
    pub size: Size,
    /// It was a tile: it goes back into the strip.
    tiled: bool,
}

impl Minimized {
    pub fn is_tiled(&self) -> bool {
        self.tiled
    }

    pub fn set_tiled(&mut self, tiled: bool) {
        self.tiled = tiled;
    }
}

impl Layout {
    /// Those minimized, and the workspace of each, the one longest so first.
    pub fn minimized(&self) -> impl Iterator<Item = (WindowId, WorkspaceId)> {
        self.minimized.iter().map(|m| (m.window, m.workspace))
    }

    /// How large a minimized window is, which has no place.
    pub fn minimized_size(&self, window: WindowId) -> Option<Size> {
        let mut all = self.minimized.iter();
        all.find(|m| m.window == window).map(|m| m.size)
    }

    /// Not of a window that covers the monitor: it would come back as another.
    pub(super) fn minimize(&mut self, window: WindowId) {
        let Some(placed) = self.placement(window).filter(|p| !p.fullscreen) else {
            return;
        };
        // Lifted out by the pointer it is a tile still.
        if self.carried() == Some(window) {
            self.put_back(window);
        }
        self.dragged.take_if(|d| d.window == window);
        let Some(workspace) = self.workspace_of(window) else {
            return;
        };
        let tiled = !self.is_floating(window);
        self.take_off(workspace, window);
        self.minimized.push(Minimized {
            window,
            workspace,
            size: placed.rect.size,
            tiled,
        });
    }

    /// Back where it was, with the focus of its workspace; whether it was
    /// minimized at all.
    pub(super) fn bring_back(&mut self, window: WindowId) -> bool {
        let found = self.minimized.iter().position(|m| m.window == window);
        let Some(found) = found.map(|at| self.minimized.remove(at)) else {
            return false;
        };
        let strip = &mut self.workspaces[found.workspace.0];
        strip.floating.push(window);
        strip.focus_float(window);
        if let Some(state) = self.windows.get_mut(window) {
            state.slide = Default::default();
        }
        if found.tiled {
            self.set_floating(window, false);
        }
        true
    }

    /// Where it stands once it is back, as far as that can be told.
    pub(crate) fn minimized_stand(&self, at: &Minimized) -> Option<Stand> {
        let state = self.windows.get(at.window)?;
        let strip = &self.workspaces[at.workspace.0];
        let Some(Home { width, pinned, .. }) = state.home.filter(|_| at.tiled) else {
            return Some(Stand::Floating {
                rank: strip.floating.len(),
                lying: Lying::of(state.spot.as_ref()?),
                fill: state.fill,
                scratched: state.scratched,
            });
        };
        let column = state.home.and_then(|h| strip.column_for(h));
        Some(Stand::Tiled {
            column: column.unwrap_or(strip.columns.len()),
            row: 0,
            width,
            pinned,
            share: None,
        })
    }
}
