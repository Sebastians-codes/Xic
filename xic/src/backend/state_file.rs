//! The file the open windows are remembered in. It is the user's alone, and
//! is read and written off the loop, by a thread that lives for one of the
//! two: a sync waits for the disk, on a busy one for more than a second.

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

/// Where the session keeps it: `xic/reopen` among the user's state.
pub fn usual(state: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let state = state.filter(|p| p.is_absolute());
    let state = state.or_else(|| Some(home?.join(".local/state")))?;
    Some(state.join("xic/reopen"))
}

/// Starts reading `path` and working out what to start for the windows in it,
/// by the desktop entries in `folders`; nothing if none were remembered.
pub fn start_reading(path: PathBuf, folders: Vec<PathBuf>) -> io::Result<JoinHandle<Option<Plan>>> {
    std::thread::Builder::new()
        .name("xic-reopen".into())
        .spawn(move || match read(&path, &folders) {
            Ok(plan) => Some(plan),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                crate::log!(Level::Warn, "no windows are opened again: {error}");
                None
            }
        })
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
    std::thread::Builder::new()
        .name("xic-reopen".into())
        .spawn(move || {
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
    let beside = beside(path);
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

fn beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".new");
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
        assert!(!beside(&path).exists());
    }

    #[test]
    fn a_link_in_the_way_is_not_followed() {
        let dir = Scratch::beside_the_tests("reopen");
        let (path, other) = (dir.join("reopen"), dir.join("other"));
        fs::write(&other, "mine").unwrap();
        symlink(&other, beside(&path)).unwrap();
        write(&path, note("")).unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), "mine");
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
