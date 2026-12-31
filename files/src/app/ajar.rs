//! The folder that a drop would go into opens under the pointer, and closes when it goes on.

use std::path::{Path, PathBuf};
use std::time::Duration;

use qxtui::anim::{AnimId, Easing, Transition};
use qxtui::core::Ui;

use super::{Files, Msg};

const SWINGS: Duration = Duration::from_millis(120);

/// A folder that is not closed.
pub struct Ajar {
    path: PathBuf,
    open: f32,
    /// How far it is to be.
    to: f32,
    run: Option<AnimId>,
}

impl Files {
    /// What is dragged has gone from over the folder `from` to over the folder `to`.
    pub(super) fn open_under(&mut self, ui: &mut Ui<Self>, from: Option<&Path>, to: Option<&Path>) {
        if from == to {
            return;
        }
        if let Some(path) = from {
            self.swing(ui, path, 0.0);
        }
        if let Some(path) = to {
            self.swing(ui, path, 1.0);
        }
    }

    fn swing(&mut self, ui: &mut Ui<Self>, path: &Path, to: f32) {
        let at = self.ajar.iter().position(|one| one.path == path).unwrap_or_else(|| {
            self.ajar.push(Ajar { path: path.to_owned(), open: 0.0, to, run: None });
            self.ajar.len() - 1
        });
        let one = &mut self.ajar[at];
        one.to = to;
        if let Some(run) = one.run.take() {
            ui.cancel(run);
        }
        if ui.theme().shapes.glide == 0 {
            return self.swung(path, to);
        }
        let swing =
            Transition { duration: SWINGS, easing: Easing::OutCubic, ..Transition::default() };
        let path = path.to_owned();
        one.run = Some(ui.animate(one.open, to, swing, move |open| Msg::Ajar(path.clone(), open)));
    }

    /// The folder is so far open now.
    pub(super) fn swung(&mut self, path: &Path, open: f32) {
        self.ajar.retain_mut(|one| {
            if one.path == path {
                one.open = open;
            }
            one.open > 0.0 || one.to > 0.0
        });
        if self.ajar.is_empty() {
            self.peeks.plain.retain(|look, _| look.open == 0);
        }
    }

    /// How far a folder is open, from 0 to 1.
    pub(super) fn openness(&self, path: &Path) -> f32 {
        self.ajar.iter().find(|one| one.path == path).map_or(0.0, |one| one.open)
    }
}
