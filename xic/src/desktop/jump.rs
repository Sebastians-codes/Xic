//! The pointer goes where a key sent the focus: to the middle of what will be
//! on screen of the window that got it or was moved with it, or of a monitor it went to that has no
//! window. So it does to a window that was clicked where it is only pictured or
//! named: in the overview, Alt+Tab, the pinned preview or the shell. Else not
//! after the mouse, nor after what opened or closed by itself.
//!
//! The jump is no motion of the mouse: it gives no focus, scrolls nothing and
//! shows no hidden pointer. The clients under it hear of it as of any other
//! change of place.

use layout::{Action, Point, Rect, WindowId, WorkspaceId};

use super::Desktop;
use crate::config;

/// What had the focus before a key was acted on.
#[derive(Clone, Copy)]
struct Before {
    window: Option<WindowId>,
    workspace: Option<WorkspaceId>,
    monitor: Option<u32>,
    overview: bool,
    spawns: usize,
}

/// A window's workspace, its column, row and the number of each, or else
/// where it floats.
pub(super) type Place = (
    WorkspaceId,
    Option<(usize, usize, usize, usize)>,
    Option<Rect>,
);

impl Desktop {
    /// Does what a key does, and takes the pointer to where that left the
    /// focus, if it moved it: once an Alt+Tab or an overview has ended.
    pub(super) fn by_key(&mut self, act: impl FnOnce(&mut Self)) {
        let before = self.focus_now();
        self.shoved = false;
        act(self);
        let after = self.focus_now();
        // A window picked in the overview gets it though the keys before
        // had already given it the focus; not so one closed to start a
        // program.
        let picked = before.overview && !after.overview && after.spawns == before.spawns;
        // Or the window itself went elsewhere, the focus with it.
        let moved = self.shoved
            || (before.window, before.workspace, before.monitor)
                != (after.window, after.workspace, after.monitor);
        // Nothing left to focus on the same monitor is no place to go.
        let nowhere = after.window.is_none() && before.monitor == after.monitor;
        let choosing = self.switcher.active() || after.overview;
        // The overview or the cards may cover the pointer before any focus
        // moves.
        self.sought |= moved || picked || choosing;
        if config::CURSOR_FOLLOWS_FOCUS && (moved || picked) && !choosing {
            self.keyed = true;
            if !nowhere {
                self.jump();
            }
        }
    }

    /// Goes to a window that the user picked where it is only pictured or
    /// named, and takes the pointer there.
    pub(super) fn go_to(&mut self, window: WindowId) {
        self.apply(Action::Activate(window));
        self.bring_pointer();
    }

    /// Takes the pointer to the window with the focus, had it that before or
    /// not: the pointer is elsewhere, at what was clicked.
    pub(super) fn bring_pointer(&mut self) {
        if config::CURSOR_FOLLOWS_FOCUS && self.layout.focus().is_some() {
            (self.sought, self.keyed) = (true, true);
            self.jump();
        }
    }

    fn focus_now(&self) -> Before {
        Before {
            window: self.layout.focus(),
            workspace: self
                .layout
                .focus()
                .and_then(|w| self.layout.workspace_of(w)),
            monitor: self.focused_monitor().map(super::Monitor::number),
            overview: self.layout.overview_open(),
            spawns: self.spawns.len(),
        }
    }

    /// Where the focused window is among the others, which a move key changes
    /// if it has anywhere to go.
    pub(super) fn place(&self) -> Option<Place> {
        let window = self.layout.focus()?;
        let workspace = self.layout.workspace_of(window)?;
        let columns = self.layout.workspace(workspace)?.columns();
        let tiled = columns.iter().enumerate().find_map(|(at, column)| {
            let row = column.windows().iter().position(|&w| w == window)?;
            Some((at, row, column.windows().len(), columns.len()))
        });
        let floating = self.layout.is_floating(window);
        let float = floating.then(|| self.layout.resting(window)).flatten();
        Some((workspace, tiled, float))
    }

    fn jump(&mut self) {
        if self.locked || self.drag_cursor().is_some() {
            return;
        }
        let window = self.layout.focus();
        let area = match window {
            Some(window) => self.layout.resting(window),
            None => self.focused_monitor().map(super::Monitor::bounds),
        };
        let Some(area) = area else { return };
        let to = middle(area);
        self.warp(to);
        if self.pointer != Some(to) {
            return;
        }
        // As if the mouse had brought it here, so that the next motion within
        // the window gives no focus. A float over the middle stays unfocused
        // too until the pointer leaves it and comes again.
        let over = self.window_at(to).filter(|&w| self.layout.is_floating(w));
        self.hovered = over.or(window);
    }

    /// Whether a key or a pick moved the focus, or set out to, since last
    /// asked.
    pub fn take_sought(&mut self) -> bool {
        std::mem::take(&mut self.sought)
    }

    /// Whether a key or a pick moved the focus since last asked.
    pub fn take_key_focus(&mut self) -> bool {
        std::mem::take(&mut self.keyed)
    }
}

fn middle(area: Rect) -> Point {
    Point {
        x: area.loc.x + area.size.w / 2,
        y: area.loc.y + area.size.h / 2,
    }
}
