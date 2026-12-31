//! The parts that wait for the disk.

use std::ffi::OsStr;
use std::io;
use std::ops::Range;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{AtFlags, FileType, Mode, OFlags, RawDir, Statx, StatxFlags, open, statx};

use super::entry::{Entries, Facts, Id, Kind};

/// A thread that panicked has left nothing half done that the others couldn't live with.
pub(super) fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn open_folder(path: &Path) -> io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NONBLOCK;
    Ok(open(path, flags, Mode::empty())?)
}

/// Names as they come from the disk, many at a time.
#[derive(Default)]
pub(super) struct Names {
    bytes: Vec<u8>,
    ends: Vec<(u32, Kind, bool)>,
    inodes: Vec<u64>,
}

impl Names {
    pub fn iter(&self) -> impl Iterator<Item = (&[u8], Kind, bool)> {
        let mut from = 0;
        self.ends.iter().map(move |&(end, kind, link)| {
            let name = &self.bytes[from..end as usize];
            from = end as usize;
            (name, kind, link)
        })
    }

    /// Which file each name is, in the order of [`iter`](Self::iter): what stays with a rename.
    pub fn inodes(&self) -> &[u64] {
        &self.inodes
    }
}

/// Hands over the names in the folder in parts, until `each` answers false.
pub(super) fn read_names(dir: &OwnedFd, mut each: impl FnMut(Names) -> bool) -> io::Result<()> {
    let mut buffer = Vec::<u8>::with_capacity(256 << 10);
    let mut raw = RawDir::new(dir, buffer.spare_capacity_mut());
    let mut names = Names::default();
    while let Some(entry) = raw.next() {
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if name != b"." && name != b".." {
            let kind = entry.file_type();
            names.bytes.extend_from_slice(name);
            let end = names.bytes.len() as u32;
            names.ends.push((end, kind_of(kind), kind == FileType::Symlink));
            names.inodes.push(entry.ino());
        }
        if raw.is_buffer_empty() && !each(std::mem::take(&mut names)) {
            return Ok(());
        }
    }
    Ok(())
}

fn kind_of(kind: FileType) -> Kind {
    match kind {
        FileType::Directory => Kind::Folder,
        FileType::RegularFile => Kind::File,
        FileType::Fifo => Kind::Pipe,
        FileType::Socket => Kind::Socket,
        FileType::BlockDevice => Kind::Block,
        FileType::CharacterDevice => Kind::Char,
        FileType::Symlink | FileType::Unknown => Kind::Unknown,
    }
}

/// What a name stands for now.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    pub kind: Kind,
    pub link: bool,
    pub facts: Option<Facts>,
}

/// None when nothing has that name.
pub(super) fn look_at(dir: BorrowedFd<'_>, name: &[u8]) -> Option<Seen> {
    let ask = |flags: AtFlags| {
        let what = StatxFlags::BASIC_STATS | StatxFlags::BTIME;
        statx(dir, OsStr::from_bytes(name), flags | AtFlags::NO_AUTOMOUNT, what)
    };
    let own = match ask(AtFlags::SYMLINK_NOFOLLOW) {
        Ok(own) => own,
        Err(rustix::io::Errno::NOENT) => return None,
        Err(_) => return Some(Seen { kind: Kind::Unknown, link: false, facts: None }),
    };
    let kind = FileType::from_raw_mode(own.stx_mode.into());
    if kind != FileType::Symlink {
        return Some(Seen { kind: kind_of(kind), link: false, facts: Some(facts(&own)) });
    }
    Some(match ask(AtFlags::empty()) {
        Ok(target) => {
            let kind = kind_of(FileType::from_raw_mode(target.stx_mode.into()));
            Seen { kind, link: true, facts: Some(facts(&target)) }
        }
        Err(_) => Seen { kind: Kind::Broken, link: true, facts: Some(facts(&own)) },
    })
}

fn facts(stat: &Statx) -> Facts {
    let time = |at: rustix::fs::StatxTimestamp| {
        at.tv_sec.saturating_mul(1_000_000_000).saturating_add(at.tv_nsec.into())
    };
    Facts {
        size: stat.stx_size,
        modified: time(stat.stx_mtime),
        accessed: time(stat.stx_atime),
        created: (stat.stx_mask & StatxFlags::BTIME.bits() != 0).then(|| time(stat.stx_btime)),
        mode: stat.stx_mode & 0o7777,
        uid: stat.stx_uid,
        gid: stat.stx_gid,
        links: stat.stx_nlink,
        inode: stat.stx_ino,
    }
}

/// How many entries one thread takes at a time.
const BITE: usize = 32;
/// On a slow disk or a network most of a look is waiting, so more threads than cores pay too.
const THREADS: usize = 8;
/// What has waited this long is handed over rather than held back until there is more.
const HOLD: Duration = Duration::from_millis(50);

/// Looks at many entries: in the order given, but those in view first.
pub(super) struct Round {
    entries: Entries,
    slots: Vec<u32>,
    next: AtomicUsize,
    /// By slot: somebody has it, or it isn't one of ours.
    taken: Vec<AtomicBool>,
    in_view: Mutex<Vec<u32>>,
    any_in_view: AtomicBool,
}

impl Round {
    pub fn new(entries: Entries, slots: Vec<u32>) -> Self {
        let mut taken = Vec::new();
        taken.resize_with(entries.slots() as usize, || AtomicBool::new(true));
        slots.iter().for_each(|&slot| taken[slot as usize] = AtomicBool::new(false));
        Self {
            entries,
            slots,
            next: AtomicUsize::new(0),
            taken,
            in_view: Mutex::default(),
            any_in_view: AtomicBool::new(false),
        }
    }

    /// `slots` come next, the first of them first.
    pub fn look_first(&self, slots: &[u32]) {
        let mut in_view = lock(&self.in_view);
        in_view.clear();
        in_view.extend(slots.iter().rev().filter(|&&slot| (slot as usize) < self.taken.len()));
        self.any_in_view.store(true, Ordering::Relaxed);
    }

    /// The next entry nobody has; `own` is what is left of this thread's bite.
    fn next(&self, own: &mut Range<usize>) -> Option<u32> {
        let free = |slot: u32| !self.taken[slot as usize].swap(true, Ordering::Relaxed);
        loop {
            if self.any_in_view.load(Ordering::Relaxed) {
                let mut in_view = lock(&self.in_view);
                while let Some(slot) = in_view.pop() {
                    if free(slot) {
                        return Some(slot);
                    }
                }
                self.any_in_view.store(false, Ordering::Relaxed);
            }
            if let Some(slot) = own.next().map(|at| self.slots[at]) {
                if free(slot) {
                    return Some(slot);
                }
                continue;
            }
            let from = self.next.fetch_add(BITE, Ordering::Relaxed);
            if from >= self.slots.len() {
                return None;
            }
            *own = from..self.slots.len().min(from + BITE);
        }
    }

    /// `found` gets what was seen, on any thread, and answers false to end it.
    pub fn run(&self, dir: &OwnedFd, found: impl Fn(Vec<(Id, Option<Seen>)>) -> bool + Sync) {
        let work = |own: &mut Range<usize>, until: Option<Instant>| {
            let (mut seen, mut since) = (Vec::new(), Instant::now());
            while let Some(slot) = self.next(own) {
                seen.push((self.entries.id(slot), look_at(dir.as_fd(), self.entries.name(slot))));
                let now = Instant::now();
                let over = until.is_some_and(|until| now >= until);
                if over || seen.len() >= 1024 || now - since >= HOLD {
                    since = now;
                    if !found(std::mem::take(&mut seen)) {
                        return true;
                    }
                    if over {
                        return false;
                    }
                }
            }
            if !seen.is_empty() {
                found(seen);
            }
            true
        };
        // most folders are done before another thread would have started
        let mut own = 0..0;
        if work(&mut own, Some(Instant::now() + Duration::from_micros(300))) {
            return;
        }
        thread::scope(|scope| {
            for _ in 1..THREADS {
                scope.spawn(|| work(&mut (0..0), None));
            }
            work(&mut own, None);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_looks_at_each_once_and_first_at_those_in_view() {
        let place = super::super::place("round");
        let mut entries = Entries::default();
        let slots: Vec<u32> = (0..3000)
            .map(|n| {
                let name = format!("{n}");
                std::fs::write(place.join(&name), "").unwrap();
                entries.add(name.as_bytes(), Kind::Unknown, false)
            })
            .collect();
        std::fs::remove_file(place.join("7")).unwrap();
        let round = Round::new(entries.clone(), slots.clone());
        round.look_first(&slots[2000..2040]);
        let seen = Mutex::new(Vec::new());
        round.run(&open_folder(&place).unwrap(), |some| {
            lock(&seen).extend(some);
            true
        });
        let seen = seen.into_inner().unwrap();
        let mut order: Vec<u32> = seen.iter().map(|(id, _)| entries.slot(*id).unwrap()).collect();
        assert_eq!(order[..20], slots[2000..2020], "one thread alone begins with them");
        order.sort_unstable();
        assert_eq!(order, slots);
        let gone: Vec<Id> = seen.iter().filter(|(_, s)| s.is_none()).map(|(id, _)| *id).collect();
        assert_eq!(gone, [entries.id(slots[7])]);
    }
}
