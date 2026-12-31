//! Everything below a folder: names in lists that only grow, so that they can be searched while
//! the disk is still being read.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard};
use std::thread;
use std::time::Instant;

use rustix::fs::{fstat, fstatfs};

use super::entry::Kind;
use super::key::fold;
use super::stat::{lock, look_at, open_folder, read_names};

pub(super) const THREADS: usize = 8;
/// A part of this many names is searched in a fraction of a millisecond.
const PART: usize = 4096;

/// Full of names nobody gave: what is below stands after everything else.
const NOISE: [&[u8]; 6] = [b".git", b"node_modules", b".cache", b"__pycache__", b".venv", b".svn"];

pub(super) struct Dir {
    /// The folder it is in, always before it in the list. The first is its own.
    pub up: u32,
    pub depth: u16,
    pub noise: bool,
    pub name: Box<[u8]>,
}

struct Row {
    /// Where its name ends.
    name: u32,
    /// Where its folded name ends, the 0 after it counted in.
    folded: u32,
    dir: u32,
    kind: Kind,
    link: bool,
}

/// Names in the order they were read; never changed once others see it.
#[derive(Default)]
pub(super) struct Part {
    names: Vec<u8>,
    /// Each with a 0 after it, so that no word is found across two of them.
    pub folded: Vec<u8>,
    rows: Vec<Row>,
}

impl Part {
    fn add(&mut self, name: &[u8], dir: u32, kind: Kind, link: bool) {
        self.names.extend_from_slice(name);
        fold(name, &mut self.folded);
        self.folded.push(0);
        let (name, folded) = (self.names.len() as u32, self.folded.len() as u32);
        self.rows.push(Row { name, folded, dir, kind, link });
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn name(&self, row: usize) -> &[u8] {
        let from = row.checked_sub(1).map_or(0, |before| self.rows[before].name);
        &self.names[from as usize..self.rows[row].name as usize]
    }

    /// Where the folded name of `row` stands in `folded`.
    pub fn folded_at(&self, row: usize) -> std::ops::Range<usize> {
        let from = row.checked_sub(1).map_or(0, |before| self.rows[before].folded);
        from as usize..self.rows[row].folded as usize - 1
    }

    pub fn dir(&self, row: usize) -> u32 {
        self.rows[row].dir
    }

    /// A link's target is not looked at: its kind is unknown.
    pub fn kind(&self, row: usize) -> (Kind, bool) {
        (self.rows[row].kind, self.rows[row].link)
    }
}

#[derive(Default)]
pub(super) struct Grown {
    pub parts: Vec<Arc<Part>>,
    pub names: usize,
    pub unreadable: usize,
    pub done: bool,
}

#[derive(Default)]
struct Queue {
    dirs: VecDeque<u32>,
    /// How many threads are reading a folder, which may put more in.
    busy: usize,
}

pub(super) struct Tree {
    pub root: Arc<Path>,
    hidden: bool,
    pub stop: AtomicBool,
    dirs: RwLock<Vec<Dir>>,
    queue: Mutex<Queue>,
    more: Condvar,
    grown: Mutex<Grown>,
    news: Condvar,
    left: AtomicUsize,
}

impl Tree {
    /// Begins to read; near folders come before those further down.
    pub fn read(root: Arc<Path>, hidden: bool) -> Arc<Self> {
        let first = Dir { up: 0, depth: 0, noise: false, name: Box::default() };
        let tree = Arc::new(Self {
            root,
            hidden,
            stop: AtomicBool::new(false),
            dirs: RwLock::new(vec![first]),
            queue: Mutex::new(Queue { dirs: [0].into(), busy: 0 }),
            more: Condvar::new(),
            grown: Mutex::default(),
            news: Condvar::new(),
            left: AtomicUsize::new(THREADS),
        });
        for _ in 0..THREADS {
            let tree = tree.clone();
            thread::spawn(move || tree.work());
        }
        tree
    }

    pub fn end(&self) {
        self.stop.store(true, Ordering::SeqCst);
        drop(lock(&self.queue));
        self.more.notify_all();
    }

    pub fn dirs(&self) -> RwLockReadGuard<'_, Vec<Dir>> {
        self.dirs.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wakes those who [`wait`](Self::wait), to look whether they still have to.
    pub fn wake(&self) {
        drop(lock(&self.grown));
        self.news.notify_all();
    }

    /// Until `ready`, or the time is up.
    pub fn wait(
        &self,
        until: Option<Instant>,
        ready: impl Fn(&Grown) -> bool,
    ) -> MutexGuard<'_, Grown> {
        let mut grown = lock(&self.grown);
        while !ready(&grown) {
            grown = match until.map(|until| until.saturating_duration_since(Instant::now())) {
                Some(left) if left.is_zero() => break,
                Some(left) => {
                    let woken = self.news.wait_timeout(grown, left);
                    woken.unwrap_or_else(PoisonError::into_inner).0
                }
                None => self.news.wait(grown).unwrap_or_else(PoisonError::into_inner),
            };
        }
        grown
    }

    pub fn path_of(&self, dirs: &[Dir], dir: u32, name: &[u8]) -> PathBuf {
        let mut names = vec![name];
        let mut at = dir;
        while at != 0 {
            names.push(&dirs[at as usize].name);
            at = dirs[at as usize].up;
        }
        let mut path = self.root.to_path_buf();
        names.iter().rev().for_each(|name| path.push(OsStr::from_bytes(name)));
        path
    }

    fn work(&self) {
        let mut part = Part::default();
        let own = rustix::fs::stat(&*self.root).map(|stat| stat.st_dev).ok();
        while let Some(dir) = self.next(&mut part) {
            let below = self.read_dir(dir, own, &mut part);
            let mut queue = lock(&self.queue);
            queue.busy -= 1;
            queue.dirs.extend(below.clone());
            let over = queue.busy == 0 && queue.dirs.is_empty();
            drop(queue);
            match below.len() {
                0 if !over => {}
                1 => self.more.notify_one(),
                _ => self.more.notify_all(),
            }
            if part.len() >= PART {
                self.hand_over(&mut part);
            }
        }
        self.hand_over(&mut part);
        if self.left.fetch_sub(1, Ordering::SeqCst) == 1 {
            lock(&self.grown).done = true;
            self.news.notify_all();
        }
    }

    /// The next folder to read, None when there are no more.
    fn next(&self, part: &mut Part) -> Option<u32> {
        let mut queue = lock(&self.queue);
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(dir) = queue.dirs.pop_front() {
                queue.busy += 1;
                return Some(dir);
            }
            if queue.busy == 0 {
                return None;
            }
            if part.len() > 0 {
                // while this thread waits, others may search what it has
                drop(queue);
                self.hand_over(part);
                queue = lock(&self.queue);
                continue;
            }
            queue = self.more.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn hand_over(&self, part: &mut Part) {
        if part.len() > 0 {
            let part = Arc::new(std::mem::take(part));
            let mut grown = lock(&self.grown);
            grown.names += part.len();
            grown.parts.push(part);
            drop(grown);
            self.news.notify_all();
        }
    }

    /// Adds what is in `dir` to `part`, and answers with the folders among it.
    fn read_dir(&self, dir: u32, own: Option<u64>, part: &mut Part) -> std::ops::Range<u32> {
        let (path, depth, noise) = {
            let dirs = self.dirs();
            let of = &dirs[dir as usize];
            (self.path_of(&dirs, of.up, &of.name), of.depth, of.noise)
        };
        let unreadable = || {
            lock(&self.grown).unreadable += 1;
            0..0
        };
        let Ok(fd) = open_folder(if dir == 0 { &self.root } else { &path }) else {
            return unreadable();
        };
        let elsewhere = fstat(&fd).is_ok_and(|stat| Some(stat.st_dev) != own);
        if elsewhere && fstatfs(&fd).is_ok_and(|fs| no_files(fs.f_type as u64)) {
            return 0..0;
        }
        let mut below = Vec::new();
        let read = read_names(&fd, |names| {
            for (name, mut kind, link) in names.iter() {
                if !self.hidden && name.starts_with(b".") {
                    continue;
                }
                if kind == Kind::Unknown && !link {
                    kind = look_at(fd.as_fd(), name).map_or(kind, |seen| seen.kind);
                }
                part.add(name, dir, kind, link);
                // a link to a folder may lead back up
                if kind == Kind::Folder && !link {
                    let noise = noise || NOISE.contains(&name);
                    let depth = depth.saturating_add(1);
                    below.push(Dir { up: dir, depth, noise, name: name.into() });
                }
            }
            !self.stop.load(Ordering::Relaxed)
        });
        if read.is_err() {
            unreadable();
        }
        if below.is_empty() {
            return 0..0;
        }
        let mut dirs = self.dirs.write().unwrap_or_else(PoisonError::into_inner);
        let from = dirs.len() as u32;
        dirs.extend(below);
        from..dirs.len() as u32
    }
}

/// File systems made up by the kernel: millions of names, and none of a file somebody keeps.
fn no_files(kind: u64) -> bool {
    [
        0x9fa0,      // proc
        0x6265_6572, // sysfs
        0x0027_e0eb, // cgroup
        0x6367_7270, // cgroup2
        0x6462_6720, // debugfs
        0x7472_6163, // tracefs
        0x7363_6673, // securityfs
        0x6265_6570, // configfs
        0xcafe_4a11, // bpf
        0x6573_5543, // fusectl
        0x1cd1,      // devpts
        0x0187,      // autofs: looking inside would mount things
    ]
    .contains(&(kind & 0xffff_ffff))
}
