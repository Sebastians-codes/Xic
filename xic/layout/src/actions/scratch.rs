//! The scratchpad: windows out of the way on no workspace, brought back one
//! at a time as floats in the middle of the monitor in use.

use crate::effects::{Effect, redraw};
use crate::floating::{Spot, first_size};
use crate::model::{Layout, WindowId, WorkspaceId};

impl Layout {
    /// Whether a window is the scratchpad's, brought or sent off.
    pub fn is_scratched(&self, window: WindowId) -> bool {
        self.windows.get(window).is_some_and(|s| s.scratched)
    }

    pub(super) fn send_to_scratchpad(&mut self) {
        if let Some(window) = self.workspaces[self.current.0].focused_window() {
            self.stash(window);
        }
    }

    /// Takes a window off its workspace, to the back of the queue.
    fn stash(&mut self, window: WindowId) {
        let Some(ws) = self.workspace_of(window) else {
            return;
        };
        self.take_off(ws, window);
        self.scratch.push(window);
        if let Some(state) = self.windows.get_mut(window) {
            state.scratched = true;
        }
    }

    /// Takes a window off its workspace and leaves the focus to another. It
    /// is a float then, that knows its place in the strip if it had one.
    pub(super) fn take_off(&mut self, ws: WorkspaceId, window: WindowId) {
        let strip = &self.workspaces[ws.0];
        let (float, focus) = (self.is_floating(window), strip.float_focus);
        // Out of a drag's hand, with the place it had before.
        self.forget_carry(window);
        // Its size as a float is the one it comes back with.
        self.set_floating(window, true);
        let strip = &mut self.workspaces[ws.0];
        strip.remove_window(window);
        // A float's going leaves the focus among floats; a tile's, where it
        // was.
        strip.float_focus = match (float, focus) {
            (true, Some(had)) if had == window => strip.floating.last().copied(),
            _ => focus.filter(|&had| had != window),
        };
    }

    /// Sends off the focused window if it is of the scratchpad; else turns to
    /// one in sight; else brings the next, from another workspace if none is
    /// hidden.
    pub(super) fn toggle_scratchpad(&mut self) {
        let scratched = |w: &WindowId| self.windows.get(*w).is_some_and(|s| s.scratched);
        let strip = &self.workspaces[self.current.0];
        if let Some(window) = strip.focused_window().filter(scratched) {
            return self.stash(window);
        }
        if let Some(window) = strip.floating.iter().copied().rfind(scratched) {
            return self.workspaces[self.current.0].focus_float(window);
        }
        if let Some(window) = self.scratch.first().copied() {
            return self.unstash(window);
        }
        let mut others = self.workspaces.iter().flat_map(|w| &w.floating).copied();
        if let Some(window) = others.find(scratched) {
            self.stash(window);
            self.unstash(window);
        }
    }

    /// Brings a hidden window to the current workspace.
    pub(super) fn unstash(&mut self, window: WindowId) {
        let ws = self.current;
        let Some(work) = self.screen_of(ws).map(|s| s.work) else {
            return;
        };
        self.scratch.retain(|&w| w != window);
        if let Some(state) = self.windows.get_mut(window) {
            let had = state
                .spot
                .map_or_else(|| first_size(work.size, work), |s| s.size);
            state.put(Spot::centred(state.limits.clamp(had), work, work));
            state.home = None;
            state.slide = Default::default();
        }
        let strip = &mut self.workspaces[ws.0];
        strip.floating.push(window);
        strip.focus_float(window);
    }

    /// The hidden ones and the minimized are out of sight, wherever they last
    /// were.
    pub(crate) fn report_hidden(&mut self, out: &mut Vec<Effect>) {
        let minimized = self.minimized.iter().map(|m| m.window);
        for window in self.scratch.iter().copied().chain(minimized) {
            let Some(state) = self.windows.get_mut(window) else {
                continue;
            };
            if let Some(old) = state.reported.placement.take().filter(|p| p.on_screen) {
                redraw(out, old.monitor);
            }
            if state.reported.visible.replace(false) != Some(false) {
                let visible = false;
                out.push(Effect::Visibility { window, visible });
            }
        }
    }
}
