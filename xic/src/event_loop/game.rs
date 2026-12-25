//! Game mode's turn between the server, which knows what a game is, and the
//! desktop, which knows where the focus lies; the file that tells builds; and
//! the recorders, of a game's last seconds (`clip`), of anything (`record`) and
//! of the last seconds of sound alone (`sound`).
//! A game is told them by the file's lock, which goes with xic however xic
//! ends.

mod clip;
mod record;
mod sound;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use super::EventLoop;
use crate::log::Level;

/// What is done for a game being played.
#[derive(Default)]
pub(super) struct Gaming {
    builds: Builds,
    clips: clip::Clips,
    recorder: record::Recorder,
    sounds: sound::Sounds,
}

#[derive(Default)]
struct Builds {
    path: Option<PathBuf>,
    /// Locked for as long as builds are to hold back.
    held: Option<File>,
}

/// A file at `path` whose lock we hold. Another takes its place, so that no
/// reader of an old one can be in the way.
fn lock_at(path: &Path) -> io::Result<File> {
    let new = path.with_extension("new");
    let file = File::create(&new)?;
    file.try_lock()?;
    fs::rename(&new, path)?;
    Ok(file)
}

impl Builds {
    fn hold(&mut self, wanted: bool) {
        let Some(path) = &self.path else {
            return;
        };
        if wanted == self.held.is_some() {
            return;
        }
        if !wanted {
            // Gone already or not, closing it lets go of the lock.
            let _ = fs::remove_file(path);
            self.held = None;
            return;
        }
        match lock_at(path) {
            Ok(file) => self.held = Some(file),
            Err(error) => {
                crate::log!(Level::Warn, "builds are not told of games: {error}");
                self.path = None;
            }
        }
    }
}

impl EventLoop {
    /// Holds a lock on the file at `path` while builds are to hold back.
    pub fn hold_games_at(&mut self, path: PathBuf) {
        self.gaming.builds.path = Some(path);
    }

    /// Whether monitor `number` shows a game, played or not.
    pub(super) fn shows_game(&self, number: u32) -> bool {
        let shown = self.desktop.fullscreen_shown(number);
        shown.is_some_and(|window| self.server.is_game(window))
    }

    pub(super) fn follow_game(&mut self) {
        let focused = self.desktop.fullscreen_focus();
        let played = focused.filter(|&(_, client)| self.server.is_game(client));
        self.desktop.follow_game(played.map(|(window, _)| window));
        self.gaming.builds.hold(self.desktop.game().builds());
        self.follow_clips(played);
        self.follow_recorder();
        self.follow_sounds();
    }
}
