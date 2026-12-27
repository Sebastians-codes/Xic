//! What is drawn around a window's own picture, as its titlebar: the layout
//! knows only the whole of it, which grows and shrinks with that.

use super::Fill;
use crate::floating::Limits;
use crate::geom::{Logical, Size};
use crate::model::{Layout, WindowId};

impl Layout {
    pub(super) fn reframe(&mut self, window: WindowId, by: Logical) {
        let Some(state) = self.windows.get_mut(window) else {
            return;
        };
        // None at all is none still.
        for limit in [&mut state.limits.min, &mut state.limits.max] {
            if limit.h > 0 {
                limit.h = (limit.h + by).max(1);
            }
        }
        state.reported.configure = None;
        let floats = self.placement(window).filter(|p| p.floating);
        if let Some(Size { w, h }) = floats.map(|p| p.rect.size) {
            let size = Size {
                w,
                h: (h + by).max(1),
            };
            self.client_resized(window, size, false);
        }
    }

    /// Whether a window's client takes another width, and another height.
    pub fn takes_sizes(&self, window: WindowId) -> (bool, bool) {
        let limits = self.windows.get(window).map(|s| s.limits);
        let Limits { min, max } = limits.unwrap_or_default();
        let fixed = |min: Logical, max: Logical| min > 0 && min == max;
        (!fixed(min.w, max.w), !fixed(min.h, max.h))
    }

    /// Whether a window is pinned to full width, or fills the screen as a
    /// float does.
    pub fn is_maximized(&self, window: WindowId) -> bool {
        if self.is_floating(window) {
            return self
                .windows
                .get(window)
                .is_some_and(|s| s.fill == Some(Fill::All));
        }
        let mut columns = self.workspaces.iter().flat_map(|w| w.columns());
        columns.any(|c| c.pinned() && c.windows().contains(&window))
    }
}
