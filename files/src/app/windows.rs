//! Other windows of `files`, each a program of its own.

use std::path::PathBuf;

use qxtui::core::Ui;
use qxtui::widgets::{Modal, ModalEvent};

use super::{Files, Msg};
use crate::desktop::{launch, run};

/// More than this many at once are asked about first.
const UNASKED: usize = 5;

impl Files {
    /// A window for each of `folders`.
    pub(super) fn new_windows(&mut self, ui: &mut Ui<Self>, folders: Vec<PathBuf>) {
        if folders.len() <= UNASKED {
            return self.start_windows(ui, &folders);
        }
        let window = Modal::new(format!("Open {} windows?", folders.len()))
            .line("One for each folder chosen.")
            .chip("Cancel")
            .chip("Open them");
        let window = ui.open(window);
        ui.on(window, move |event| match event {
            ModalEvent::Chip(1) => Some(Msg::NewWindows(window, folders.clone())),
            ModalEvent::Chip(_) => Some(Msg::Close(window)),
            _ => None,
        });
    }

    pub(super) fn start_windows(&mut self, ui: &mut Ui<Self>, folders: &[PathBuf]) {
        let dirs = &self.env.desktop;
        for folder in folders {
            let sender = ui.sender();
            let failed = move |why: String| sender.post(Msg::Say(format!("No new window: {why}")));
            let done = launch::folder_window(dirs, &self.env.program, folder)
                .ok_or_else(|| std::io::Error::other("no terminal found"))
                .and_then(|cmd| run::watched(dirs, &cmd, failed));
            if let Err(why) = done {
                // the others would fail the same way
                ui.toast(format!("No new window: {why}"));
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests;
