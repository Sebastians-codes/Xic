//! How each folder was last looked at, where each keeps its own. A file of its own: nobody
//! writes it by hand.

use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use super::file::{text, write};
use super::{Choice, GridSize, Settings, View};
use crate::read::Sort;

const NAME: &str = "folders";
/// The folders longest not changed are forgotten past this many.
const KEPT: usize = 2000;

/// What a folder can have of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FolderView {
    pub view: View,
    pub grid_size: GridSize,
    pub sort: Sort,
    pub descending: bool,
}

impl FolderView {
    /// The one all folders share.
    pub fn of(settings: &Settings) -> FolderView {
        let Settings { view, grid_size, sort, descending, .. } = *settings;
        FolderView { view, grid_size, sort, descending }
    }

    fn line(&self) -> String {
        let backwards = if self.descending { "down" } else { "up" };
        let (view, size) = (self.view.word(), self.grid_size.word());
        format!("{view} {size} {} {backwards}", self.sort.word())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folders {
    /// The one changed last at the end.
    own: Vec<(PathBuf, FolderView)>,
}

impl Folders {
    /// What can't be read is taken for nothing: these are conveniences.
    pub fn load(folder: &Path) -> Folders {
        let text = text(folder, NAME).unwrap_or_default();
        Folders { own: text.split(|&b| b == b'\n').filter_map(entry).collect() }
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        let mut out = Vec::new();
        for (path, view) in &self.own {
            out.extend_from_slice(view.line().as_bytes());
            out.push(b' ');
            escape(path.as_os_str().as_bytes(), &mut out);
            out.push(b'\n');
        }
        write(folder, NAME, &out)
    }

    /// Takes over what became different from `before` to `now`, and leaves every other folder.
    pub fn take(&mut self, before: &Folders, now: &Folders) {
        for (path, _) in &before.own {
            if !now.own.iter().any(|(of, _)| of == path) {
                self.forget(path);
            }
        }
        for one in now.own.iter().filter(|one| !before.own.contains(one)) {
            self.forget(&one.0);
            self.own.push(one.clone());
        }
        let over = self.own.len().saturating_sub(KEPT);
        self.own.drain(..over);
    }

    /// How `path` is looked at.
    pub fn view(&self, path: &Path, settings: &Settings) -> FolderView {
        let own = self.own.iter().rev().find(|(of, _)| of == path);
        match own {
            Some(&(_, view)) if settings.folder_views => view,
            _ => FolderView::of(settings),
        }
    }

    /// Whether `path` is looked at in a way of its own.
    pub fn has(&self, path: &Path, settings: &Settings) -> bool {
        settings.folder_views && self.own.iter().any(|(of, _)| of == path)
    }

    /// `path` is looked at like this from now: for itself, or for all where they share one.
    /// True when `settings` changed.
    pub fn set(&mut self, path: &Path, view: FolderView, settings: &mut Settings) -> bool {
        self.forget(path);
        if !settings.folder_views {
            return share(view, settings);
        }
        // the shared view chosen for a folder of pictures keeps it from being a grid by itself
        if view != FolderView::of(settings) || settings.grid_for_pictures {
            self.own.push((path.to_owned(), view));
            let over = self.own.len().saturating_sub(KEPT);
            self.own.drain(..over);
        }
        false
    }

    /// Back to what all folders share.
    pub fn forget(&mut self, path: &Path) {
        self.own.retain(|(of, _)| of != path);
    }

    /// "Use for all folders". True when `settings` changed.
    pub fn use_for_all(&mut self, view: FolderView, settings: &mut Settings) -> bool {
        self.own.clear();
        share(view, settings)
    }
}

fn share(view: FolderView, settings: &mut Settings) -> bool {
    if view == FolderView::of(settings) {
        return false;
    }
    let FolderView { view, grid_size, sort, descending } = view;
    (settings.view, settings.grid_size) = (view, grid_size);
    (settings.sort, settings.descending) = (sort, descending);
    true
}

fn entry(line: &[u8]) -> Option<(PathBuf, FolderView)> {
    let mut fields = line.splitn(5, |&b| b == b' ');
    let mut word = || std::str::from_utf8(fields.next()?).ok();
    let view = View::from_word(word()?)?;
    let grid_size = GridSize::from_word(word()?)?;
    let sort = Sort::from_word(word()?)?;
    let descending = word()? == "down";
    let path = PathBuf::from(OsString::from_vec(unescape(fields.next()?)));
    path.is_absolute().then_some((path, FolderView { view, grid_size, sort, descending }))
}

/// A name may hold a line break, which would end the line.
pub(super) fn escape(path: &[u8], out: &mut Vec<u8>) {
    for &byte in path {
        match byte {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            byte => out.push(byte),
        }
    }
}

pub(super) fn unescape(text: &[u8]) -> Vec<u8> {
    let mut bytes = text.iter().copied();
    let mut out = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'\\' if bytes.clone().next() == Some(b'n') => {
                bytes.next();
                b'\n'
            }
            b'\\' => bytes.next().unwrap_or(b'\\'),
            byte => byte,
        });
    }
    out
}
