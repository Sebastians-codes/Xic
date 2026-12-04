//! What the shell must do after an action, as data. Only changes are
//! reported, found by comparing with what was reported last.

use crate::arrange::{Placement, each_window, is_on_screen};
use crate::geom::Size;
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::monitor::MonitorKey;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// The window an `OpenWindow` action created.
    Opened(WindowId),
    /// Ask the client to close; the window stays until `CloseWindow`.
    RequestClose(WindowId),
    /// Tell the client its new size.
    Configure {
        window: WindowId,
        size: Size,
        fullscreen: bool,
    },
    /// Keyboard focus moved.
    Focus(Option<WindowId>),
    /// What this monitor shows changed.
    Redraw(MonitorKey),
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Reported {
    pub configure: Option<(Size, bool)>,
    pub placement: Option<Placement>,
}

/// Adds a redraw once per monitor.
pub(crate) fn redraw(out: &mut Vec<Effect>, monitor: MonitorKey) {
    if !out.contains(&Effect::Redraw(monitor)) {
        out.push(Effect::Redraw(monitor));
    }
}

impl Layout {
    pub(crate) fn report(&mut self, out: &mut Vec<Effect>) {
        for index in 0..self.workspaces.len() {
            self.report_workspace(WorkspaceId(index), out);
        }
        self.report_focus(out);
    }

    fn report_workspace(&mut self, ws: WorkspaceId, out: &mut Vec<Effect>) {
        let Some(host) = self.host_index(ws) else {
            return;
        };
        let (key, active) = (self.monitors[host].key, self.monitors[host].active);
        // Borrows the fields apart: the screen reads the config and monitor
        // while the windows are updated.
        let info = &self.monitors[host].info;
        let screen = crate::view::Screen {
            config: &self.config,
            monitor: info.rect,
            work: info.work,
        };
        let windows = &mut self.windows;
        each_window(
            &screen,
            &self.workspaces[ws.0],
            |window, rect, fullscreen| {
                let Some(state) = windows.get_mut(window) else {
                    return;
                };
                let configure = (rect.size, fullscreen);
                if state.reported.configure != Some(configure) {
                    state.reported.configure = Some(configure);
                    out.push(Effect::Configure {
                        window,
                        size: rect.size,
                        fullscreen,
                    });
                }
                let placement = Placement {
                    monitor: key,
                    rect,
                    fullscreen,
                    on_screen: is_on_screen(active, ws, &rect, &screen),
                };
                let old = state.reported.placement.replace(placement);
                if old != Some(placement) {
                    if let Some(old) = old.filter(|p| p.on_screen) {
                        redraw(out, old.monitor);
                    }
                    if placement.on_screen {
                        redraw(out, key);
                    }
                }
            },
        );
    }

    fn report_focus(&mut self, out: &mut Vec<Effect>) {
        let key = self.monitors.get(self.focused).map(|m| m.key);
        let now = self.focus().map(|w| (w, key));
        let before = std::mem::replace(&mut self.reported_focus, now);
        if before.map(|f| f.0) != now.map(|f| f.0) {
            out.push(Effect::Focus(now.map(|f| f.0)));
            for (_, monitor) in [before, now].into_iter().flatten() {
                monitor.into_iter().for_each(|m| redraw(out, m));
            }
        }
        let monitors = &self.monitors;
        out.retain(|e| match e {
            Effect::Redraw(key) => monitors.iter().any(|m| m.key == *key),
            _ => true,
        });
    }
}
