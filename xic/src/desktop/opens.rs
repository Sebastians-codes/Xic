//! What windows open as where no rule says it, tiles of the strip or floats:
//! on every workspace, and on those the user gave something of their own. A
//! workspace that turns from floats to tiles has its floats tiled.

use layout::{Action, Dest, Fill, WindowId, WorkspaceId};

use super::Desktop;
use super::monitors::screens::{each, shown};
use crate::config::WORKSPACES;
use crate::input::bindings::{Command, key};
use crate::server::WindowRef;

/// Whether windows float on each workspace, where it has that of its own.
pub type Own = [Option<bool>; WORKSPACES.len()];

#[derive(Debug, Default)]
pub(super) struct Opens {
    /// Windows float where the workspace has nothing of its own.
    pub float: bool,
    pub own: Own,
    /// What each workspace was when last looked at.
    was: [bool; WORKSPACES.len()],
    /// The windows that float whatever the workspace is: dialogs, those of a
    /// fixed size, and those a rule floats.
    by_themselves: Vec<WindowRef>,
}

impl Opens {
    pub fn floats(&self, on: WorkspaceId) -> bool {
        let own = self.own.get(on.0).copied().flatten();
        own.unwrap_or(self.float)
    }

    pub fn by_itself(&mut self, window: WindowRef, floats: bool) {
        self.by_themselves.retain(|&w| w != window);
        if floats {
            self.by_themselves.push(window);
        }
    }

    pub fn closed(&mut self, window: WindowRef) {
        self.by_itself(window, false);
    }
}

/// `auto`, or `NAME@tile` or `NAME@float` of single workspaces.
pub(super) fn read_own(value: &str) -> Option<Own> {
    let mut own = Own::default();
    for (at, float) in each(value, |name, what| {
        let at = WORKSPACES.iter().position(|w| w.0 == name)?;
        match what {
            "tile" => Some((at, false)),
            "float" => Some((at, true)),
            _ => None,
        }
    })? {
        own[at] = Some(float);
    }
    Some(own)
}

pub(super) fn show_own(own: &Own) -> String {
    let set = WORKSPACES.iter().zip(own);
    shown(set.filter_map(|(workspace, float)| {
        let what = if (*float)? { "float" } else { "tile" };
        Some(format!("{}@{what}", workspace.0))
    }))
}

impl Desktop {
    /// The workspace a window opens on that a rule sends to `to`.
    pub(super) fn opens_on(&self, to: Option<Dest>, parent: Option<WindowId>) -> WorkspaceId {
        let on = match to {
            Some(Dest::Workspace(on)) => Some(on),
            Some(Dest::Monitor(on)) => self.layout.active_workspace(&on),
            None => parent.and_then(|p| self.layout.workspace_of(p)),
        };
        on.unwrap_or(self.layout.current_workspace())
    }

    /// Where windows float `Mod` and an arrow, which else moves the focus as
    /// the letters for it do, place the focused window: up on all of the work
    /// area, down where it was, and sideways on that half.
    pub(super) fn arrow_places(&self, code: u32, command: &Command) -> Option<Command> {
        let to = match (command, code) {
            (Command::Layout(Action::FocusWindow(_)), key::UP) => Some(Fill::All),
            (Command::Layout(Action::FocusWindow(_)), key::DOWN) => None,
            (&Command::Layout(Action::FocusColumn(side)), key::LEFT | key::RIGHT) => {
                Some(Fill::Half(side))
            }
            _ => return None,
        };
        let window = self.layout.focus()?;
        let floats = self.clients.opens.floats(self.layout.current_workspace());
        let free = floats && !self.switcher.active() && self.drag_cursor().is_none();
        let placed = self.layout.placement(window)?;
        let places = free && !placed.fullscreen;
        places.then_some(Command::Layout(Action::FillFloating { window, to }))
    }

    /// Tiles the floats of the workspaces whose windows have come to be
    /// tiles. Once a turn: what every workspace is and what one is of its own
    /// may be said one after the other, and between them that one would seem
    /// to turn.
    pub fn tile_turned(&mut self) {
        for at in 0..WORKSPACES.len() {
            let on = WorkspaceId(at);
            let floats = self.clients.opens.floats(on);
            if std::mem::replace(&mut self.clients.opens.was[at], floats) && !floats {
                self.tile_floats(on);
            }
        }
    }

    /// Not those that float by themselves, nor the scratchpad's.
    fn tile_floats(&mut self, on: WorkspaceId) {
        self.cancel_drag();
        let floating = self.layout.workspace(on).map_or(&[][..], |w| w.floating());
        let opens = &self.clients.opens;
        let stays = |w: WindowId| {
            let client = self.clients.of(w);
            let own = client.is_some_and(|c| opens.by_themselves.contains(&c));
            own || self.layout.is_scratched(w)
        };
        // Each goes right of the focused column: the last opened first has
        // them in their order.
        let turned = floating.iter().rev().copied().filter(|&w| !stays(w));
        for window in turned.collect::<Vec<_>>() {
            self.apply(Action::SetFloating { window, on: false });
        }
    }
}

#[cfg(test)]
mod tests;
