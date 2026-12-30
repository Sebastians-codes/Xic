//! The file the open windows are remembered in. It is the user's alone, and
//! is read and written off the loop, by a thread that lives for one of the
//! two: a sync waits for the disk, on a busy one for more than a second.

use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use crate::log::Level;
use crate::reopen::{self, MOST_TEXT, Plan};

use super::desktop_entries;

/// What is to be written.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Note {
    /// All but the programs.
    pub text: String,
    /// The number the text gives each process, and the system's.
    pub processes: Vec<(u32, u32)>,
}

/// The file `given` by name, and none if that is empty; else the usual one.
pub fn chosen(
    given: Option<OsString>,
    state: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    match given {
        Some(given) => (!given.is_empty()).then(|| given.into()),
        None => usual(state, home),
    }
}

/// Where the session keeps it: `xic/reopen` among the user's state.
fn usual(state: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let state = state.filter(|p| p.is_absolute());
    let state = state.or_else(|| Some(home?.join(".local/state")))?;
    Some(state.join("xic/reopen"))
}

/// The note while a start opens its windows: found by the next start, that one
/// failed meanwhile.
pub fn trying(path: &Path) -> PathBuf {
    beside(path, ".trying")
}

/// The note of a start that failed or was told to open nothing, for `xic
/// reopen`; the next start drops it.
pub fn kept(path: &Path) -> PathBuf {
    beside(path, ".kept")
}

/// What was read of a note.
#[derive(Debug, Default)]
pub struct Found {
    /// There is one, so windows were to be opened again when it was written.
    pub noted: bool,
    /// What is to start for its windows.
    pub plan: Option<Plan>,
}

impl Found {
    fn of(plan: Option<Plan>) -> Self {
        Found {
            noted: plan.is_some(),
            plan,
        }
    }
}

/// Starts reading `path` and working out what to start for the windows in it,
/// by the desktop entries in `folders`; nothing if none were remembered, or if
/// the last start failed over them.
pub fn start_reading(path: PathBuf, folders: Vec<PathBuf>) -> io::Result<JoinHandle<Found>> {
    off_the_loop(move || {
        if !failed(&path) {
            return Found::of(plan_of(&path, &folders));
        }
        crate::log!(
            Level::Warn,
            "no windows are opened again: xic failed when it last did; `xic reopen` opens them"
        );
        Found {
            noted: plan_of(&kept(&path), &folders).is_some(),
            plan: None,
        }
    })
}

/// The same of the note kept beside `path`.
pub fn start_reading_kept(path: PathBuf, folders: Vec<PathBuf>) -> io::Result<JoinHandle<Found>> {
    off_the_loop(move || Found::of(plan_of(&kept(&path), &folders)))
}

/// Whether the last start failed while it opened windows. Its note is kept,
/// and an older one kept is dropped either way.
fn failed(path: &Path) -> bool {
    match fs::rename(trying(path), kept(path)) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            remove(&kept(path));
            false
        }
        // Not to fail over them for ever.
        Err(error) => {
            crate::log!(
                Level::Warn,
                "the last start's windows are not kept: {error}"
            );
            true
        }
    }
}

fn plan_of(path: &Path, folders: &[PathBuf]) -> Option<Plan> {
    match read(path, folders) {
        Ok(plan) => Some(plan),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            crate::log!(Level::Warn, "no windows are opened again: {error}");
            None
        }
    }
}

/// Gives a note another name, in the place of what had it.
pub fn rename(from: &Path, to: &Path) {
    if let Err(error) = fs::rename(from, to) {
        crate::log!(
            Level::Warn,
            "the open windows' note stays at {from:?}: {error}"
        );
    }
}

/// Forgets every note there is of `path`.
pub fn forget(path: &Path) {
    for one in [
        path.to_owned(),
        trying(path),
        kept(path),
        beside(path, ".new"),
    ] {
        remove(&one);
    }
}

fn remove(path: &Path) {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            crate::log!(Level::Warn, "{path:?} is not removed: {error}");
        }
        _ => {}
    }
}

/// Runs `job` on a thread that ends with it.
pub fn off_the_loop<T: Send + 'static>(
    job: impl FnOnce() -> T + Send + 'static,
) -> io::Result<JoinHandle<T>> {
    std::thread::Builder::new()
        .name("xic-reopen".into())
        .spawn(job)
}

fn read(path: &Path, folders: &[PathBuf]) -> io::Result<Plan> {
    let mut text = String::new();
    // What is cut off lacks its end, and is refused.
    let file = File::open(path)?.take(MOST_TEXT as u64);
    { file }.read_to_string(&mut text)?;
    let session = reopen::parse(&text).map_err(|e| io::Error::other(e.to_string()))?;
    let entries = desktop_entries::scan(folders);
    let there = |program: &str| Path::new(program).is_file();
    Ok(reopen::plan(session, &entries, there))
}

/// Starts writing `note` to `path`.
pub fn start(path: PathBuf, note: Note) -> io::Result<JoinHandle<()>> {
    off_the_loop(move || {
        if let Err(error) = write(&path, note) {
            crate::log!(Level::Warn, "the open windows are not remembered: {error}");
        }
    })
}

/// Writes `note` in the place of what `path` held: whoever reads it finds one
/// or the other, whole.
pub fn write(path: &Path, note: Note) -> io::Result<()> {
    let mut text = note.text;
    for (number, process) in note.processes {
        if let Some(program) = lone_program(Path::new("/proc"), process) {
            reopen::program(number, program.as_os_str().as_bytes(), &mut text);
        }
    }
    reopen::end(&mut text);
    if let Some(directory) = path.parent() {
        let mut make = DirBuilder::new();
        make.recursive(true).mode(0o700).create(directory)?;
    }
    let beside = beside(path, ".new");
    match fs::remove_file(&beside) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    // Made anew, so that no link is followed and nobody else may read it.
    let mut options = OpenOptions::new();
    let mut file = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&beside)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(&beside, path)
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    name.into()
}

/// The program a process runs, if it was started with no arguments: those
/// may hold anything, and are not looked at further than whether there are
/// any.
fn lone_program(proc: &Path, process: u32) -> Option<PathBuf> {
    let of = proc.join(process.to_string());
    let mut line = Vec::new();
    // Longer than any path, so cut only with arguments.
    let read = File::open(of.join("cmdline")).ok()?.take(8192);
    { read }.read_to_end(&mut line).ok()?;
    let name = line.strip_suffix(&[0])?;
    if name.is_empty() || name.contains(&0) || line.len() == 8192 {
        return None;
    }
    let program = fs::read_link(of.join("exe")).ok()?;
    // Replaced by an update since it started.
    let path = program.as_os_str().as_bytes();
    let path = path.strip_suffix(b" (deleted)").unwrap_or(path);
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(path)))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;
    use crate::scratch::Scratch;

    fn note(text: &str) -> Note {
        Note {
            text: text.into(),
            processes: Vec::new(),
        }
    }

    /// A stand-in for `/proc` with one process, 7.
    fn process(at: &Path, cmdline: &[u8], exe: &str) {
        fs::create_dir(at.join("7")).unwrap();
        fs::write(at.join("7/cmdline"), cmdline).unwrap();
        symlink(exe, at.join("7/exe")).unwrap();
    }

    #[test]
    fn the_file_is_the_users_alone_and_replaced_whole() {
        let dir = Scratch::beside_the_tests("reopen");
        let path = dir.join("made/reopen");
        write(&path, note("one\n")).unwrap();
        write(&path, note("two\n")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two\nend\n");
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert!(!beside(&path, ".new").exists());
    }

    #[test]
    fn a_link_in_the_way_is_not_followed() {
        let dir = Scratch::beside_the_tests("reopen");
        let (path, other) = (dir.join("reopen"), dir.join("other"));
        fs::write(&other, "mine").unwrap();
        symlink(&other, beside(&path, ".new")).unwrap();
        write(&path, note("")).unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), "mine");
    }

    #[test]
    fn accepts_a_last_start_that_went_well_and_drops_what_was_kept() {
        let dir = Scratch::beside_the_tests("reopen");
        let path = dir.join("reopen");
        fs::write(&path, "now").unwrap();
        fs::write(kept(&path), "long ago").unwrap();
        assert!(!failed(&path));
        assert!(path.exists() && !kept(&path).exists());
    }

    #[test]
    fn rejects_a_note_the_last_start_failed_over_once_and_keeps_it() {
        let dir = Scratch::beside_the_tests("reopen");
        let path = dir.join("reopen");
        fs::write(trying(&path), "then").unwrap();
        assert!(failed(&path));
        assert_eq!(fs::read_to_string(kept(&path)).unwrap(), "then");
        assert!(!failed(&path));
    }

    #[test]
    fn nothing_is_left_of_a_forgotten_note() {
        let dir = Scratch::beside_the_tests("reopen");
        let path = dir.join("reopen");
        for one in [
            path.clone(),
            trying(&path),
            kept(&path),
            beside(&path, ".new"),
        ] {
            fs::write(one, "").unwrap();
        }
        forget(&path);
        assert_eq!(fs::read_dir(&*dir).unwrap().count(), 0);
    }

    #[test]
    fn accepts_a_program_without_arguments_also_when_updated() {
        for exe in ["/opt/app", "/opt/app (deleted)"] {
            let dir = Scratch::beside_the_tests("proc");
            process(&dir, b"app\0", exe);
            assert_eq!(lone_program(&dir, 7), Some("/opt/app".into()));
        }
    }

    #[test]
    fn rejects_a_program_with_arguments_and_one_that_is_gone() {
        let long = [b"app\0".as_slice(), &[b'x'; 9000]].concat();
        for cmdline in [b"app\0--token=hush\0".as_slice(), b"", b"app\0\0", &long] {
            let dir = Scratch::beside_the_tests("proc");
            process(&dir, cmdline, "/opt/app");
            assert_eq!(lone_program(&dir, 7), None);
            assert_eq!(lone_program(&dir, 8), None);
        }
    }

    #[test]
    fn an_empty_name_is_no_file_and_none_the_usual() {
        let home = || Some(PathBuf::from("/h"));
        let chosen = |given: Option<&str>| chosen(given.map(Into::into), None, home());
        assert_eq!(chosen(Some("")), None);
        assert_eq!(chosen(Some("/own")), Some("/own".into()));
        assert_eq!(chosen(None), Some("/h/.local/state/xic/reopen".into()));
    }

    #[test]
    fn the_usual_place_is_among_the_users_state() {
        let home = || Some(PathBuf::from("/home/someone"));
        let usual = |state: Option<&str>, home| usual(state.map(PathBuf::from), home);
        assert_eq!(usual(Some("/s"), home()), Some("/s/xic/reopen".into()));
        let fallback = Some("/home/someone/.local/state/xic/reopen".into());
        assert_eq!(usual(None, home()), fallback);
        assert_eq!(usual(Some("not/absolute"), home()), fallback);
        assert_eq!(usual(None, None), None);
    }
}
