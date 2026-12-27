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
        self.carried.take_if(|c| c.window == window);
        let Some(state) = self.windows.remove(window) else {
            return;
        };
        self.scratch.retain(|&w| w != window);
        self.minimized.retain(|m| m.window != window);
        for ws in &mut self.workspaces {
            let focused = ws.float_focus == Some(window);
            if !ws.remove_window(window) {
                continue;
            }
            if focused {
                // Back to whatever it was opened for, else the next float.
                ws.float_focus = ws.floating.last().copied();
                if let Some(parent) = state.parent {
                    ws.return_to(parent);
                }
            }
            break;
        }
        if let Some(placement) = state.reported.placement.filter(|p| p.on_screen) {
            redraw(out, placement.monitor);
        }
    }

    pub(super) fn close_focused(&mut self, out: &mut Vec<Effect>) {
        out.extend(self.focus().map(Effect::RequestClose));
    }
}
