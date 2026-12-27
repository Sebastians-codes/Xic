//! What the shell must do after an action, as data. Only changes are
//! reported, found by comparing with what was reported last.

use crate::arrange::{Placement, each_window, visible};
use crate::geom::Size;
use crate::model::{Layout, Window, WindowId, WorkspaceId};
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
        floating: bool,
    },
    /// Keyboard focus moved.
    Focus(Option<WindowId>),
    /// What this monitor shows changed.
    Redraw(MonitorKey),
    /// The window came into view or left it. A hidden one gets no frame
    /// callbacks and is told it is suspended.
    Visibility { window: WindowId, visible: bool },
    /// Something on this monitor is still moving: send a `Tick` at its next
    /// frame.
    Animate(MonitorKey),
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Reported {
    pub configure: Option<(Size, bool, bool)>,
    pub placement: Option<Placement>,
    pub visible: Option<bool>,
}

/// Adds a redraw once per monitor.
pub(crate) fn redraw(out: &mut Vec<Effect>, monitor: MonitorKey) {
    if !out.contains(&Effect::Redraw(monitor)) {
        out.push(Effect::Redraw(monitor));
    }
}

fn show(reported: &mut Reported, window: WindowId, visible: bool, out: &mut Vec<Effect>) {
    if reported.visible.replace(visible) != Some(visible) {
        out.push(Effect::Visibility { window, visible });
    }
}

/// Says what of a window's placement changed since it was last told.
/// A float put against an edge is told what a tile is: its size is not its own.
fn tell(state: &mut Window, window: WindowId, placement: Placement, out: &mut Vec<Effect>) {
    let (size, fullscreen) = (placement.rect.size, placement.fullscreen);
    let floating = placement.floating && state.fill.is_none();
    let reported = &mut state.reported;
    if reported.configure != Some((size, fullscreen, floating)) {
        reported.configure = Some((size, fullscreen, floating));
        out.push(Effect::Configure {
            window,
            size,
            fullscreen,
            floating,
        });
    }
    show(reported, window, placement.on_screen, out);
    let old = reported.placement.replace(placement);
    if old != Some(placement) {
        if let Some(old) = old.filter(|p| p.on_screen) {
            redraw(out, old.monitor);
        }
        if placement.on_screen {
            redraw(out, placement.monitor);
        }
    }
}

impl Layout {
    pub(crate) fn report(&mut self, out: &mut Vec<Effect>) {
        for index in 0..self.workspaces.len() {
            self.report_workspace(WorkspaceId(index), out);
        }
        self.report_scratchpad(out);
        for index in 0..self.monitors.len() {
            if self.moving_on(index) {
                let key = self.monitors[index].key;
                out.push(Effect::Animate(key));
                redraw(out, key);
            }
        }
        self.report_focus(out);
    }

    fn report_workspace(&mut self, ws: WorkspaceId, out: &mut Vec<Effect>) {
        let Some(host) = self.host_index(ws) else {
            return self.suspend_workspace(ws, out);
        };
        let (key, shows) = (self.monitors[host].key, self.monitors[host].shows(ws));
        // Borrows the fields apart: the screen reads the config and monitor
        // while the windows are updated.
        let info = &self.monitors[host].info;
        let screen = crate::strip::Screen {
            config: &self.config,
            monitor: info.rect,
            work: info.work,
        };
        // From a rectangle where the view is now to one where it will rest.
        let view = &self.workspaces[ws.0].view;
        let ahead = view.offset - view.target;
        let zoom = self.zoom(ws);
        let windows = &mut self.windows;
        let shown = |window, placement: Placement, out: &mut Vec<Effect>| {
            if let Some(state) = windows.get_mut(window) {
                tell(state, window, placement, out);
            }
        };
        let mut shown = shown;
        each_window(
            &screen,
            &self.workspaces[ws.0],
            |window, rect, fullscreen| {
                let placement = Placement {
                    monitor: key,
                    rect,
                    fullscreen,
                    floating: false,
                    on_screen: match zoom {
                        Some(zoom) => zoom.rect(rect).intersects(&screen.monitor),
                        None => visible(shows, &rect, ahead, &screen),
                    },
                };
                shown(window, placement, out);
            },
        );
        for at in 0..self.workspaces[ws.0].floating.len() {
            let window = self.workspaces[ws.0].floating[at];
            let Some(rect) = self.float_rect(ws, window) else {
                continue;
            };
            let Some(screen) = self.screen_of(ws) else {
                continue;
            };
            let placement = Placement {
                monitor: key,
                rect,
                fullscreen: false,
                floating: true,
                on_screen: self
                    .overview_sees(ws, rect)
                    .unwrap_or_else(|| visible(shows, &rect, 0, &screen))
                    && !self.float_hidden(ws, window),
            };
            if let Some(state) = self.windows.get_mut(window) {
                tell(state, window, placement, out);
            }
        }
    }

    /// With no monitor at all, every window is out of sight.
    fn suspend_workspace(&mut self, ws: WorkspaceId, out: &mut Vec<Effect>) {
        let strip = &self.workspaces[ws.0];
        let tiled = strip.columns.iter().flat_map(|c| &c.windows);
        for &window in tiled.chain(&strip.floating) {
            if let Some(state) = self.windows.get_mut(window) {
                state.reported.placement = None;
                show(&mut state.reported, window, false, out);
            }
        }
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
