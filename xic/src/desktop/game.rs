//! What game mode needs of the desktop.

use layout::{WindowId, WorkspaceId};

use super::Desktop;
use crate::game::Game;
use crate::server::WindowRef;

impl Desktop {
    /// The window with the focus, if it is a fullscreen one of a client's: a
    /// float over a fullscreen window is not.
    pub fn fullscreen_focus(&self) -> Option<(WindowId, WindowRef)> {
        let focused = self.layout.focus()?;
        let filling = self.filling(self.layout.current_workspace());
        let window = filling.filter(|&window| window == focused)?;
        Some((window, self.clients.of(window)?))
    }

    /// The window of the fullscreen column `workspace` rests on.
    fn filling(&self, workspace: WorkspaceId) -> Option<WindowId> {
        let column = self.layout.workspace(workspace)?.focused_column();
        column.filter(|c| c.fullscreen())?.focused()
    }

    /// The fullscreen window monitor `number` shows, if a client's.
    pub fn fullscreen_shown(&self, number: u32) -> Option<WindowRef> {
        let shown = self.layout.shown_on(self.monitor(number)?.name())?;
        self.clients.of(self.filling(shown)?)
    }

    /// Takes in that `focused` is the fullscreen game with the focus.
    pub fn follow_game(&mut self, focused: Option<WindowId>) {
        let quiet = self.game.notifications();
        let open = self.game.window();
        let open = open.is_some_and(|w| self.clients.is_client(w));
        self.game.follow(focused, open, self.now);
        self.changed |= quiet != self.game.notifications();
    }

    pub fn game(&self) -> &Game {
        &self.game
    }
}
