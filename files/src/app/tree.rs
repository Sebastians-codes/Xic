//! The folder as a tree: folders unfold in its rows, in place.

use std::ffi::OsString;
use std::ops::Range;
use std::path::{Path, PathBuf};

use qxtui::core::Ui;

use super::{Files, Tab, jobs};
use crate::read::{Look, Shown};
use crate::settings::View as ViewKind;

impl Tab {
    /// Whether folders unfold in the rows of its folder.
    pub(super) fn is_tree(&self) -> bool {
        self.view.view == ViewKind::Tree && self.shelf.is_none()
    }

    /// The folder's news.
    pub(super) fn update(&mut self, shown: Shown) {
        if self.is_tree() {
            self.tree.set_root(shown);
            self.grow();
        } else {
            self.tree.end(&self.folder);
            self.folder_listing().update(shown);
        }
    }

    /// Shows the folder as a tree, or no longer, where the view has changed.
    pub(super) fn fit_tree(&mut self) {
        if self.is_tree() == self.tree.is_on() {
            return;
        }
        let listing = self.folder_listing();
        let Some(shown) = listing.shown.clone() else { return };
        while let Some(above) = shown.row_above(listing.cursor) {
            listing.go_out(above);
        }
        let own = if self.is_tree() { Some(shown) } else { self.tree.end(&self.folder) };
        if let Some(own) = own {
            self.update(own);
        }
    }

    /// Takes in what is unfolded now.
    pub(super) fn grow(&mut self) {
        let look = self.folder_listing().look.clone();
        if let Some(shown) = self.tree.shown(&self.folder, &look) {
            self.folder_listing().update(shown);
        }
    }

    pub(super) fn set_look(&mut self, look: Look) {
        self.tree.set_look(&look);
        self.folder.set_look(look);
    }

    pub(super) fn refresh(&self) {
        self.folder.refresh();
        self.tree.refresh();
    }

    pub(super) fn in_view(&mut self, rows: Range<usize>) {
        match self.tree.is_on() {
            true => self.tree.in_view(&self.folder, rows),
            false => self.folder.in_view(rows),
        }
    }

    /// What entries of `folder` are to be sought as; `None` where they don't show.
    pub(super) fn sought(&self, folder: &Path, names: &[OsString]) -> Option<Vec<OsString>> {
        let root = self.folder.path();
        let shows = folder == root || self.tree.shows(folder);
        let way = folder.strip_prefix(root).ok().filter(|_| shows)?;
        Some(names.iter().map(|name| way.join(name).into_os_string()).collect())
    }
}

impl Files {
    /// Unfolds the folder in the row `at`, or folds it up.
    pub(super) fn fold(&mut self, at: usize, open: bool) {
        let tab = self.tab_mut();
        let Some(shown) = tab.listing.shown.clone() else { return };
        let Some(entry) = shown.get(at).filter(|e| shown.unfolded(e) == Some(!open)) else {
            return;
        };
        if !open && shown.rows_below(at).contains(&tab.listing.cursor) {
            tab.listing.go_out(at);
        }
        // what was clicked stays under the pointer, wherever the cursor is
        tab.listing.stay();
        tab.tree.set(&shown.path_of(&entry), open);
        tab.grow();
    }

    /// The arrows to the side: into the folder under the cursor, and out of it again.
    pub(super) fn step_through(&mut self, into: bool, extend: bool) {
        let listing = self.listing();
        let Some(at) = listing.cursor_row() else { return self.moving().step(0, extend) };
        let Some(shown) = &listing.shown else { return };
        let open = shown.get(at).and_then(|entry| shown.unfolded(&entry));
        let to = match (into, open) {
            (true, Some(false)) | (false, Some(true)) => return self.fold(at, into),
            (true, _) => shown.rows_below(at).next(),
            (false, _) => shown.row_above(at),
        };
        if let Some(to) = to {
            self.moving().step(to as isize - at as isize, extend);
        }
    }

    /// Takes in `shown` if it is of a folder unfolded in the tab at `at`.
    pub(super) fn unfolded(&mut self, ui: &mut Ui<Self>, at: usize, shown: &mut Option<Shown>) {
        let tab = &mut self.tabs[at];
        if tab.tree.take(shown) {
            tab.grow();
        }
        if let Some((path, error)) = tab.tree.refused() {
            ui.toast(format!("{}: {error}", jobs::shown(&path)));
        }
    }

    /// Where something new goes: the folder that the cursor's row lies in.
    pub(super) fn place(&self) -> PathBuf {
        let listing = self.listing();
        let entry = listing.cursor_row().and_then(|at| listing.entry(at));
        let shown = listing.shown.as_ref().filter(|shown| shown.is_tree());
        let folder = shown.zip(entry).map(|(shown, entry)| shown.folder_of(&entry).to_owned());
        folder.unwrap_or_else(|| self.tab().folder.path().to_owned())
    }

    /// Names `folder` where it is not the one the tab shows, for the title of a question.
    pub(super) fn said_of(&self, folder: &Path) -> Option<String> {
        (folder != self.tab().folder.path()).then(|| jobs::shown(folder))
    }
}

#[cfg(test)]
mod tests;
