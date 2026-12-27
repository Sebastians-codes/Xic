//! What windows open as where no rule says it, tiles of the strip or floats:
//! on every workspace, and on those the user gave something of their own. A
//! workspace that turns from one to the other takes its windows along.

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
    /// The windows that are one whatever the workspace is, and whether they
    /// float: dialogs, those of a fixed size, and those a rule says it of.
    by_themselves: Vec<(WindowRef, bool)>,
}

impl Opens {
    pub fn floats(&self, on: WorkspaceId) -> bool {
        let own = self.own.get(on.0).copied().flatten();
        own.unwrap_or(self.float)
    }

    pub fn by_itself(&mut self, window: WindowRef, floats: Option<bool>) {
        self.by_themselves.retain(|w| w.0 != window);
        let floats = floats.map(|floats| (window, floats));
        self.by_themselves.extend(floats);
    }

    pub fn closed(&mut self, window: WindowRef) {
        self.by_itself(window, None);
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

    /// Has the windows float, or tiles them, of the workspaces that have come
    /// to be that, but for those that are the other by themselves. Once a
    /// turn: what every workspace is and what one is of its own may be said
    /// one after the other, and between them that one would seem to turn.
    pub fn turn_windows(&mut self) {
        for at in 0..WORKSPACES.len() {
            let workspace = WorkspaceId(at);
            let opens = &mut self.clients.opens;
            let float = opens.floats(workspace);
            if std::mem::replace(&mut opens.was[at], float) == float {
                continue;
            }
            self.cancel_drag();
            let others = self.clients.opens.by_themselves.iter();
            let others = others.filter(|(_, floats)| *floats != float);
            let but = others.filter_map(|(w, _)| self.clients.window(*w));
            self.apply(Action::Turn {
                workspace,
                float,
                but: but.collect(),
            });
        }
    }
}

#[cfg(test)]
mod tests;
