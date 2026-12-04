//! Windows appearing and going away.

use crate::column::Column;
use crate::effects::{Effect, redraw};
use crate::model::{Layout, Window, WindowId};

impl Layout {
    pub(super) fn open_window(&mut self, out: &mut Vec<Effect>) {
        let window = self.windows.insert(Window::default());
        self.strip_mut().insert_after_focus(Column::new(window));
        out.push(Effect::Opened(window));
    }

    pub(super) fn close_window(&mut self, window: WindowId, out: &mut Vec<Effect>) {
        let Some(state) = self.windows.remove(window) else {
            return;
        };
        self.workspaces.iter_mut().any(|w| w.remove_window(window));
        if let Some(placement) = state.reported.placement.filter(|p| p.on_screen) {
            redraw(out, placement.monitor);
        }
    }

    pub(super) fn close_focused(&mut self, out: &mut Vec<Effect>) {
        out.extend(self.focus().map(Effect::RequestClose));
    }
}
