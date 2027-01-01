//! The turn between the server and the desktop for xic's shell protocol:
//! telling listeners what changed, and answering dumps.

use std::fs::File;
use std::os::unix::fs::FileExt;

use super::EventLoop;
use crate::backend::shm;
use crate::log::Level;

impl EventLoop {
    pub(super) fn tell_shell(&mut self) {
        self.server.follow_copying(self.desktop.copying());
        for key in self.desktop.take_shell_keys() {
            self.server.tell_key(&key.to_string());
        }
        if let Some(caught) = self.desktop.take_caught() {
            self.server.tell_caught(&caught);
        }
        let layout = self.desktop.take_changed();
        let server = self.server.shared.ipc.take_dirty() || self.server.lock_news();
        if (layout || server) && self.server.shared.ipc.listened() {
            let server = &self.server;
            let changes = server.shared.layers.titles_changes;
            self.desktop
                .note_hidden_titles(changes, |window| server.hidden_from_shares(window));
            let changes = server.shared.layers.pictures.changes;
            self.desktop
                .note_hidden_previews(changes, |window| server.hidden_from_shares(window));
            self.desktop.snapshot(&mut self.snapshot);
            self.server.publish(&mut self.snapshot);
        }
        if self
            .desktop
            .titles_outdated(self.server.shared.layers.titles_changes)
        {
            self.server.outdate_titles();
        }
        let changes = self.server.shared.layers.pictures.changes;
        if self.desktop.previews_outdated(changes) {
            self.server.outdate_pictures();
        }
        for asked in self.server.shared.ipc.take_dumps() {
            let text = self.dump();
            match file_of(&text) {
                Ok(file) => self.server.send_dump(asked, file.into(), text.len() as u32),
                Err(error) => crate::log!(Level::Warn, "no dump: {error}"),
            }
        }
    }
}

/// A nameless file holding `text`.
fn file_of(text: &str) -> std::io::Result<File> {
    let file = File::from(shm::anonymous(text.len() as u64)?);
    file.write_all_at(text.as_bytes(), 0)?;
    Ok(file)
}
