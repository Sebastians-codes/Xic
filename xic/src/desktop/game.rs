//! What game mode needs of the desktop.

use layout::WindowId;

use super::Desktop;
use crate::game::Game;
use crate::server::WindowRef;

impl Desktop {
    /// The fullscreen window with the focus, if it is a client's.
    pub fn fullscreen_focus(&self) -> Option<(WindowId, WindowRef)> {
        let shown = self.layout.workspace(self.layout.current_workspace());
        shown.filter(|w| w.strip_fullscreen())?;
        let window = self.layout.focus()?;
        Some((window, self.clients.of(window)?))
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
