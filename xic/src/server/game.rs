//! Which of the clients' windows are games (SPEC.md, Games).

use super::{Server, WindowRef};
use crate::rules::{Facts, Matched};
use crate::shell::Kind as Shell;
use crate::surface::{Kind, SurfaceId, Surfaces};

impl Server {
    /// What this window is titled.
    pub fn title(&self, window: WindowRef) -> Option<&str> {
        let x = self
            .client(window.client)?
            .resources
            .shell
            .get(window.xdg)?;
        match &x.kind {
            Shell::Toplevel(t) => Some(&t.title),
            _ => None,
        }
    }

    /// Whether this window is a game: as the rules say, and where they say
    /// nothing, as its content type does.
    pub fn is_game(&self, window: WindowRef) -> bool {
        let Some(client) = self.client(window.client) else {
            return false;
        };
        let Some(x) = client.resources.shell.get(window.xdg) else {
            return false;
        };
        let Shell::Toplevel(t) = &x.kind else {
            return false;
        };
        let facts = Facts {
            app_id: &t.app_id,
            title: &t.title,
            dialog: t.is_dialog(),
            x11: self.shared.proxy == Some(window.client),
        };
        let ruled = Matched::of(self.shared.rules, &facts).set.game;
        ruled.unwrap_or_else(|| says_game(&client.resources.surfaces, x.surface))
    }
}

/// Whether the surface or one under it says it shows a game.
fn says_game(surfaces: &Surfaces, id: SurfaceId) -> bool {
    surfaces.get(id).is_some_and(|s| {
        let under = s.stack.iter().filter(|&&child| child != id);
        s.current.kind == Kind::Game || under.copied().any(|c| says_game(surfaces, c))
    })
}
