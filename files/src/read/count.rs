//! How much folders hold: counted by several threads, looked at while they still count, and kept
//! up to date by reading again only the folders that changed.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, Statx, StatxAttributes, StatxFlags};
use rustix::fs::{open, statx};
use rustix::io::Errno;

use super::entry::Kind;
use super::stat::{lock, read_names};

/// A thread waits for the disk far more than it works, and so there are more than cores: with
/// nothing cached the disk answers many at once, and 8 threads left it waiting.
const THREADS: usize = 32;
/// Between two rounds of news while it counts.
const GAP: Duration = Duration::from_millis(60);

/// What a folder holds, with everything below it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Size {
    /// Bytes taken on the disk, the folders' own among them, as `du` counts. A file with several
    /// names takes its room once.
    pub disk: u64,
    /// The lengths of the files, as `ls -l` shows them; also here a file counts once.
    pub bytes: u64,
    /// Everything that isn't a folder, by its names.
    pub files: u64,
    /// The folder itself among them.
    pub folders: u64,
    /// Folders and files the disk wouldn't tell about.
    pub unreadable: u64,
}

impl Size {
    /// `old` is part of this one.
    fn replace(&mut self, old: &Self, new: &Self) {
        self.disk = self.disk - old.disk + new.disk;
        self.bytes = self.bytes - old.bytes + new.bytes;
        self.files = self.files - old.files + new.files;
        self.folders = self.folders - old.folders + new.folders;
        self.unreadable = self.unreadable - old.unreadable + new.unreadable;
    }
}

/// A folder in a [`Count`], the same one for as long as the count lives.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct At(u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FolderState {
    /// Not read yet.
    Waiting,
    Read,
    Unreadable,
    /// Something else is mounted here: another drive, a network place, `/proc`. Not counted.
    Mount,
    /// No longer there.
    Gone,
}

#[derive(Clone, Copy, Debug)]
pub struct CountedFolder<'a> {
    pub at: At,
    pub name: &'a OsStr,
    pub state: FolderState,
    /// So far, while folders below are `left`.
    pub size: Size,
    /// How many folders here and below are still to be read, of those known by now.
    pub left: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct CountedFile<'a> {
    pub name: &'a OsStr,
    pub disk: u64,
    pub bytes: u64,
    /// Another name of this file was counted already: here it adds nothing.
    pub counted_elsewhere: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    /// Of everything, so far.
    pub size: Size,
    /// How many folders are still to be read, of those known by now.
    pub left: u32,
}

impl Progress {
    pub fn is_done(&self) -> bool {
        self.left == 0
    }
}

/// The count of one folder. Links are never followed, and what is mounted below is left out.
/// Clones are the same count; it ends when the last of them is dropped.
#[derive(Clone)]
pub struct Count(Arc<Handle>);

struct Handle(Arc<Shared>);

impl Drop for Handle {
    fn drop(&mut self) {
        self.0.stop();
        // a million folders take a while to be thrown away
        let shared = self.0.clone();
        thread::spawn(move || drop(shared));
    }
}

struct Shared {
    root: Arc<Path>,
    keep_files: bool,
    /// Counts the times the threads were started or stopped; those of an older time go home.
    /// Changed only while the state is held.
    team: AtomicU64,
    state: Mutex<State>,
    more: Condvar,
    over: Condvar,
    send: Mutex<Box<dyn Fn(Progress) + Send>>,
}

/// Two files with the same are one.
type Inode = (u32, u32, u64);

struct Linked {
    /// Where it was counted.
    owner: u32,
    /// Other folders that had a name of it when they were read.
    others: HashSet<u32>,
}

struct State {
    dirs: Vec<Dir>,
    queue: VecDeque<u32>,
    /// How many threads are reading a folder, which may bring more.
    busy: usize,
    working: bool,
    linked: HashMap<Inode, Linked>,
}

struct Dir {
    name: Box<[u8]>,
    /// Which folder of that name it is; another one in its place is read anew.
    inode: u64,
    /// The folder it is in; the first is its own.
    up: u32,
    state: FolderState,
    /// Still to be read, and so among those left; not queued while it is read, nor once the count
    /// was stopped.
    owed: bool,
    queued: bool,
    reading: bool,
    /// It changed after its reading began.
    once_more: bool,
    /// Nothing was there; the folder it is in must say whether it still is.
    missed: bool,
    left: u32,
    /// Without what is in the folders below.
    own: Size,
    total: Size,
    below: Vec<u32>,
    files: Files,
    /// Files in it with more than one name.
    linked: HashSet<Inode>,
}

impl Dir {
    fn new(name: &[u8], up: u32) -> Self {
        Self {
            name: name.into(),
            inode: 0,
            up,
            state: FolderState::Waiting,
            owed: false,
            queued: false,
            reading: false,
            once_more: false,
            missed: false,
            left: 0,
            own: Size::default(),
            total: Size::default(),
            below: Vec::new(),
            files: Files::default(),
            linked: HashSet::new(),
        }
    }
}

#[derive(Default)]
struct Files {
    names: Vec<u8>,
    rows: Vec<FileRow>,
}

struct FileRow {
    /// Where its name ends.
    end: u32,
    counted_elsewhere: bool,
    disk: u64,
    bytes: u64,
}

impl Count {
    /// Counts what is in `root` and all below. `send` is called on another thread, a few times a
    /// second and once more at the end; what there is to see is in [`look`](Self::look).
    pub fn folders(root: impl Into<PathBuf>, send: impl Fn(Progress) + Send + 'static) -> Self {
        Self::start(root.into(), false, Box::new(send))
    }

    /// The same, and keeps the size of each file too; some 40 bytes for each.
    pub fn files(root: impl Into<PathBuf>, send: impl Fn(Progress) + Send + 'static) -> Self {
        Self::start(root.into(), true, Box::new(send))
    }

    fn start(root: PathBuf, keep_files: bool, send: Box<dyn Fn(Progress) + Send>) -> Self {
        let shared = Arc::new(Shared::new(root, keep_files, send));
        shared.read_again(lock(&shared.state), &[0]);
        Self(Arc::new(Handle(shared)))
    }

    pub fn root(&self) -> &Path {
        &self.0.0.root
    }

    /// What was counted until now. Counting waits while this is held, so not for long.
    pub fn look(&self) -> Counted<'_> {
        Counted { root: &self.0.0.root, state: lock(&self.0.0.state) }
    }

    /// Something in this folder changed: it is read again, and of what is below only what is new.
    /// For a file, or a folder not known yet, it is the folder it is in. When a file got another
    /// name, the folder of the old one is to be read again too, or it counts in both.
    pub fn again(&self, path: &Path) {
        let state = lock(&self.0.0.state);
        if let Some(at) = state.nearest(&self.0.0.root, path) {
            self.0.0.read_again(state, &[at]);
        }
    }

    /// Reads this folder and everything below again; the old sizes stay until the new ones come.
    pub fn all_again(&self, path: &Path) {
        let state = lock(&self.0.0.state);
        if let Some(at) = state.nearest(&self.0.0.root, path) {
            let all = state.with_below(at);
            self.0.0.read_again(state, &all);
        }
    }

    /// Ends the counting and keeps what it brought. What wasn't read stays among those `left`,
    /// until [`all_again`](Self::all_again) reads it; [`again`](Self::again) still reads the one
    /// folder it is asked for, and what is new in it.
    pub fn stop(&self) {
        self.0.0.stop();
    }
}

/// The sizes at one moment.
pub struct Counted<'a> {
    root: &'a Path,
    state: MutexGuard<'a, State>,
}

impl Counted<'_> {
    pub const ROOT: At = At(0);

    pub fn progress(&self) -> Progress {
        self.state.progress()
    }

    /// The folder at `path`, if it was found by now.
    pub fn find(&self, path: &Path) -> Option<At> {
        self.state.find(self.root, path).filter(|(_, whole)| *whole).map(|(at, _)| At(at))
    }

    pub fn folder(&self, at: At) -> CountedFolder<'_> {
        let dir = &self.state.dirs[at.0 as usize];
        let name = match at {
            Self::ROOT => self.root.file_name().unwrap_or(self.root.as_os_str()),
            _ => OsStr::from_bytes(&dir.name),
        };
        CountedFolder { at, name, state: dir.state, size: dir.total, left: dir.left }
    }

    /// The folder it is in, None for the first.
    pub fn above(&self, at: At) -> Option<At> {
        (at != Self::ROOT).then(|| At(self.state.dirs[at.0 as usize].up))
    }

    pub fn path(&self, at: At) -> PathBuf {
        self.state.path(self.root, at.0)
    }

    /// The folders right in it, in no order.
    pub fn folders_in(&self, at: At) -> impl Iterator<Item = CountedFolder<'_>> {
        self.state.dirs[at.0 as usize].below.iter().map(|&dir| self.folder(At(dir)))
    }

    /// The files right in it, in no order. None come from a count that keeps only folders.
    pub fn files_in(&self, at: At) -> impl Iterator<Item = CountedFile<'_>> {
        let files = &self.state.dirs[at.0 as usize].files;
        let mut from = 0;
        files.rows.iter().map(move |row| {
            let name = OsStr::from_bytes(&files.names[from..row.end as usize]);
            from = row.end as usize;
            CountedFile {
                name,
                disk: row.disk,
                bytes: row.bytes,
                counted_elsewhere: row.counted_elsewhere,
            }
        })
    }
}

impl State {
    fn new() -> Self {
        Self {
            dirs: vec![Dir::new(b"", 0)],
            queue: VecDeque::new(),
            busy: 0,
            working: false,
            linked: HashMap::new(),
        }
    }

    fn progress(&self) -> Progress {
        Progress { size: self.dirs[0].total, left: self.dirs[0].left }
    }

    /// The deepest known folder on the way to `path`, and whether it is `path` itself.
    fn find(&self, root: &Path, path: &Path) -> Option<(u32, bool)> {
        let mut at = 0;
        for name in path.strip_prefix(root).ok()? {
            let below = &self.dirs[at as usize].below;
            let name = name.as_bytes();
            match below.iter().find(|&&dir| *self.dirs[dir as usize].name == *name) {
                Some(&dir) => at = dir,
                None => return Some((at, false)),
            }
        }
        Some((at, true))
    }

    fn nearest(&self, root: &Path, path: &Path) -> Option<u32> {
        self.find(root, path).map(|(at, _)| at)
    }

    fn with_below(&self, at: u32) -> Vec<u32> {
        let mut all = vec![at];
        let mut next = 0;
        while let Some(&dir) = all.get(next) {
            all.extend_from_slice(&self.dirs[dir as usize].below);
            next += 1;
        }
        all
    }

    fn path(&self, root: &Path, at: u32) -> PathBuf {
        let (mut names, mut dir) = (Vec::new(), at);
        while dir != 0 {
            names.push(OsStr::from_bytes(&self.dirs[dir as usize].name));
            dir = self.dirs[dir as usize].up;
        }
        let mut path = root.to_path_buf();
        path.extend(names.into_iter().rev());
        path
    }

    /// `each` is done to `dir` and to every folder above.
    fn upward(&mut self, mut dir: u32, mut each: impl FnMut(&mut Dir)) {
        loop {
            let of = &mut self.dirs[dir as usize];
            each(of);
            if dir == 0 {
                return;
            }
            dir = of.up;
        }
    }

    fn enqueue(&mut self, dir: u32) {
        let of = &mut self.dirs[dir as usize];
        if of.reading {
            // two at a time could end in the wrong order
            of.once_more = true;
        } else if of.state != FolderState::Gone && !std::mem::replace(&mut of.queued, true) {
            self.queue.push_back(dir);
            if !std::mem::replace(&mut of.owed, true) {
                self.upward(dir, |dir| dir.left += 1);
            }
        }
    }

    /// `dir` was not read to its end.
    fn give_back(&mut self, dir: u32) {
        let of = &mut self.dirs[dir as usize];
        of.reading = false;
        if std::mem::take(&mut of.once_more) {
            self.enqueue(dir);
        }
    }

    /// The next folder to read.
    fn next(&mut self) -> Option<u32> {
        loop {
            let dir = self.queue.pop_front()?;
            let of = &mut self.dirs[dir as usize];
            of.queued = false;
            if of.state != FolderState::Gone {
                of.reading = true;
                return Some(dir);
            }
        }
    }

    /// What reading `dir` brought takes the place of what was known of it.
    fn learn(&mut self, dir: u32, read: Read) {
        let of = &mut self.dirs[dir as usize];
        of.reading = false;
        if of.state == FolderState::Gone {
            return;
        }
        of.owed = false;
        let Read { mut state, mut own, folders, mut files, linked } = read;
        if state == FolderState::Gone {
            if dir != 0 && !std::mem::replace(&mut self.dirs[dir as usize].missed, true) {
                let up = self.dirs[dir as usize].up;
                self.enqueue(up);
                return self.upward(dir, |dir| dir.left -= 1);
            }
            state = FolderState::Unreadable;
            own.unreadable = 1;
        }
        let mut inodes = HashSet::new();
        for Name { inode, row, disk, bytes } in linked {
            let known = self.linked.entry(inode);
            let known = known.or_insert_with(|| Linked { owner: dir, others: HashSet::new() });
            if known.owner == dir && inodes.insert(inode) {
                own.disk += disk;
                own.bytes += bytes;
            } else {
                if known.owner != dir {
                    known.others.insert(dir);
                }
                if let Some(row) = files.rows.get_mut(row) {
                    row.counted_elsewhere = true;
                }
            }
            inodes.insert(inode);
        }
        let of = &mut self.dirs[dir as usize];
        (of.state, of.missed) = (state, false);
        of.files = files;
        let old = std::mem::replace(&mut of.own, own);
        let before = std::mem::take(&mut of.linked);
        let let_go: Vec<Inode> = before.difference(&inodes).copied().collect();
        of.linked = inodes;
        let known = std::mem::take(&mut of.below);
        self.upward(dir, |dir| {
            dir.left -= 1;
            dir.total.replace(&old, &own);
        });
        self.let_go(dir, let_go);

        let mut known: HashMap<Box<[u8]>, u32> =
            known.into_iter().map(|dir| (self.dirs[dir as usize].name.clone(), dir)).collect();
        let (mut below, mut missed) = (Vec::with_capacity(folders.len()), Vec::new());
        let first = self.dirs.len() as u32;
        for (name, inode) in folders {
            // one that is not the folder it was stays among those to be let go
            let old = match known.get(&name) {
                Some(&old) if self.dirs[old as usize].inode == inode => known.remove(&name),
                _ => None,
            };
            missed.extend(old.filter(|&old| self.dirs[old as usize].missed));
            below.push(old.unwrap_or_else(|| {
                let new = Dir { owed: true, queued: true, left: 1, inode, ..Dir::new(&name, dir) };
                self.dirs.push(new);
                self.dirs.len() as u32 - 1
            }));
        }
        let new = first..self.dirs.len() as u32;
        self.dirs[dir as usize].below = below;
        self.upward(dir, |dir| dir.left += new.end - new.start);
        self.queue.extend(new);
        known.into_values().for_each(|gone| self.remove(gone));
        missed.into_iter().for_each(|back| self.enqueue(back));
        if std::mem::take(&mut self.dirs[dir as usize].once_more) {
            self.enqueue(dir);
        }
    }

    /// `dir` has no name of these files any more. One counted there is counted elsewhere now.
    fn let_go(&mut self, dir: u32, inodes: impl IntoIterator<Item = Inode>) {
        for inode in inodes {
            if self.linked.get(&inode).is_some_and(|known| known.owner == dir) {
                // the first of them to be read again counts it
                let others = self.linked.remove(&inode).map(|known| known.others);
                others.into_iter().flatten().for_each(|dir| self.enqueue(dir));
            }
        }
    }

    /// The folder isn't there any more, nor what was below; its parent has let go of it already.
    fn remove(&mut self, dir: u32) {
        let gone = self.with_below(dir);
        let Dir { up, total, left, .. } = self.dirs[dir as usize];
        self.upward(up, |dir| {
            dir.left -= left;
            dir.total.replace(&total, &Size::default());
        });
        for &dir in &gone {
            self.dirs[dir as usize].state = FolderState::Gone;
        }
        for dir in gone {
            let of = &mut self.dirs[dir as usize];
            (of.below, of.files) = (Vec::new(), Files::default());
            (of.own, of.total, of.left) = (Size::default(), Size::default(), 0);
            let linked = std::mem::take(&mut of.linked);
            self.let_go(dir, linked);
        }
    }
}

impl Shared {
    fn new(root: PathBuf, keep_files: bool, send: Box<dyn Fn(Progress) + Send>) -> Self {
        Self {
            root: root.into(),
            keep_files,
            team: AtomicU64::new(0),
            state: Mutex::new(State::new()),
            more: Condvar::new(),
            over: Condvar::new(),
            send: Mutex::new(send),
        }
    }

    fn read_again(self: &Arc<Self>, mut state: MutexGuard<'_, State>, dirs: &[u32]) {
        dirs.iter().for_each(|&dir| state.enqueue(dir));
        // a folder still being read since before a stop is read again when that ends
        let nothing = state.queue.is_empty() && state.busy == 0;
        if nothing || std::mem::replace(&mut state.working, true) {
            drop(state);
            return self.more.notify_all();
        }
        let team = self.team.fetch_add(1, Ordering::SeqCst) + 1;
        for _ in 0..THREADS {
            let shared = self.clone();
            thread::spawn(move || shared.work(team));
        }
        let shared = self.clone();
        thread::spawn(move || shared.tell(team));
    }

    fn stop(&self) {
        let mut state = lock(&self.state);
        self.team.fetch_add(1, Ordering::SeqCst);
        state.working = false;
        for dir in std::mem::take(&mut state.queue) {
            state.dirs[dir as usize].queued = false;
        }
        drop(state);
        self.more.notify_all();
        self.over.notify_all();
    }

    fn is_on(&self, team: u64) -> bool {
        self.team.load(Ordering::SeqCst) == team
    }

    fn work(&self, team: u64) {
        let mut state = lock(&self.state);
        loop {
            if !self.is_on(team) || !state.working {
                return;
            }
            let Some(dir) = state.next() else {
                if state.busy == 0 {
                    state.working = false;
                    drop(state);
                    self.more.notify_all();
                    self.over.notify_all();
                    return;
                }
                state = self.more.wait(state).unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            state.busy += 1;
            let path = state.path(&self.root, dir);
            drop(state);
            let read = Read::folder(&path, dir == 0, self.keep_files, || self.is_on(team));
            match self.finish(team, dir, read) {
                Some(held) => state = held,
                None => return,
            }
        }
    }

    /// Takes in what a thread of `team` read. None when that team was sent home meanwhile.
    fn finish(&self, team: u64, dir: u32, read: Read) -> Option<MutexGuard<'_, State>> {
        let mut state = lock(&self.state);
        state.busy -= 1;
        if !self.is_on(team) {
            state.give_back(dir);
            drop(state);
            // the next team may be waiting for this one folder
            self.more.notify_all();
            return None;
        }
        let before = state.queue.len();
        state.learn(dir, read);
        // of what came, this thread takes one itself
        if state.queue.len() > before + 1 {
            self.more.notify_all();
        }
        Some(state)
    }

    fn tell(&self, team: u64) {
        loop {
            let next = Instant::now() + GAP;
            let mut state = lock(&self.state);
            let over = |state: &State| !self.is_on(team) || !state.working;
            while !over(&state) && Instant::now() < next {
                let left = next.saturating_duration_since(Instant::now());
                let woken = self.over.wait_timeout(state, left);
                state = woken.unwrap_or_else(PoisonError::into_inner).0;
            }
            let over = over(&state);
            drop(state);
            // the last word is the newest; when another team is on already, it has that
            let send = lock(&self.send);
            let progress = lock(&self.state).progress();
            if !self.is_on(team) {
                return;
            }
            send(progress);
            if over {
                return;
            }
        }
    }
}

/// A name of a file that has more of them.
struct Name {
    inode: Inode,
    row: usize,
    disk: u64,
    bytes: u64,
}

/// What reading one folder brought.
struct Read {
    state: FolderState,
    /// Without the files that have several names.
    own: Size,
    folders: Vec<(Box<[u8]>, u64)>,
    files: Files,
    linked: Vec<Name>,
}

impl Read {
    fn nothing(state: FolderState) -> Self {
        let own = Size {
            folders: 1,
            unreadable: u64::from(state == FolderState::Unreadable),
            ..Size::default()
        };
        Self { state, own, folders: Vec::new(), files: Files::default(), linked: Vec::new() }
    }

    fn folder(path: &Path, first: bool, keep_files: bool, go_on: impl Fn() -> bool) -> Self {
        let mut read = Self::nothing(FolderState::Read);
        // the first may be a link or a drive itself, that is what was asked for
        let (at, to) = match first {
            true => (AtFlags::empty(), OFlags::empty()),
            false => (AtFlags::SYMLINK_NOFOLLOW, OFlags::NOFOLLOW),
        };
        // before it is opened, which could mount something
        let stat = match look(CWD, path.as_os_str(), at) {
            Ok(stat) if first || is(&stat, FileType::Directory) => stat,
            Ok(_) | Err(Errno::NOENT | Errno::NOTDIR) => return Self::nothing(FolderState::Gone),
            Err(_) => return Self::nothing(FolderState::Unreadable),
        };
        if !first && is_mount(&stat) {
            return Self::nothing(FolderState::Mount);
        }
        read.own.disk = disk(&stat);
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NONBLOCK | to;
        let Ok(dir) = open(path, flags, Mode::empty()) else {
            read.own.unreadable = 1;
            return Self { state: FolderState::Unreadable, ..read };
        };
        let names = read_names(&dir, |names| {
            for ((name, kind, _), &inode) in names.iter().zip(names.inodes()) {
                if kind == Kind::Folder {
                    read.folders.push((name.into(), inode));
                    continue;
                }
                match look(dir.as_fd(), OsStr::from_bytes(name), AtFlags::SYMLINK_NOFOLLOW) {
                    Ok(stat) if is(&stat, FileType::Directory) => {
                        read.folders.push((name.into(), inode));
                    }
                    Ok(stat) => read.add(name, &stat, keep_files),
                    Err(Errno::NOENT) => {}
                    Err(_) => {
                        read.own.files += 1;
                        read.own.unreadable += 1;
                    }
                }
            }
            go_on()
        });
        if names.is_err() {
            read.own.unreadable += 1;
        }
        read
    }

    fn add(&mut self, name: &[u8], stat: &Statx, keep: bool) {
        self.own.files += 1;
        // a file can have another one mounted over it
        if is_mount(stat) {
            return;
        }
        let (disk, bytes) = (disk(stat), stat.stx_size);
        if stat.stx_nlink > 1 {
            let inode = (stat.stx_dev_major, stat.stx_dev_minor, stat.stx_ino);
            self.linked.push(Name { inode, row: self.files.rows.len(), disk, bytes });
        } else {
            self.own.disk += disk;
            self.own.bytes += bytes;
        }
        if keep {
            self.files.names.extend_from_slice(name);
            let end = self.files.names.len() as u32;
            self.files.rows.push(FileRow { end, counted_elsewhere: false, disk, bytes });
        }
    }
}

fn look(dir: impl AsFd, name: &OsStr, flags: AtFlags) -> Result<Statx, Errno> {
    // what a server said a moment ago will do
    let flags = flags | AtFlags::NO_AUTOMOUNT | AtFlags::STATX_DONT_SYNC;
    let what = StatxFlags::TYPE | StatxFlags::NLINK | StatxFlags::INO | StatxFlags::SIZE;
    statx(dir, name, flags, what | StatxFlags::BLOCKS)
}

fn is(stat: &Statx, kind: FileType) -> bool {
    FileType::from_raw_mode(stat.stx_mode.into()) == kind
}

fn is_mount(stat: &Statx) -> bool {
    stat.stx_attributes.contains(StatxAttributes::MOUNT_ROOT)
}

fn disk(stat: &Statx) -> u64 {
    // whatever the file system's own blocks are, these are always of 512 bytes
    stat.stx_blocks * 512
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_folder_that_went_and_came_back_is_read_again() {
        let folder = |names: &[&str]| Read {
            folders: names.iter().map(|name| (name.as_bytes().into(), 0)).collect(),
            ..Read::nothing(FolderState::Read)
        };
        let mut state = State::new();
        state.enqueue(0);
        for (dir, read) in [
            (0, folder(&["a"])),
            (1, Read::nothing(FolderState::Gone)),
            (0, folder(&["a"])),
            (1, Read::nothing(FolderState::Gone)),
        ] {
            assert_eq!(state.next(), Some(dir));
            state.learn(dir, read);
        }
        // but not for ever, when the disk can't make up its mind
        assert_eq!((state.next(), state.dirs[1].state), (None, FolderState::Unreadable));
        assert_eq!((state.progress().left, state.progress().size.unreadable), (0, 1));
        state.enqueue(1);
        assert_eq!(state.next(), Some(1));
        state.learn(1, folder(&[]));
        assert_eq!(state.dirs[1].state, FolderState::Read);
        assert_eq!((state.progress().left, state.progress().size.unreadable), (0, 0));
        // later it really goes, and only it is asked for
        state.enqueue(1);
        for (dir, read) in [(1, Read::nothing(FolderState::Gone)), (0, folder(&[]))] {
            assert_eq!(state.next(), Some(dir));
            state.learn(dir, read);
        }
        assert_eq!((state.dirs[1].state, state.progress().size.folders), (FolderState::Gone, 1));
    }

    #[test]
    fn another_folder_of_the_same_name_is_read_anew() {
        let place = super::super::place("count-replaced");
        let root = place.join("root");
        fs::create_dir_all(root.join("d")).unwrap();
        fs::write(root.join("d/a"), "1").unwrap();
        let count = Count::folders(&root, |_| {});
        let bytes = || {
            let until = Instant::now() + Duration::from_secs(5);
            while !count.look().progress().is_done() {
                assert!(Instant::now() < until, "nobody reads it");
                thread::sleep(Duration::from_millis(1));
            }
            count.look().folder(Counted::ROOT).size.bytes
        };
        assert_eq!(bytes(), 1);
        fs::rename(root.join("d"), place.join("away")).unwrap();
        fs::create_dir(root.join("d")).unwrap();
        fs::write(root.join("d/b"), "12345").unwrap();
        count.again(&root);
        assert_eq!(bytes(), 5);
    }

    #[test]
    fn a_folder_still_being_read_at_a_stop_is_read_again_when_asked_for() {
        // nothing can be there, so that reading it says unreadable
        let root = PathBuf::from("/dev/null/nothing");
        let shared = Arc::new(Shared::new(root, false, Box::new(|_| {})));
        let mut state = lock(&shared.state);
        state.enqueue(0);
        assert_eq!(state.next(), Some(0));
        (state.busy, state.working) = (1, true);
        drop(state);
        shared.stop();
        shared.read_again(lock(&shared.state), &[0]);
        // the new team has nothing to do yet but wait
        thread::sleep(Duration::from_millis(20));
        assert!(shared.finish(0, 0, Read::nothing(FolderState::Read)).is_none());
        let until = Instant::now() + Duration::from_secs(5);
        while !lock(&shared.state).progress().is_done() {
            assert!(Instant::now() < until, "nobody reads it");
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(lock(&shared.state).dirs[0].state, FolderState::Unreadable);
    }
}
