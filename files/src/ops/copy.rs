//! Copying and moving.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, FileTimes, Metadata, OpenOptions, Permissions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};

use rustix::fs::{
    AtFlags, CWD, FlockOperation, Mode, OFlags, RenameFlags, ResolveFlags, Timespec, Timestamps,
    flock,
};
use rustix::io::Errno;

use super::job::Job;
use super::journal::{Choice, Journal};
use super::{Answer, Kind, New, Step};

const CHUNK: usize = 4 << 20;
const NAME_MAX: usize = 255;

/// Where an item is to go, once anything in the way is dealt with.
enum Place {
    Free(PathBuf),
    Merge(PathBuf),
    Leave,
    /// It is there already.
    Arrived,
}

impl Job<'_> {
    pub(super) fn transfer(&mut self, sources: &[PathBuf], into: &Path, moving: bool) {
        self.record.label(if moving { "move" } else { "copy" }, sources.len());
        let real_into = match fs::canonicalize(into) {
            Ok(path) if path.is_dir() => path,
            Ok(_) => return self.fail(into, "not a folder"),
            Err(error) => return self.fail(into, error),
        };
        let mut items = Vec::new();
        for source in sources {
            let Some(name) = plain_name(source) else {
                self.fail(source, "not a file or folder that can be moved or copied");
                continue;
            };
            let meta = match fs::symlink_metadata(source) {
                Ok(meta) => meta,
                Err(error) if self.resuming && error.kind() == io::ErrorKind::NotFound => {
                    // gone because it was moved, or because its drive is away
                    let target = self.chosen(source).map(|choice| choice.target.clone());
                    let target = target.unwrap_or_else(|| real_into.join(name));
                    let left = self.journal.as_ref().is_some_and(|j| j.has_left(source));
                    let renamed = self.journal.as_ref().and_then(|j| j.renamed(source));
                    let renamed = renamed.is_some_and(|(to, inode)| {
                        fs::symlink_metadata(to).is_ok_and(|meta| meta.ino() == inode)
                    });
                    let moved = moving && (renamed || left && fs::symlink_metadata(target).is_ok());
                    if !moved {
                        self.fail(source, "not there now: is its drive plugged in?");
                    }
                    continue;
                }
                Err(error) => {
                    self.fail(source, error);
                    continue;
                }
            };
            if meta.is_dir()
                && fs::canonicalize(source).is_ok_and(|real| real_into.starts_with(real))
            {
                self.fail(source, "a folder can't go inside itself");
                continue;
            }
            // a move within a drive is one rename: nothing under it needs counting
            let renamed = moving && fs::metadata(into).is_ok_and(|into| into.dev() == meta.dev());
            if renamed {
                self.progress.items_total += 1;
            } else {
                self.count(source);
            }
            items.push((source, into.join(name)));
        }
        // a move by renaming is done at once: only what takes time can be cut off
        let lasting = !moving
            || items.iter().any(|(source, _)| {
                let drive = |path: &Path| fs::symlink_metadata(path).map(|meta| meta.dev()).ok();
                drive(source) != drive(&real_into)
            });
        if lasting && !self.resuming {
            self.journal = Journal::open(self.dirs, moving, sources, into);
            self.send_progress();
        }
        for (source, target) in items {
            if !self.control.go() {
                break;
            }
            if moving {
                self.move_item(source, &target);
            } else {
                self.copy_item(source, &target, true);
            }
        }
        if !self.resuming {
            self.journal = None;
        }
    }

    /// Settles what is at `target` before `source` goes there.
    fn place(&mut self, source: &Path, target: &Path, moving: bool) -> io::Result<Place> {
        let chosen = self.chosen(source).map(|choice| choice.target.clone());
        let target = match &chosen {
            Some(chosen) if self.resuming => chosen.as_path(),
            _ => target,
        };
        let there = match fs::symlink_metadata(target) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Place::Free(target.to_owned()));
            }
            Err(error) => return Err(error),
        };
        let here = fs::symlink_metadata(source)?;
        if (here.dev(), here.ino()) == (there.dev(), there.ino()) {
            // onto itself: a copy duplicates, a move has nothing to do
            if !moving {
                return Ok(Place::Free(free_name(target)));
            }
            if real(source)? != real(target)? {
                return Err(io::Error::other("the same file is there already, under this name"));
            }
            return Ok(Place::Leave);
        }
        if self.resuming {
            // only where this job was already putting things does it go on without asking
            if chosen.is_some() && here.is_dir() && there.is_dir() {
                return Ok(Place::Merge(target.to_owned()));
            }
            if alike(source, &here, target, &there) {
                if !moving {
                    return Ok(Place::Arrived);
                }
                if same_content(source, &here, target)? {
                    File::open(parent_of(target))?.sync_all()?;
                    self.leaving(source);
                    fs::remove_file(source)?;
                    let from = source.to_owned();
                    self.record.push(Step::Moved { from, to: target.to_owned() });
                    return Ok(Place::Arrived);
                }
            }
        }
        let place = self.settle(source, target, &here, &there)?;
        if let (Some(journal), Place::Free(to) | Place::Merge(to)) = (&mut self.journal, &place) {
            journal.note(source, to, false);
        }
        Ok(place)
    }

    /// All of `source` has arrived and it is about to go.
    fn leaving(&mut self, source: &Path) {
        if let Some(journal) = &mut self.journal {
            journal.leaving(source);
        }
    }

    /// `source` is about to be renamed to `target`. Noted before, so that a job cut off between
    /// the two knows where to look.
    fn renaming(&mut self, source: &Path, target: &Path) {
        let Some(journal) = &mut self.journal else { return };
        let Ok(meta) = fs::symlink_metadata(source) else { return };
        // a rename to another drive fails, and its numbers would mean nothing there
        if fs::metadata(parent_of(target)).is_ok_and(|to| to.dev() == meta.dev()) {
            journal.renaming(source, target, meta.ino());
        }
    }

    fn chosen(&self, source: &Path) -> Option<&Choice> {
        self.journal.as_ref()?.choice(source)
    }

    /// Whether the folder `source` was going to was made by this job before it was cut off.
    fn was_made(&self, source: &Path) -> bool {
        self.resuming && self.chosen(source).is_some_and(|choice| choice.made)
    }

    /// The folder a copy or a move makes for `source`.
    fn make_folder(&mut self, source: &Path, target: &Path) -> io::Result<()> {
        make_dir(target)?;
        if let Some(journal) = &mut self.journal {
            journal.note(source, target, true);
        }
        Ok(())
    }

    /// Asks about what is in the way, and does as told.
    fn settle(
        &mut self,
        source: &Path,
        target: &Path,
        here: &Metadata,
        there: &Metadata,
    ) -> io::Result<Place> {
        Ok(match self.ask(source, target)? {
            Answer::KeepBoth => Place::Free(free_name(target)),
            Answer::Merge if here.is_dir() && there.is_dir() => Place::Merge(target.to_owned()),
            // what holds the source can't be thrown away to make room for it
            Answer::Replace if holds(target, source) => Place::Free(free_name(target)),
            Answer::Replace => {
                self.trash_one(target)?;
                Place::Free(target.to_owned())
            }
            _ => Place::Leave,
        })
    }

    /// Copies `source` to `target`. True when all of it arrived. `note` records what is made:
    /// not inside a folder the job made, which is recorded as a whole.
    pub(super) fn copy_item(&mut self, source: &Path, target: &Path, note: bool) -> bool {
        self.at(source);
        let done = self.attempt(source, |job| {
            let meta = fs::symlink_metadata(source)?;
            loop {
                let target = match job.place(source, target, false)? {
                    Place::Free(target) => target,
                    Place::Merge(target) if job.was_made(source) => {
                        if note {
                            job.record.push(Step::Created(target.clone()));
                        }
                        let whole = job.copy_into(source, &target, false);
                        finish_dir(&meta, &target)?;
                        return Ok(whole);
                    }
                    Place::Merge(target) => return Ok(job.copy_into(source, &target, true)),
                    Place::Leave => return Ok(false),
                    Place::Arrived => return Ok(true),
                };
                if !meta.is_dir() {
                    return Ok(match job.copy_leaf(source, &meta, &target, false)? {
                        Place::Free(target) | Place::Merge(target) => {
                            if note {
                                job.record.push(Step::Created(target));
                            }
                            true
                        }
                        Place::Leave => false,
                        Place::Arrived => true,
                    });
                }
                match job.make_folder(source, &target) {
                    // something came there meanwhile: ask about it
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    made => made?,
                }
                if note {
                    job.record.push(Step::Created(target.clone()));
                }
                let whole = job.copy_into(source, &target, false);
                finish_dir(&meta, &target)?;
                return Ok(whole);
            }
        });
        self.progress.items_done += 1;
        done.unwrap_or(false)
    }

    fn copy_into(&mut self, source: &Path, target: &Path, note: bool) -> bool {
        let Some(names) = self.attempt(source, |_| names_in(source)) else { return false };
        let mut whole = true;
        for name in names {
            if !self.control.go() {
                return false;
            }
            whole &= self.copy_item(&source.join(&name), &target.join(&name), note);
        }
        whole
    }

    /// Puts what `make` makes at `to`, a place for `source` that was found free. Something that
    /// has come there since, from another job or program, is asked about like anything else.
    /// Says where it went, or why not.
    fn land(
        &mut self,
        source: &Path,
        to: &Path,
        moving: bool,
        mut make: impl FnMut(&Path) -> io::Result<()>,
    ) -> io::Result<Place> {
        let mut target = to.to_owned();
        loop {
            match make(&target) {
                Ok(()) => return Ok(Place::Free(target)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
            match self.place(source, to, moving)? {
                Place::Free(next) => target = next,
                // only a folder can be merged, and this isn't one
                Place::Merge(_) | Place::Leave => return Ok(Place::Leave),
                Place::Arrived => return Ok(Place::Arrived),
            }
        }
    }

    /// A file, a link or a pipe.
    fn copy_leaf(
        &mut self,
        source: &Path,
        meta: &Metadata,
        target: &Path,
        moving: bool,
    ) -> io::Result<Place> {
        let kind = meta.file_type();
        if kind.is_symlink() {
            let to = fs::read_link(source)?;
            self.land(source, target, moving, |target| {
                symlink(&to, target)?;
                let times = stamps(meta);
                rustix::fs::utimensat(CWD, target, &times, AtFlags::SYMLINK_NOFOLLOW)?;
                Ok(())
            })
        } else if kind.is_file() {
            self.copy_file(source, meta, target, moving)
        } else if std::os::unix::fs::FileTypeExt::is_fifo(&kind) {
            let mode = Mode::from_raw_mode(meta.mode());
            self.land(source, target, moving, |target| Ok(rustix::fs::mkfifoat(CWD, target, mode)?))
        } else {
            Err(io::Error::other("devices and sockets can't be copied"))
        }
    }

    /// Writes beside the target and renames into place, so no half file ever has the final name.
    fn copy_file(
        &mut self,
        source: &Path,
        meta: &Metadata,
        target: &Path,
        moving: bool,
    ) -> io::Result<Place> {
        // held locked until it has its final name: no other job writes into it
        let (part, mut to) = open_part(target)?;
        let before = self.progress.bytes_done;
        // what was copied is kept while a question about the name is open
        let result = self
            .fill(source, meta, &mut to)
            .and_then(|()| self.land(source, target, moving, |target| rename_new(&part, target)));
        if !matches!(result, Ok(Place::Free(_))) {
            self.progress.bytes_done = before;
            let _ = fs::remove_file(&part);
        }
        result
    }

    fn fill(&mut self, source: &Path, meta: &Metadata, to: &mut File) -> io::Result<()> {
        let nofollow = OFlags::NOFOLLOW.bits() as i32;
        let mut from = OpenOptions::new().read(true).custom_flags(nofollow).open(source)?;
        // a part left by a copy that was cut off is taken up where it stops
        let mut had = to.metadata()?.len();
        if had > 0 && (had > meta.len() || !same_start(&mut from, to, had)?) {
            to.set_len(0)?;
            had = 0;
        }
        from.seek(SeekFrom::Start(had))?;
        to.seek(SeekFrom::Start(had))?;
        self.progress.bytes_done += had;
        if had == 0 && rustix::fs::ioctl_ficlone(&*to, &from).is_ok() {
            self.progress.bytes_done += meta.len();
        } else {
            self.pour(&mut from, to)?;
        }
        copy_attributes(&from, to);
        to.set_permissions(meta.permissions())?;
        to.set_times(times(meta))?;
        Ok(())
    }

    fn pour(&mut self, from: &mut File, to: &mut File) -> io::Result<()> {
        let mut buffer = Vec::new();
        loop {
            if !self.control.go() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let copied = if buffer.is_empty() {
                match rustix::fs::copy_file_range(&*from, None, &*to, None, CHUNK) {
                    Ok(copied) => copied,
                    // the two drives can't: by way of a buffer
                    Err(Errno::XDEV | Errno::NOSYS | Errno::INVAL | Errno::OPNOTSUPP) => {
                        buffer.resize(CHUNK / 4, 0);
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                }
            } else {
                let read = from.read(&mut buffer)?;
                to.write_all(&buffer[..read])?;
                read
            };
            if copied == 0 {
                return Ok(());
            }
            self.progress.bytes_done += copied as u64;
            self.tick();
        }
    }

    /// Moves `source` to `target`. True when all of it left.
    pub(super) fn move_item(&mut self, source: &Path, target: &Path) -> bool {
        self.at(source);
        let done = self.attempt(source, |job| {
            if source == target {
                return Ok(false);
            }
            loop {
                let target = match job.place(source, target, true)? {
                    Place::Free(target) => target,
                    Place::Merge(target) => {
                        let made = job.was_made(source);
                        let meta = fs::symlink_metadata(source)?;
                        let whole = job.move_into(source, &target)?;
                        if made {
                            finish_dir(&meta, &target)?;
                        }
                        return Ok(whole);
                    }
                    Place::Leave => return Ok(false),
                    Place::Arrived => return Ok(true),
                };
                job.renaming(source, &target);
                match rename_new(source, &target) {
                    Ok(()) => {
                        let from = source.to_owned();
                        job.record.push(Step::Moved { from, to: target });
                        return Ok(true);
                    }
                    // something came there meanwhile: ask about it
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                        return job.carry(source, &target);
                    }
                    Err(error) => return Err(error),
                }
            }
        });
        self.progress.items_done += 1;
        done.unwrap_or(false)
    }

    /// Empties the folder `source` into the one at `target`.
    fn move_into(&mut self, source: &Path, target: &Path) -> io::Result<bool> {
        // what is in a mounted folder is not this folder's to give away
        if mounted(source) {
            return Err(io::Error::other("a mounted drive can't be moved"));
        }
        let mode = fs::symlink_metadata(source)?.mode();
        // nothing leaves a folder that can't be written to
        let shut = closed(source);
        if let Some(mode) = shut {
            fs::set_permissions(source, Permissions::from_mode(mode | 0o200))?;
        }
        let mut whole = true;
        for name in names_in(source)? {
            if !self.control.go() {
                whole = false;
                break;
            }
            self.progress.items_total += 1;
            whole &= self.move_item(&source.join(&name), &target.join(&name));
        }
        if whole {
            self.leaving(source);
            fs::remove_dir(source)?;
            let path = source.to_owned();
            self.record.push(Step::Unmade { path, what: New::Folder, mode });
        } else if let Some(mode) = shut {
            fs::set_permissions(source, Permissions::from_mode(mode))?;
        }
        Ok(whole)
    }

    /// A move to another drive: each file is copied, checked, and only then deleted.
    fn carry(&mut self, source: &Path, target: &Path) -> io::Result<bool> {
        let meta = fs::symlink_metadata(source)?;
        if !meta.is_dir() {
            let target = &match self.copy_leaf(source, &meta, target, true)? {
                Place::Free(target) | Place::Merge(target) => target,
                Place::Leave => return Ok(false),
                Place::Arrived => return Ok(true),
            };
            if meta.is_file() {
                let written = File::open(target)?;
                written.sync_all()?;
                let now = fs::symlink_metadata(source)?;
                let same = (now.mtime(), now.mtime_nsec()) == (meta.mtime(), meta.mtime_nsec())
                    && same_content(source, &now, target)?;
                if !same {
                    fs::remove_file(target)?;
                    return Err(io::Error::other("changed while it was copied: it stays here"));
                }
                sync_parent(target)?;
            }
            self.leaving(source);
            // tried again by itself: the copy is already there
            if self.attempt(source, |_| fs::remove_file(source)).is_none() {
                self.record.push(Step::Created(target.to_owned()));
                return Ok(false);
            }
            let from = source.to_owned();
            self.record.push(Step::Moved { from, to: target.to_owned() });
            return Ok(true);
        }
        if meta.dev() != fs::symlink_metadata(parent_of(source))?.dev() || mounted(source) {
            return Err(io::Error::other("a mounted drive can't be moved"));
        }
        let mut to = target.to_owned();
        loop {
            match self.make_folder(source, &to) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                made => break made?,
            }
            match self.place(source, target, true)? {
                Place::Free(next) => to = next,
                Place::Merge(there) => return self.move_into(source, &there),
                Place::Leave => return Ok(false),
                Place::Arrived => return Ok(true),
            }
        }
        let target = to.as_path();
        let (mark, asked) = (self.record.len(), self.asked);
        let path = target.to_owned();
        self.record.push(Step::Made { path, what: New::Folder, mode: meta.mode() });
        let mut whole = true;
        for name in names_in(source)? {
            if !self.control.go() {
                whole = false;
                break;
            }
            let (from, to) = (source.join(&name), target.join(&name));
            self.at(&from);
            whole &= self.attempt(&from, |job| job.carry(&from, &to)).unwrap_or(false);
            self.progress.items_done += 1;
        }
        finish_dir(&meta, target)?;
        if whole {
            self.leaving(source);
        }
        if whole && self.attempt(source, |_| fs::remove_dir(source)).is_some() {
            let from = source.to_owned();
            // all of it went, and nobody else's is among it: one step undoes it
            if asked == self.asked {
                self.record.truncate(mark);
                self.record.push(Step::Moved { from, to: target.to_owned() });
            } else {
                self.record.push(Step::Unmade { path: from, what: New::Folder, mode: meta.mode() });
            }
            return Ok(true);
        }
        Ok(false)
    }
}

/// Whether something is mounted on `path`. A bind mount from the same drive has the same device
/// number, so only the kernel's own lookup tells.
pub fn mounted(path: &Path) -> bool {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return true };
    let flags = OFlags::PATH | OFlags::CLOEXEC;
    let Ok(parent) = rustix::fs::open(parent, flags, Mode::empty()) else { return false };
    let found = rustix::fs::openat2(
        &parent,
        name,
        flags | OFlags::NOFOLLOW,
        Mode::empty(),
        ResolveFlags::NO_XDEV,
    );
    matches!(found, Err(Errno::XDEV))
}

/// The last name of an absolute path that has no `..` in it.
pub(super) fn plain_name(path: &Path) -> Option<&OsStr> {
    let plain = path.is_absolute() && !path.components().any(|c| c == Component::ParentDir);
    path.file_name().filter(|_| plain)
}

pub(super) fn parent_of(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new("/"))
}

/// Whether `inside` is `folder` or lies in it, by where the folders really are.
pub(super) fn holds(folder: &Path, inside: &Path) -> bool {
    matches!((real(folder), real(inside)), (Ok(folder), Ok(inside)) if inside.starts_with(&folder))
}

/// Where `path` really is: the folders on the way followed, the item itself not.
fn real(path: &Path) -> io::Result<PathBuf> {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => fs::canonicalize(parent).map(|parent| parent.join(name)),
        _ => fs::canonicalize(path),
    }
}

pub(super) fn names_in(folder: &Path) -> io::Result<Vec<OsString>> {
    fs::read_dir(folder)?.map(|entry| entry.map(|entry| entry.file_name())).collect()
}

/// Renames without ever putting something over something else.
pub(super) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let denied = match rename_once(from, to) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => error,
        done => return done,
    };
    // a folder has to be writable to get another parent: it is for as long as that takes
    let Some(mode) = closed(from) else { return Err(denied) };
    if fs::set_permissions(from, Permissions::from_mode(mode | 0o200)).is_err() {
        return Err(denied);
    }
    let done = rename_once(from, to);
    let now = if done.is_ok() { to } else { from };
    fs::set_permissions(now, Permissions::from_mode(mode))?;
    done
}

/// The mode of a folder that its owner can't write to.
fn closed(path: &Path) -> Option<u32> {
    let meta = fs::symlink_metadata(path).ok()?;
    (meta.is_dir() && meta.mode() & 0o200 == 0).then(|| meta.mode() & 0o7777)
}

fn rename_once(from: &Path, to: &Path) -> io::Result<()> {
    match rustix::fs::renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        // a file system that can't promise it: look first
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {
            if fs::symlink_metadata(to).is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        Err(error) => Err(error.into()),
    }
}

/// The `number`th name a file can have while it is written.
fn part_of(target: &Path, number: u32) -> PathBuf {
    let name = target.file_name().unwrap_or_default().as_bytes();
    let mut part = b".".to_vec();
    part.extend_from_slice(&name[..name.len().min(NAME_MAX - 16)]);
    part.extend_from_slice(b".files-part");
    if number > 1 {
        part.extend_from_slice(format!("-{number}").as_bytes());
    }
    target.with_file_name(OsString::from_vec(part))
}

/// Opens and locks a part for `target` that no other job is writing.
fn open_part(target: &Path) -> io::Result<(PathBuf, File)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).mode(0o600).custom_flags(OFlags::NOFOLLOW.bits() as i32);
    for number in 1..100 {
        let part = part_of(target, number);
        let new = fs::symlink_metadata(&part).is_err();
        let file = match options.clone().create(true).truncate(false).open(&part) {
            Ok(file) => file,
            // one that is there and can't be opened is passed by
            Err(_) if !new => continue,
            Err(error) => return Err(error),
        };
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => continue,
            // no locks on this drive: a part of its own, which nobody else takes up
            Err(_) => {
                if new {
                    let _ = fs::remove_file(&part);
                }
                return own_part(target, &options);
            }
        }
        // its owner may have given it its final name between the two
        let ours = file.metadata()?;
        let there = fs::symlink_metadata(&part);
        if there.is_ok_and(|there| (there.dev(), there.ino()) == (ours.dev(), ours.ino())) {
            return Ok((part, file));
        }
    }
    Err(io::ErrorKind::ResourceBusy.into())
}

fn own_part(target: &Path, options: &OpenOptions) -> io::Result<(PathBuf, File)> {
    let part = free_name(&part_of(target, std::process::id()));
    let file = options.clone().create_new(true).open(&part)?;
    Ok((part, file))
}

/// A name like `path`'s that nothing has: "name (2).ext", "name (3).ext", …
pub(super) fn free_name(path: &Path) -> PathBuf {
    let is_folder = fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    let name = path.file_name().unwrap_or_default().as_bytes();
    // a folder has no extension, nor has ".bashrc"
    let dot = name.iter().rposition(|&b| b == b'.').filter(|&dot| dot > 0 && !is_folder);
    let (stem, extension) = name.split_at(dot.unwrap_or(name.len()));
    let mut number = 2u32;
    loop {
        let tail = format!(" ({number})");
        let room = NAME_MAX.saturating_sub(tail.len() + extension.len());
        let mut next = stem[..stem.len().min(room)].to_vec();
        next.extend_from_slice(tail.as_bytes());
        next.extend_from_slice(extension);
        let next = path.with_file_name(OsString::from_vec(next));
        if fs::symlink_metadata(&next).is_err() {
            return next;
        }
        number += 1;
    }
}

/// Whether `b` looks like what a copy of `a` leaves: a link to the same place, or a file of the
/// same length written at the same moment.
fn alike(a: &Path, one: &Metadata, b: &Path, two: &Metadata) -> bool {
    if one.is_symlink() && two.is_symlink() {
        return fs::read_link(a).ok() == fs::read_link(b).ok();
    }
    one.is_file()
        && two.is_file()
        && (one.len(), one.mtime(), one.mtime_nsec()) == (two.len(), two.mtime(), two.mtime_nsec())
}

/// Whether `target` holds all of `source`, a file or a link that [`alike`] has passed.
fn same_content(source: &Path, meta: &Metadata, target: &Path) -> io::Result<bool> {
    if !meta.is_file() {
        return Ok(true);
    }
    let (mut a, mut b) = (File::open(source)?, File::open(target)?);
    Ok(b.metadata()?.len() == meta.len() && same_start(&mut a, &mut b, meta.len())?)
}

/// Writable until it is filled, whatever the original's permissions.
fn make_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)
}

fn finish_dir(meta: &Metadata, target: &Path) -> io::Result<()> {
    let from = File::open(target)?;
    from.set_permissions(meta.permissions())?;
    from.set_times(times(meta))
}

fn times(meta: &Metadata) -> FileTimes {
    let mut times = FileTimes::new();
    if let Ok(modified) = meta.modified() {
        times = times.set_modified(modified);
    }
    if let Ok(accessed) = meta.accessed() {
        times = times.set_accessed(accessed);
    }
    times
}

fn stamps(meta: &Metadata) -> Timestamps {
    Timestamps {
        last_access: Timespec { tv_sec: meta.atime(), tv_nsec: meta.atime_nsec() as _ },
        last_modification: Timespec { tv_sec: meta.mtime(), tv_nsec: meta.mtime_nsec() as _ },
    }
}

/// Extended attributes, where the target takes them.
fn copy_attributes(from: &File, to: &File) {
    let mut names = vec![0u8; 64 << 10];
    let Ok(length) = rustix::fs::flistxattr(from, &mut names[..]) else { return };
    let mut value = vec![0u8; 64 << 10];
    for name in names[..length].split(|&b| b == 0).filter(|name| !name.is_empty()) {
        if let Ok(size) = rustix::fs::fgetxattr(from, name, &mut value[..]) {
            let _ =
                rustix::fs::fsetxattr(to, name, &value[..size], rustix::fs::XattrFlags::empty());
        }
    }
}

/// Whether the first `length` bytes of both are the same.
fn same_start(a: &mut File, b: &mut File, length: u64) -> io::Result<bool> {
    let (mut one, mut two) = (vec![0u8; CHUNK / 4], vec![0u8; CHUNK / 4]);
    let mut left = length;
    while left > 0 {
        let take = left.min(one.len() as u64) as usize;
        a.read_exact(&mut one[..take])?;
        b.read_exact(&mut two[..take])?;
        if one[..take] != two[..take] {
            return Ok(false);
        }
        left -= take as u64;
    }
    Ok(true)
}

fn sync_parent(path: &Path) -> io::Result<()> {
    File::open(parent_of(path))?.sync_all()
}

pub(super) fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| super::job::kind_of(&meta) == Kind::Folder)
}

#[cfg(test)]
mod tests {
    use super::super::{Control, Dirs, Event, History, Op, run, unfinished};
    use super::*;

    #[test]
    fn a_path_with_no_name_of_its_own_is_never_taken() {
        for bad in ["/", "relative", "/a/..", "/a/../b", ""] {
            assert_eq!(plain_name(Path::new(bad)), None, "{bad}");
        }
        assert_eq!(plain_name(Path::new("/a/b/")), Some(OsStr::new("b")));
    }

    /// As when another job has filled the place after it was found free.
    #[test]
    fn what_came_to_a_free_place_meanwhile_is_asked_about() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-land");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("d")).unwrap();
        fs::create_dir_all(root.join("e")).unwrap();
        fs::write(root.join("d/f"), "mine").unwrap();
        symlink("nowhere", root.join("link")).unwrap();
        for name in ["f", "l", "e/f"] {
            fs::write(root.join(name), "theirs").unwrap();
        }
        let dirs = Dirs { data: root.join("data"), mounts: Vec::new() };
        let control = Control::default();
        let answers = control.clone();
        let mut asked = 0;
        let mut notify = |event| {
            if !matches!(event, Event::Progress(_)) {
                assert!(matches!(event, Event::Conflict(_)), "{event:?}");
                asked += 1;
                answers.answer(Answer::KeepBoth, false);
            }
        };
        let mut job = Job::new(&dirs, &control, &mut notify);
        for (source, target) in [("d/f", "f"), ("link", "l")] {
            let meta = fs::symlink_metadata(root.join(source)).unwrap();
            let place = job.copy_leaf(&root.join(source), &meta, &root.join(target), false);
            let to = root.join(format!("{target} (2)"));
            assert!(matches!(place, Ok(Place::Free(there)) if there == to));
        }
        assert!(job.carry(&root.join("d"), &root.join("e")).unwrap());
        assert_eq!(asked, 3);
        assert_eq!(fs::read(root.join("f")).unwrap(), b"theirs");
        assert_eq!(fs::read(root.join("f (2)")).unwrap(), b"mine");
        assert_eq!(fs::read(root.join("e/f")).unwrap(), b"theirs");
        assert_eq!(fs::read(root.join("e (2)/f")).unwrap(), b"mine");
        assert!(!root.join("d").exists());
    }

    /// Cut off between the rename and whatever would have been noted after it.
    #[test]
    fn a_resume_knows_a_rename_that_did_finish() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-renamed");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("d")).unwrap();
        fs::create_dir_all(root.join("into")).unwrap();
        let dirs = Dirs { data: root.join("data"), mounts: Vec::new() };
        let control = Control::default();
        let sources = [root.join("d")];
        let mut notify = |_| {};
        let mut job = Job::new(&dirs, &control, &mut notify);
        let mut journal = Journal::open(&dirs, true, &sources, &root.join("into")).unwrap();
        journal.keep = true;
        job.journal = Some(journal);
        assert!(job.move_item(&sources[0], &root.join("into/d")));
        job.journal = None;

        let found = unfinished(&dirs).remove(0);
        let summary = run(Op::Resume(found), &dirs, &control, |_| {});
        assert_eq!(summary.failed, []);
        assert_eq!(unfinished(&dirs), []);
    }

    /// The way to another drive, walked on one.
    #[test]
    fn what_is_carried_arrives_whole_and_can_be_carried_back() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-carry");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("d/sub")).unwrap();
        fs::write(root.join("d/sub/f"), "1").unwrap();
        symlink("nowhere", root.join("d/link")).unwrap();
        let dirs = Dirs { data: root.join("data"), mounts: Vec::new() };
        let control = Control::default();
        let mut notify = |_| {};
        let mut job = Job::new(&dirs, &control, &mut notify);
        assert!(job.carry(&root.join("d"), &root.join("e")).unwrap());
        assert!(!root.join("d").exists());
        assert_eq!(fs::read(root.join("e/sub/f")).unwrap(), b"1");
        assert_eq!(job.record.steps().len(), 1);
        let mut history = History::default();
        history.add(job.record);
        run(history.undo().unwrap(), &dirs, &control, |_| {});
        assert_eq!(fs::read(root.join("d/sub/f")).unwrap(), b"1");
        assert!(!root.join("e").exists());
    }
}
