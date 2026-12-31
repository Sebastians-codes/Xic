//! An archive looked into as a folder. Its rows are read from the listing, and nothing in it is
//! changed: a file is taken out to be opened, and copies are unpacked where they are pasted.

use std::ffi::OsStr;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use qxtui::core::Ui;

use super::places::{Loaded, ShelfKind};
use super::{Files, Msg, jobs};
use crate::ops::{self, Member, Op};
use crate::read::{Facts, Hit, Kind};

/// The endings of what can be looked into. A single compressed file is none: it holds nothing
/// to walk through.
const ENDINGS: [&str; 15] = [
    ".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".zip",
    ".7z", ".cpio", ".rar", ".jar", ".iso",
];

/// The largest file taken out to be opened; a larger one is copied out by hand.
const LARGEST: usize = 256 << 20;

/// The last archive listed, so going about in it does not read it again each time.
pub type Listed = Arc<Mutex<Option<(PathBuf, SystemTime, u64, Arc<Vec<Member>>)>>>;

/// What is said where something was to go into one.
pub const ONLY_LOOKED_INTO: &str = "An archive is only looked into";

/// Whether `path` is an archive or lies in one. The disk is asked only where a name says so.
pub fn within(path: &Path) -> bool {
    path.ancestors().any(browsable) && split(path).is_some()
}

pub fn browsable(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_ascii_lowercase();
    let name = name.as_encoded_bytes();
    ENDINGS.iter().any(|ending| name.ends_with(ending.as_bytes()))
}

/// The archive `path` is, or lies in, and the way to it from the archive's top.
pub fn split(path: &Path) -> Option<(&Path, &Path)> {
    if path.is_dir() {
        return None;
    }
    // below a file there is nothing on the disk, so the first that is there is the archive
    let (archive, found) = path.ancestors().find_map(|at| Some((at, at.metadata().ok()?)))?;
    (found.is_file() && browsable(archive))
        .then(|| (archive, path.strip_prefix(archive).unwrap_or(Path::new(""))))
}

fn members(
    archive: &Path,
    listed: &Listed,
    passphrase: Option<&OsStr>,
) -> io::Result<Arc<Vec<Member>>> {
    let found = std::fs::metadata(archive)?;
    let (changed, len) = (found.modified()?, found.len());
    let mut last = listed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((path, at, size, members)) = &*last
        && (path.as_path(), *at, *size) == (archive, changed, len)
    {
        return Ok(members.clone());
    }
    let members = Arc::new(ops::list_archive(archive, passphrase)?);
    *last = Some((archive.to_owned(), changed, len, members.clone()));
    Ok(members)
}

/// The rows of the folder `path` in an archive.
pub fn read(path: &Path, listed: &Listed, passphrase: Option<&OsStr>) -> Loaded {
    let mut loaded = Loaded::default();
    let Some((archive, inner)) = split(path) else {
        loaded.failed = Some("it is gone".to_owned());
        return loaded;
    };
    let members = match members(archive, listed, passphrase) {
        Ok(members) => members,
        Err(error) => {
            loaded.failed = Some(error.to_string());
            return loaded;
        }
    };
    for member in members.iter().filter(|m| m.path.parent() == Some(inner)) {
        let Some(name) = member.path.file_name() else { continue };
        let at = path.join(name);
        let kind = match member.kind {
            ops::Kind::Folder => Kind::Folder,
            _ => Kind::File,
        };
        let facts = Facts {
            size: member.len,
            modified: member.modified,
            accessed: member.modified,
            created: None,
            mode: member.mode,
            uid: 0,
            gid: 0,
            links: 1,
            inode: 0,
        };
        loaded.members.insert(at.clone(), member.name.clone());
        loaded.hits.push(Hit {
            path: at.into(),
            kind,
            link: member.kind == ops::Kind::Link,
            facts: Some(facts),
            spots: Vec::new(),
            lines: [].into(),
            line_count: 0,
        });
    }
    loaded
}

/// A folder of its own below `under`, in the one of this run. What runs that have ended left is
/// taken away; another window's stays, as it may still be shown there.
fn fresh(under: &Path) -> io::Result<PathBuf> {
    let run = under.join(std::process::id().to_string());
    std::fs::create_dir_all(&run)?;
    for left in std::fs::read_dir(under)?.flatten() {
        if !Path::new("/proc").join(left.file_name()).exists() {
            // one that stays is in nobody's way
            let _ = std::fs::remove_dir_all(left.path());
        }
    }
    for number in 1u32.. {
        let at = run.join(number.to_string());
        match std::fs::create_dir(&at) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|()| at),
        }
    }
    Err(io::Error::other("no folder is free"))
}

/// Takes the member `name` out into a folder of its own below `under`, to be read only.
fn take_out(
    archive: &Path,
    name: &Path,
    passphrase: Option<&OsStr>,
    under: &Path,
) -> Result<PathBuf, String> {
    let said = |error: io::Error| error.to_string();
    let bytes =
        ops::read_member(archive, name, passphrase, LARGEST).map_err(
            |error| match jobs::is_locked(&error.to_string()) {
                true => "It is encrypted: copy it out to be asked for the passphrase".to_owned(),
                false => said(error),
            },
        )?;
    if bytes.len() >= LARGEST {
        return Err("Too large to open from here: copy it out".to_owned());
    }
    let file = name.file_name().ok_or("It has no name")?;
    let at = fresh(under).map_err(said)?.join(file);
    std::fs::write(&at, bytes).map_err(said)?;
    std::fs::set_permissions(&at, PermissionsExt::from_mode(0o400)).map_err(said)?;
    Ok(at)
}

impl Files {
    pub(super) fn in_archive(&self) -> bool {
        self.shelf_kind() == Some(ShelfKind::Archive)
    }

    /// Says so and answers true where the rows are an archive's: nothing there can be changed.
    pub(super) fn only_looked_into(&self, ui: &mut Ui<Self>) -> bool {
        let inside = self.in_archive();
        if inside {
            ui.toast("An archive is only looked into: copy out what you want to change");
        }
        inside
    }

    /// The archive shown, and what it calls each of `paths`.
    pub(super) fn members_of(&self, paths: &[PathBuf]) -> Option<(PathBuf, Vec<PathBuf>)> {
        let shelf = self.tab().shelf.as_ref()?;
        let (archive, _) = split(self.tab().folder.path())?;
        let names: Vec<PathBuf> =
            paths.iter().filter_map(|path| shelf.members().get(path).cloned()).collect();
        (!names.is_empty()).then(|| (archive.to_owned(), names))
    }

    /// Holds what is chosen in an archive, to be unpacked where it is pasted.
    pub(super) fn hold_inside(&mut self, ui: &mut Ui<Self>) {
        let paths = self.listing().targets();
        let Some(held) = self.members_of(&paths) else { return };
        let what = match paths.as_slice() {
            [one] => format!("“{}”", jobs::shown(one)),
            many => format!("{} items", many.len()),
        };
        ui.toast(format!("Copied {what}{}", self.paste_with(ui)));
        self.held.clear();
        self.held_inside = Some(held);
    }

    /// Unpacks what was copied out of an archive into `into`.
    pub(super) fn paste_inside(&mut self, ui: &mut Ui<Self>, into: PathBuf) {
        let Some((archive, only)) = self.held_inside.clone() else { return };
        self.unpack(ui, archive, only, into);
    }

    /// Unpacks what is chosen in an archive into `into`, without holding it.
    pub(super) fn unpack_chosen(&mut self, ui: &mut Ui<Self>, into: PathBuf) {
        if let Some((archive, only)) = self.members_of(&self.listing().targets()) {
            self.unpack(ui, archive, only, into);
        }
    }

    /// Unpacks the members `only` of `archive` into `into`.
    pub(super) fn unpack(
        &mut self,
        ui: &mut Ui<Self>,
        archive: PathBuf,
        only: Vec<PathBuf>,
        into: PathBuf,
    ) {
        let passphrase = self.keys.get(&archive).cloned();
        self.start(ui, Op::Extract { archive, into, only, passphrase });
    }

    /// Takes a file out of the archive shown, off the window's thread, and then opens it as
    /// `hands_on` says: by a program, or only here.
    pub(super) fn open_member(&mut self, ui: &mut Ui<Self>, path: PathBuf, hands_on: bool) {
        let Some((archive, names)) = self.members_of(std::slice::from_ref(&path)) else { return };
        let under = self.env.cache.join("inside");
        let passphrase = self.keys.get(&archive).cloned();
        let sender = ui.sender();
        std::thread::spawn(move || {
            let taken = take_out(&archive, &names[0], passphrase.as_deref(), &under);
            sender.post(Msg::TakenOut(taken, hands_on));
        });
    }
}

#[cfg(test)]
mod tests;
