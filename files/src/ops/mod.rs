//! What is done to files: copy, move, trash, delete, rename, make, undo.
//!
//! Every change is one [`Op`], done by [`run`] on a thread of the caller's: it blocks until the job
//! is over, reports with [`Event`]s and is steered through a [`Control`]. What it returns holds a
//! [`Record`] that [`History`] turns back into ops, so what was done can be undone and redone.
//!
//! All paths are absolute and names are bytes, never read as text on the way to the disk.

mod archive;
mod control;
mod copy;
mod job;
mod journal;
mod pattern;
mod rename;
mod trash;
mod undo;

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::SystemTime;

pub use archive::{Member, list_archive, read_member};
pub use control::{Answer, Control};
pub use copy::mounted;
pub use job::run;
pub use journal::{Unfinished, unfinished};
pub use rename::{Case, Problem, Renaming, Rule, plan_rename};
pub use trash::{Trashed, in_drive_trash, trash_list};
pub use undo::{History, Record, Step};

/// The folders a job works with. Tests make their own.
#[derive(Clone, Debug)]
pub struct Dirs {
    /// `XDG_DATA_HOME`: the trash of the home drive is `data/Trash`.
    pub data: PathBuf,
    /// Where other drives are mounted: their trashes are listed beside the home one.
    pub mounts: Vec<PathBuf>,
}

impl Dirs {
    /// The user's own folders.
    pub fn from_env() -> Dirs {
        trash::user_dirs()
    }
}

#[derive(Clone, Debug)]
pub enum Op {
    /// Into its own folder this duplicates.
    Copy {
        sources: Vec<PathBuf>,
        into: PathBuf,
    },
    Move {
        sources: Vec<PathBuf>,
        into: PathBuf,
    },
    Trash(Vec<PathBuf>),
    /// For good: not undone. The caller asks first.
    Delete(Vec<PathBuf>),
    /// Back to where each came from.
    Restore(Vec<Trashed>),
    /// Out of the trash for good: not undone.
    Purge(Vec<Trashed>),
    /// Each path gets a new name in its folder. Names may swap.
    Rename(Vec<(PathBuf, OsString)>),
    /// A new file, folder or link, with the folders on the way to it.
    Make {
        path: PathBuf,
        what: New,
    },
    /// Adds and takes away permission bits. Links are left alone.
    SetMode {
        paths: Vec<PathBuf>,
        set: u32,
        clear: u32,
        recursive: bool,
    },
    SetOwner {
        paths: Vec<PathBuf>,
        user: Option<u32>,
        group: Option<u32>,
        recursive: bool,
    },
    /// Out of an archive into `into`. All of it: one thing as it is, several in a folder named
    /// after the archive. `only` these [`Member::name`]s: each as it is, without the folders
    /// they are all in.
    Extract {
        archive: PathBuf,
        into: PathBuf,
        only: Vec<PathBuf>,
        passphrase: Option<OsString>,
    },
    /// The format is the one `archive`'s name ends in: zip, 7z, tar.gz, tar.zst, …
    Compress {
        sources: Vec<PathBuf>,
        archive: PathBuf,
    },
    /// A copy or move that was cut off: what arrived is not asked about, the rest is done.
    Resume(Unfinished),
    /// An undo or a redo, made by [`History`].
    Replay(Record),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum New {
    File,
    Folder,
    Link(PathBuf),
}

#[derive(Debug)]
pub enum Event {
    Progress(Progress),
    /// The job waits for [`Control::answer`].
    Conflict(Conflict),
    /// Something failed. The job waits for [`Control::answer`]: retry, skip or cancel.
    Problem {
        path: PathBuf,
        error: String,
    },
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub items_done: u64,
    pub items_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// Bytes a second, lately.
    pub speed: u64,
    pub current: PathBuf,
    /// It is in the journal: cut off from now on, it can be finished later.
    pub noted: bool,
}

/// Something is where something else is to go.
#[derive(Debug)]
pub struct Conflict {
    pub from: Side,
    pub to: Side,
    /// Both are folders, so [`Answer::Merge`] is possible.
    pub folders: bool,
}

#[derive(Debug)]
pub struct Side {
    pub path: PathBuf,
    pub kind: Kind,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Link,
    Other,
}

#[derive(Debug, Default)]
pub struct Summary {
    /// What was done: give it to [`History::add`].
    pub record: Record,
    pub failed: Vec<(PathBuf, String)>,
    pub cancelled: bool,
}
