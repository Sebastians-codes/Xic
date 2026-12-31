//! What a copy or move set out to do, on disk while it runs, so that one cut off by a crash or a
//! power cut can be taken up again.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::fs::{FlockOperation, flock};

use super::Dirs;

/// A copy or move that never came to its end. Give it to [`super::Op::Resume`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub moving: bool,
    pub sources: Vec<PathBuf>,
    pub into: PathBuf,
    pub(super) journal: PathBuf,
}

impl Unfinished {
    /// Forgets it without taking it up.
    pub fn forget(&self) {
        let _ = fs::remove_file(&self.journal);
    }
}

/// Where the job settled on putting one thing.
pub(super) struct Choice {
    pub target: PathBuf,
    /// The folder there is the job's own making, still to be given the original's mode and times.
    pub made: bool,
}

/// A file with its lock. Unlocked by name when dropped: closing alone leaves the lock with a helper
/// that another thread is just starting, which holds the file until it runs its own program.
struct Locked(File);

impl Locked {
    /// None when somebody else has it.
    fn new(file: File) -> Option<Locked> {
        flock(&file, FlockOperation::NonBlockingLockExclusive).ok()?;
        Some(Locked(file))
    }

    /// For a job's own note: [`unfinished`] in another window holds it for the moment it takes
    /// to read, which is waited out.
    fn patiently(file: File) -> Option<Locked> {
        for _ in 0..100 {
            if flock(&file, FlockOperation::NonBlockingLockExclusive).is_ok() {
                return Some(Locked(file));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        None
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = flock(&self.0, FlockOperation::Unlock);
    }
}

/// The note of a running job: locked while it runs, gone when it ends.
pub(super) struct Journal {
    path: PathBuf,
    file: Locked,
    /// By source: what a job taking this one up does again without asking.
    choices: HashMap<PathBuf, Choice>,
    /// The sources of a move that had arrived whole, so that they are gone for that reason.
    left: HashSet<PathBuf>,
    /// The renames that were about to be done: the new name, and the number of what was renamed.
    renamed: HashMap<PathBuf, (PathBuf, u64)>,
    /// There is still something to do: it stays when the job ends.
    pub keep: bool,
}

impl Journal {
    /// None when it can't be written: the job runs all the same.
    pub fn open(dirs: &Dirs, moving: bool, sources: &[PathBuf], into: &Path) -> Option<Journal> {
        let folder = folder(dirs);
        fs::create_dir_all(&folder).ok()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos();
        let path = folder.join(format!("{now}-{}", std::process::id()));
        let file = OpenOptions::new().append(true).create_new(true).open(&path).ok()?;
        let Some(mut file) = Locked::patiently(file) else {
            let _ = fs::remove_file(&path);
            return None;
        };
        let count = sources.len().to_string();
        let mut text = Vec::new();
        for field in
            [if moving { "move" } else { "copy" }.as_bytes(), bytes(into), count.as_bytes()]
                .into_iter()
                .chain(sources.iter().map(|path| bytes(path)))
        {
            text.extend_from_slice(field);
            text.push(0);
        }
        file.0.write_all(&text).ok()?;
        file.0.sync_data().ok()?;
        let (choices, left, renamed) = Default::default();
        Some(Journal { path, file, choices, left, renamed, keep: false })
    }

    /// Takes over the note of a job that was cut off. None when another job has it already.
    pub fn take(job: &Unfinished) -> Option<Journal> {
        let file = OpenOptions::new().read(true).append(true).open(&job.journal).ok()?;
        let file = Locked::patiently(file)?;
        let Note { choices, left, renamed, .. } = parse(&job.journal)?;
        Some(Journal { path: job.journal.clone(), file, choices, left, renamed, keep: false })
    }

    pub fn choice(&self, source: &Path) -> Option<&Choice> {
        self.choices.get(source)
    }

    /// Notes where `source` goes. Not synced: after a power cut the worst is a question.
    pub fn note(&mut self, source: &Path, target: &Path, made: bool) {
        let made = made || self.choice(source).is_some_and(|c| c.made && c.target == target);
        self.entry(if made { b"N" } else { b"M" }, source, target);
        self.choices.insert(source.to_owned(), Choice { target: target.to_owned(), made });
    }

    pub fn has_left(&self, source: &Path) -> bool {
        self.left.contains(source)
    }

    /// Notes that all of `source` is over there and it is about to be removed. Without this a
    /// source that isn't found is one whose drive is away.
    pub fn leaving(&mut self, source: &Path) {
        self.entry(b"D", source, Path::new(""));
        self.left.insert(source.to_owned());
    }

    /// Where `source` was about to be renamed to, and its number on the drive.
    pub fn renamed(&self, source: &Path) -> Option<(&Path, u64)> {
        self.renamed.get(source).map(|(target, inode)| (target.as_path(), *inode))
    }

    pub fn renaming(&mut self, source: &Path, target: &Path, inode: u64) {
        self.entry(format!("R{inode}").as_bytes(), source, target);
        self.renamed.insert(source.to_owned(), (target.to_owned(), inode));
    }

    fn entry(&mut self, kind: &[u8], source: &Path, target: &Path) {
        let mut text = Vec::new();
        for field in [kind, bytes(source), bytes(target)] {
            text.extend_from_slice(field);
            text.push(0);
        }
        let _ = self.file.0.write_all(&text);
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_bytes()
}

fn folder(dirs: &Dirs) -> PathBuf {
    dirs.data.join("files/jobs")
}

/// The copies and moves that were cut off. Those still running, here or in another window, are
/// not among them.
pub fn unfinished(dirs: &Dirs) -> Vec<Unfinished> {
    let mut found: Vec<Unfinished> = fs::read_dir(folder(dirs))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| read(&entry.path()))
        .collect();
    found.sort_by(|a, b| a.journal.cmp(&b.journal));
    found
}

fn read(journal: &Path) -> Option<Unfinished> {
    let _lock = Locked::new(File::open(journal).ok()?)?;
    Some(parse(journal)?.job)
}

/// A journal as read back.
struct Note {
    job: Unfinished,
    choices: HashMap<PathBuf, Choice>,
    left: HashSet<PathBuf>,
    renamed: HashMap<PathBuf, (PathBuf, u64)>,
}

fn parse(journal: &Path) -> Option<Note> {
    let text = fs::read(journal).ok()?;
    // what follows the last end of a field was cut off while it was written
    let whole = &text[..text.iter().rposition(|&b| b == 0)?];
    let mut fields = whole.split(|&b| b == 0);
    let path = |field: &[u8]| PathBuf::from(OsString::from_vec(field.to_vec()));
    let moving = match fields.next()? {
        b"move" => true,
        b"copy" => false,
        _ => return None,
    };
    let into = path(fields.next()?);
    let count: usize = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
    let sources: Vec<PathBuf> = fields.by_ref().take(count).map(path).collect();
    // cut off while it was written itself: nothing was copied yet
    if sources.len() != count {
        return None;
    }
    let (mut choices, mut left) = (HashMap::new(), HashSet::new());
    let mut renamed = HashMap::new();
    while let (Some(kind), Some(source), Some(target)) =
        (fields.next(), fields.next(), fields.next())
    {
        if kind == b"D" {
            left.insert(path(source));
        } else if let Some(inode) = kind.strip_prefix(b"R") {
            if let Some(inode) = std::str::from_utf8(inode).ok().and_then(|n| n.parse().ok()) {
                renamed.insert(path(source), (path(target), inode));
            }
        } else {
            choices.insert(path(source), Choice { target: path(target), made: kind == b"N" });
        }
    }
    let job = Unfinished { moving, sources, into, journal: journal.to_owned() };
    Some(Note { job, choices, left, renamed })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::super::{Control, Event, Op, run};
    use super::*;

    #[test]
    fn a_note_let_go_is_free_though_a_starting_helper_still_holds_the_file() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-journal-lock");
        let _ = fs::remove_dir_all(&root);
        let dirs = Dirs { data: root.join("data"), mounts: Vec::new() };
        let sources = [root.join("d")];
        let mut journal = Journal::open(&dirs, true, &sources, &root.join("into")).unwrap();
        journal.keep = true;
        // the same open file, as a child has it between its fork and its exec
        let held = journal.file.0.try_clone().unwrap();
        drop(journal);
        let found = unfinished(&dirs).remove(0);
        drop(held);

        let mut journal = Journal::take(&found).unwrap();
        journal.keep = true;
        let held = journal.file.0.try_clone().unwrap();
        drop(journal);
        assert!(Journal::take(&found).is_some());
        drop(held);
    }

    #[test]
    fn a_note_being_read_elsewhere_is_waited_for() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-journal-read");
        let _ = fs::remove_dir_all(&root);
        let dirs = Dirs { data: root.join("data"), mounts: Vec::new() };
        let sources = [root.join("d")];
        let mut journal = Journal::open(&dirs, true, &sources, &root.join("into")).unwrap();
        journal.keep = true;
        drop(journal);
        let found = unfinished(&dirs).remove(0);
        let reading = Locked::new(File::open(&found.journal).unwrap()).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(20));
                drop(reading);
            });
            assert!(Journal::take(&found).is_some());
        });
    }

    #[test]
    fn a_job_cut_off_is_found_and_taken_up_without_asking_about_what_arrived() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-journal");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("d")).unwrap();
        fs::create_dir_all(root.join("into")).unwrap();
        for name in ["a", "b"] {
            fs::write(root.join("d").join(name), name).unwrap();
        }
        let dirs = Dirs { data: root.join("data"), mounts: Vec::new() };
        let control = Control::default();
        let sources = [root.join("d")];
        // as a move leaves it when the power goes: "a" is over there but not yet gone from here
        run(
            Op::Copy { sources: sources.to_vec(), into: root.join("into") },
            &dirs,
            &control,
            |_| {},
        );
        fs::remove_file(root.join("into/d/b")).unwrap();
        let mut journal = Journal::open(&dirs, true, &sources, &root.join("into")).unwrap();
        journal.note(&sources[0], &root.join("into/d"), true);
        assert_eq!(unfinished(&dirs), [], "it is running");
        let Journal { path, .. } = &journal;
        let text = fs::read(path).unwrap();
        let cut = path.with_file_name(OsStr::new("cut"));
        fs::write(&cut, text).unwrap();
        drop(journal);

        let found = unfinished(&dirs).remove(0);
        assert_eq!((found.moving, &found.sources[..]), (true, &sources[..]));
        let summary = run(Op::Resume(found), &dirs, &control, |event| {
            assert!(matches!(event, Event::Progress(_)), "{event:?}");
        });
        assert_eq!(summary.failed, []);
        assert!(!root.join("d").exists());
        assert_eq!(fs::read(root.join("into/d/a")).unwrap(), b"a");
        assert_eq!(fs::read(root.join("into/d/b")).unwrap(), b"b");
        assert_eq!(unfinished(&dirs), []);
    }
}
