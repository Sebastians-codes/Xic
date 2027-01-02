//! Files that are programs themselves: what they are by their content, and starting them.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::apps::{self, App};
use super::run::{self, Cmd};
use super::{Dirs, terminal};
use crate::read::{Category, Kind as Entry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A compiled program.
    Compiled,
    AppImage,
    /// A `#!` file: it opens as text all the same.
    Script,
    /// A desktop entry that may be started.
    Entry,
}

impl Kind {
    /// Whether opening it runs it.
    pub fn opens_by_running(self) -> bool {
        matches!(self, Kind::Compiled | Kind::AppImage)
    }

    pub fn has_terminal(self) -> bool {
        self != Kind::Entry
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub executable: bool,
}

/// The longest `#!` line and path of a loader that are read.
const LINE: usize = 512;

/// What `path` is if it can be run, following links. Reads it, so call it off the main thread.
pub fn look(dirs: &Dirs, path: &Path) -> Option<Found> {
    let meta = std::fs::metadata(path).ok()?;
    // a pipe would never end
    if !meta.is_file() {
        return None;
    }
    let executable = meta.permissions().mode() & 0o111 != 0;
    if path.extension().is_some_and(|end| end == "desktop") {
        let listed = in_applications(dirs, path);
        // an entry in an applications folder needs no bit
        let entry = (executable || listed).then(|| apps::read(dirs, path)).flatten();
        return entry.map(|_| Found { kind: Kind::Entry, executable: true });
    }
    let file = File::open(path).ok()?;
    let mut head = [0; 64];
    let read = read_upto(&file, &mut head, 0);
    let head = &head[..read];
    if is_script(head) {
        return Some(Found { kind: Kind::Script, executable });
    }
    let elf = Elf::of(&file, head)?;
    // some libraries say how to load them and have no name of their own
    if !elf.is_program || elf.is_shared && !elf.is_pie && is_named_as_library(path) {
        return None;
    }
    let kind = match head.get(8..11) {
        Some(b"AI\x01" | b"AI\x02") => Kind::AppImage,
        _ => Kind::Compiled,
    };
    Some(Found { kind, executable })
}

/// Endings a script usually has: the type database marks most of them as programs, and our own
/// table as code.
const SCRIPT_ENDINGS: &[&str] = &[
    "sh", "bash", "zsh", "fish", "csh", "py", "pyw", "pl", "rb", "js", "mjs", "cjs", "ts", "lua",
    "tcl", "awk", "php", "ps1", "nu", "jl", "hs", "lhs", "exs", "erl", "groovy", "gvy", "coffee",
    "tk", "nix", "sed", "gp", "gnuplot", "scala", "sc", "scm", "ss", "el", "lisp", "ml", "vala",
    "cr", "nim", "rs", "d", "dart", "pas", "sage", "m", "pm", "t", "php5", "mk", "py3", "mts",
    "cts",
];

/// Whether the name of what can be run says that it is something else; `named` is the type the
/// name alone gives.
pub fn is_disguised(path: &Path, named: &str, kind: Kind) -> bool {
    match kind {
        // only a file whose name ends in .desktop is taken for an entry, so its name is honest
        Kind::Entry => return false,
        Kind::Script => {
            let usual =
                |end: &OsStr| SCRIPT_ENDINGS.iter().any(|one| end.eq_ignore_ascii_case(one));
            if path.extension().is_none_or(usual) {
                return false;
            }
        }
        Kind::Compiled | Kind::AppImage => {}
    }
    // the icon and the word shown for it go by our own table, and a system may have no database
    let name = path.file_name().unwrap_or_default();
    if Category::of(Entry::File, name) != Category::File {
        return true;
    }
    match named {
        "application/octet-stream"
        | "application/x-executable"
        | "application/x-pie-executable"
        | "application/vnd.appimage"
        | "application/x-iso9660-appimage" => false,
        // `tool-1.2.3` ends as a man page does, and is a version
        "application/x-troff-man" => {
            let stem = path.file_stem().unwrap_or_default().as_bytes();
            !stem.last().is_some_and(u8::is_ascii_digit)
        }
        _ => true,
    }
}

/// Whether the name is `….so`, with or without a version.
fn is_named_as_library(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().as_bytes();
    let version = |byte: &u8| byte.is_ascii_digit() || *byte == b'.';
    let end = name.len() - name.iter().rev().take_while(|byte| version(byte)).count();
    name[..end].ends_with(b".so")
}

/// `#!` and a path. Rust files start with `#!` too, before an attribute.
fn is_script(head: &[u8]) -> bool {
    let line = head.strip_prefix(b"#!");
    line.and_then(|line| line.iter().find(|&&byte| byte != b' ' && byte != b'\t')) == Some(&b'/')
}

fn in_applications(dirs: &Dirs, path: &Path) -> bool {
    let mut homes = std::iter::once(&dirs.data_home).chain(&dirs.data_dirs);
    homes.any(|data| path.starts_with(data.join("applications")))
}

fn read_upto(file: &File, into: &mut [u8], at: u64) -> usize {
    let mut read = 0;
    while read < into.len() {
        match file.read_at(&mut into[read..], at + read as u64) {
            Ok(0) | Err(_) => break,
            Ok(more) => read += more,
        }
    }
    read
}

struct Elf {
    /// An executable with somewhere to start, not a library, an object or a core dump.
    is_program: bool,
    /// Of the type position independent programs share with libraries.
    is_shared: bool,
    is_pie: bool,
    machine: u16,
    /// The loader it asks for.
    loader: Option<PathBuf>,
}

impl Elf {
    fn of(file: &File, head: &[u8]) -> Option<Elf> {
        if !head.starts_with(b"\x7fELF") || head.len() < 52 {
            return None;
        }
        let wide = match head[4] {
            1 => false,
            2 => true,
            _ => return None,
        };
        let big = match head[5] {
            1 => false,
            2 => true,
            _ => return None,
        };
        let number = |bytes: &[u8]| {
            let add = |all: u64, &byte: &u8| all << 8 | u64::from(byte);
            if big { bytes.iter().fold(0, add) } else { bytes.iter().rev().fold(0, add) }
        };
        let at = |bytes: &[u8], from: usize, len: usize| bytes.get(from..from + len).map(number);
        let word = if wide { 8 } else { 4 };
        let kind = at(head, 16, 2)?;
        let machine = at(head, 18, 2)? as u16;
        let entry = at(head, 24, word)?;
        let (table, size_at) = if wide { (32, 54) } else { (28, 42) };
        let table = at(head, table, word)?;
        let (size, count) = (at(head, size_at, 2)? as usize, at(head, size_at + 2, 2)? as usize);

        let mut loader = None;
        let (mut is_pie, mut has_name) = (false, false);
        let mut headers = vec![0; size.min(64) * count.min(256)];
        let read = read_upto(file, &mut headers, table);
        for one in headers[..read].chunks_exact(size.clamp(1, 64)) {
            let (from, len) = if wide { (8, 32) } else { (4, 16) };
            let (Some(what), Some(from), Some(len)) =
                (at(one, 0, 4), at(one, from, word), at(one, len, word))
            else {
                break;
            };
            match what {
                // the loader's path
                3 => {
                    let mut path = vec![0; (len as usize).min(LINE)];
                    let read = read_upto(file, &mut path, from);
                    path.truncate(read);
                    path.truncate(path.iter().position(|&byte| byte == 0).unwrap_or(read));
                    loader = Some(PathBuf::from(OsString::from_vec(path)));
                }
                // what the linker says of it
                2 => {
                    let mut told = vec![0; (len as usize).min(64 * 1024)];
                    let read = read_upto(file, &mut told, from);
                    for pair in told[..read].chunks_exact(2 * word) {
                        match (number(&pair[..word]), number(&pair[word..])) {
                            (0, _) => break,
                            // its name as a library
                            (14, _) => has_name = true,
                            // DT_FLAGS_1 with DF_1_PIE
                            (0x6fff_fffb, flags) => is_pie = flags & 0x0800_0000 != 0,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        // a library may say how to load it and where to start, as the C library does:
        // old linkers' programs are told from it by its name
        let is_program = match kind {
            2 => entry != 0,
            3 => entry != 0 && (is_pie || loader.is_some() && !has_name),
            _ => false,
        };
        Some(Elf { is_program, is_shared: kind == 3, is_pie, machine, loader })
    }
}

#[cfg(target_arch = "x86_64")]
const MACHINES: &[u16] = &[62, 3];
#[cfg(target_arch = "aarch64")]
const MACHINES: &[u16] = &[183];
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const MACHINES: &[u16] = &[];

/// Why starting it cannot work, where that is known beforehand.
pub fn hindrance(path: &Path) -> Option<String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mounted = rustix::fs::statvfs(path).ok()?;
    // an entry's own disk does not matter: only what it names is started
    if path.extension().is_some_and(|end| end == "desktop") {
        return None;
    }
    if mounted.f_flag.contains(rustix::fs::StatVfsMountFlags::NOEXEC) {
        return Some(format!("{name} is on a disk that runs no programs (noexec)"));
    }
    let file = File::open(path).ok()?;
    let mut head = [0; 64];
    let read = read_upto(&file, &mut head, 0);
    if head.starts_with(b"#!") {
        let mut line = Vec::new();
        File::open(path).ok()?.take(LINE as u64).read_to_end(&mut line).ok()?;
        let line = line[2..].split(|&byte| byte == b'\n').next()?;
        let mut words = line.split(|&byte| byte == b' ' || byte == b'\t');
        let loader = words.find(|word| !word.is_empty())?;
        let loader = Path::new(OsStr::from_bytes(loader));
        let ends = if loader.as_os_str().as_bytes().ends_with(b"\r") {
            " (the script has Windows line ends)"
        } else {
            ""
        };
        let missing = !loader.exists();
        let loader = loader.display().to_string();
        let loader = loader.trim_end();
        return missing.then(|| format!("{name} needs {loader}, which is not here{ends}"));
    }
    let elf = Elf::of(&file, &head[..read])?;
    if !MACHINES.is_empty() && !MACHINES.contains(&elf.machine) {
        return Some(format!("{name} is made for another kind of processor"));
    }
    let loader = elf.loader.filter(|loader| !loader.exists())?;
    Some(format!("{name} needs {}, which is not here", loader.display()))
}

/// Holds a terminal open, so what a program said can be read.
const HELD: &str = "\"$1\"; s=$?; printf '\\n[ended with status %s] Press Enter to close ' \"$s\"; \
                    read -r _";

/// Starts the file, and `tell` hears what to say of one that ends at once: badly, or, outside a
/// terminal, well, where there would be nothing to see. A desktop entry is told of only if badly.
pub fn start(
    dirs: &Dirs,
    path: &Path,
    in_terminal: bool,
    tell: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    let found = look(dirs, path).filter(|found| found.executable);
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let found = found.ok_or_else(|| format!("{name} is not a program"))?;
    if let Some(why) = hindrance(path) {
        return Err(why);
    }
    if found.kind == Kind::Entry {
        let app: App = apps::read(dirs, path).ok_or_else(|| format!("{name} can't be started"))?;
        let commands =
            apps::commands(dirs, &app, &[]).ok_or_else(|| "No terminal found".to_owned())?;
        let mut tell = Some(tell);
        for mut command in commands {
            command.cwd.get_or_insert_with(|| dirs.home.clone());
            let tell = tell.take();
            run::watched(dirs, &command, move |said| {
                if let Some(tell) = tell {
                    tell(said);
                }
            })
            .map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let cwd = path.parent().map(Path::to_owned);
    let mut command = Cmd { program: path.to_owned(), args: Vec::new(), cwd };
    if in_terminal {
        // the path is a word of its own: the shell reads none of it
        command.args = vec!["-c".into(), HELD.into(), "sh".into(), path.into()];
        command.program = "sh".into();
        command = terminal::run_in(dirs, command).ok_or_else(|| "No terminal found".to_owned())?;
    }
    let kind = found.kind;
    run::followed(dirs, &command, move |ended| {
        tell(match (ended, in_terminal, kind) {
            (Ok(()), true, _) => return,
            // true also of one that handed over to a copy already running
            (Ok(()), false, _) => {
                format!("{name} ended right away. “Run in terminal” shows its output")
            }
            (Err(said), true, _) => said,
            (Err(said), false, Kind::AppImage) => {
                format!("{said}: FUSE may be missing. “Run in terminal” shows why")
            }
            (Err(said), false, _) => format!("{said}. “Run in terminal” shows why"),
        });
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::desktop::test::Folder;
    use crate::testing;

    /// A 64-bit little-endian ELF of this type for this machine, with these dynamic entries and
    /// this loader.
    fn elf(kind: u16, told: &[(u64, u64)], loader: Option<&str>) -> Vec<u8> {
        let mut out = vec![0; 64];
        out[..8].copy_from_slice(b"\x7fELF\x02\x01\x01\0");
        out[16..18].copy_from_slice(&kind.to_le_bytes());
        out[18..20].copy_from_slice(&MACHINES.first().copied().unwrap_or(62).to_le_bytes());
        out[24..32].copy_from_slice(&0x1000u64.to_le_bytes());
        let mut parts = Vec::new();
        if let Some(loader) = loader {
            parts.push((3u32, [loader.as_bytes(), b"\0"].concat()));
        }
        if !told.is_empty() {
            let pairs = told.iter().chain(&[(0, 0)]);
            let bytes = pairs.flat_map(|(tag, value)| [tag.to_le_bytes(), value.to_le_bytes()]);
            parts.push((2, bytes.flatten().collect()));
        }
        out[32..40].copy_from_slice(&64u64.to_le_bytes());
        out[54..56].copy_from_slice(&56u16.to_le_bytes());
        out[56..58].copy_from_slice(&(parts.len() as u16).to_le_bytes());
        let mut at = 64 + 56 * parts.len();
        for (what, body) in &parts {
            let mut header = vec![0; 56];
            header[..4].copy_from_slice(&what.to_le_bytes());
            header[8..16].copy_from_slice(&(at as u64).to_le_bytes());
            header[32..40].copy_from_slice(&(body.len() as u64).to_le_bytes());
            out.extend(header);
            at += body.len();
        }
        out.extend(parts.into_iter().flat_map(|(_, body)| body));
        out
    }

    const PIE: (u64, u64) = (0x6fff_fffb, 0x0800_0000);
    const NAMED: (u64, u64) = (14, 1);

    #[test]
    fn content_tells_what_can_be_run() {
        let f = Folder::new();
        let dirs = f.dirs();
        let kind = |name: &str, bytes: &[u8]| look(&dirs, &f.write(name, bytes)).map(|f| f.kind);
        let loader = Some("/bin/sh");
        assert_eq!(kind("exec", &elf(2, &[], None)), Some(Kind::Compiled));
        assert_eq!(kind("pie", &elf(3, &[PIE], loader)), Some(Kind::Compiled));
        assert_eq!(kind("static-pie", &elf(3, &[PIE], None)), Some(Kind::Compiled));
        assert_eq!(kind("old-pie", &elf(3, &[(1, 1)], loader)), Some(Kind::Compiled));
        assert_eq!(kind("lib.so", &elf(3, &[NAMED], None)), None);
        assert_eq!(kind("libc.so", &elf(3, &[NAMED], loader)), None);
        assert_eq!(kind("pam_cap.so", &elf(3, &[], loader)), None);
        assert_eq!(kind("lib.so.2.0", &elf(3, &[], loader)), None);
        assert_eq!(kind("pie.so", &elf(3, &[PIE], loader)), Some(Kind::Compiled));
        assert_eq!(kind("one.o", &elf(1, &[], None)), None);
        assert_eq!(kind("core", &elf(4, &[], None)), None);
        for magic in [1, 2] {
            let mut image = elf(2, &[], None);
            image[8..11].copy_from_slice(&[b'A', b'I', magic]);
            assert_eq!(kind("renamed", &image), Some(Kind::AppImage));
        }
        assert_eq!(kind("text.AppImage", b"echo no"), None);
        assert_eq!(kind("cut", b"\x7fELF"), None);
        assert_eq!(kind("script", b"#!/bin/sh\n"), Some(Kind::Script));
        assert_eq!(kind("spaced", b"#! \t/bin/sh\n"), Some(Kind::Script));
        assert_eq!(kind("lib.rs", b"#![allow(dead_code)]\n"), None);
        assert_eq!(kind("attr.rs", b"#! [no_std]\n"), None);
        assert_eq!(kind("setup.exe", b"MZ\x90\0"), None);
        assert_eq!(kind("app.jar", b"PK\x03\x04"), None);
    }

    #[test]
    fn the_systems_own_program_is_one_and_its_library_is_none() {
        let dirs = Folder::new().dirs();
        let found = look(&dirs, Path::new("/bin/sh")).unwrap();
        assert_eq!(found, Found { kind: Kind::Compiled, executable: true });
        let maps = fs::read_to_string("/proc/self/maps").unwrap();
        let library = maps.split_whitespace().find(|word| word.contains("/libc.so")).unwrap();
        assert_eq!(look(&dirs, Path::new(library)), None);
    }

    #[test]
    fn a_version_is_not_taken_for_a_man_page() {
        let man = "application/x-troff-man";
        for (name, disguised) in [("tool-1.2.3", false), ("python3.1", false), ("ls.1", true)] {
            assert_eq!(is_disguised(Path::new(name), man, Kind::Compiled), disguised, "{name}");
        }
    }

    #[test]
    fn what_is_shown_as_something_else_is_disguised_without_the_database() {
        let unknown = "application/octet-stream";
        for name in ["x.conf", "x.ini", "invoice.pdf", "a.PNG"] {
            assert!(is_disguised(Path::new(name), unknown, Kind::Compiled), "{name}");
        }
        for name in ["tool", "x.AppImage", "x.bin", "x.run", "tool-1.2.3"] {
            assert!(!is_disguised(Path::new(name), unknown, Kind::Compiled), "{name}");
        }
    }

    #[test]
    fn a_script_is_disguised_unless_its_ending_is_a_scripts_or_says_nothing() {
        // with the database and without it
        let unknown = "application/octet-stream";
        let usual = [
            ("go.sh", "application/x-shellscript"),
            ("build.py", "text/x-python"),
            ("a.pl", "application/x-perl"),
            ("a.rb", "application/x-ruby"),
            ("a.JS", "text/javascript"),
            ("go.bash", unknown),
            ("tool.nu", "application/x-nuscript"),
            ("a.jl", "text/julia"),
            ("a.hs", "text/x-haskell"),
            ("a.exs", "text/x-elixir"),
            ("a.groovy", "text/x-groovy"),
            ("a.coffee", "application/vnd.coffeescript"),
            ("a.tk", "text/tcl"),
            ("a.nix", "text/x-nix"),
            ("a.sed", "text/x-sed"),
            ("a.gp", "application/x-gnuplot"),
            ("a.scala", "text/x-scala"),
            ("a.rs", "text/rust"),
            ("a.t", "application/x-perl"),
        ];
        for (name, named) in usual {
            for named in [named, unknown] {
                assert!(!is_disguised(Path::new(name), named, Kind::Script), "{name} {named}");
            }
        }
        for name in ["tool", ".profile", "x.run", "x.bin", "tool-1.2.3"] {
            assert!(!is_disguised(Path::new(name), unknown, Kind::Script), "{name}");
        }
        for name in ["invoice.pdf", "x.conf", "a.png", "notes.txt"] {
            assert!(is_disguised(Path::new(name), unknown, Kind::Script), "{name}");
        }
        let exe = "application/x-ms-dos-executable";
        assert!(is_disguised(Path::new("setup.exe"), exe, Kind::Script));
        // a compiled program is no script, whatever its name says
        assert!(is_disguised(Path::new("go.sh"), "application/x-shellscript", Kind::Compiled));
    }

    #[test]
    fn an_entry_runs_with_the_bit_or_from_an_applications_folder() {
        let f = Folder::new();
        let dirs = f.dirs();
        let entry = "[Desktop Entry]\nType=Application\nName=A\nExec=a\n";
        let loose = f.write("home/a.desktop", entry);
        assert_eq!(look(&dirs, &loose), None);
        fs::set_permissions(&loose, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(look(&dirs, &loose).unwrap().kind, Kind::Entry);
        let listed = f.write("data/applications/a.desktop", entry);
        assert_eq!(look(&dirs, &listed).unwrap().kind, Kind::Entry);
        let link = f.write("data/applications/l.desktop", "[Desktop Entry]\nType=Link\n");
        assert_eq!(look(&dirs, &link), None);
    }

    #[test]
    fn what_cannot_start_is_said_beforehand() {
        let f = Folder::new();
        let mut foreign = elf(2, &[], None);
        foreign[18] = 8;
        let why = |name: &str, bytes: &[u8]| hindrance(&f.write(name, bytes));
        if !MACHINES.is_empty() {
            assert!(why("foreign", &foreign).unwrap().contains("another kind of processor"));
        }
        let lost = elf(2, &[], Some("/nowhere/ld.so"));
        assert!(why("lost", &lost).unwrap().contains("needs /nowhere/ld.so"));
        let script = why("s", b"#!/nowhere/python -u\n").unwrap();
        assert!(script.contains("needs /nowhere/python,"), "{script}");
        assert!(why("crlf", b"#!/bin/sh\r\n").unwrap().contains("Windows line ends"));
        assert_eq!(why("fine", b"#! /bin/sh -e\n"), None);
    }

    #[test]
    fn a_script_starts_in_its_folder_and_in_a_terminal_by_its_path() {
        let f = Folder::new();
        let mut dirs = f.dirs();
        let script = f.0.join("home/a b$(x).sh");
        fs::create_dir_all(&dirs.home).unwrap();
        testing::program(&script, "#!/bin/sh\necho \"$0\" > ran\n");
        start(&dirs, &script, false, |_| {}).unwrap();
        testing::arrives(&f.0.join("home/ran"), &format!("{}\n", script.display()));

        let terminal = f.0.join("term");
        testing::program(&terminal, "#!/bin/sh\nprintf '%s\\n' \"$@\" > told\n");
        dirs.terminal = Some(terminal.into());
        let (tell, told_of) = mpsc::channel();
        start(&dirs, &script, true, move |said| tell.send(said).unwrap()).unwrap();
        let told = format!("-e\nsh\n-c\n{HELD}\nsh\n{}\n", script.display());
        testing::arrives(&f.0.join("home/told"), &told);
        // in a terminal its end is not spoken of
        let heard = told_of.recv_timeout(Duration::from_secs(5));
        assert_eq!(heard, Err(mpsc::RecvTimeoutError::Disconnected));
    }

    #[test]
    fn a_quick_end_is_told_of_and_a_running_program_is_not() {
        let f = Folder::new();
        let dirs = f.dirs();
        let heard = |name: &str, script: &str, wait: u64| {
            let at = f.0.join(name);
            testing::program(&at, script);
            let (tell, told) = mpsc::channel();
            start(&dirs, &at, false, move |said| tell.send(said).unwrap()).unwrap();
            told.recv_timeout(Duration::from_millis(wait))
        };
        let well = heard("well", "#!/bin/sh\n", 5000).unwrap();
        assert_eq!(well, "well ended right away. “Run in terminal” shows its output");
        let badly = heard("badly", "#!/bin/sh\nexit 3\n", 5000).unwrap();
        assert!(badly.starts_with("badly failed"), "{badly}");
        let running = heard("running", "#!/bin/sh\nsleep 2\n", 300);
        assert_eq!(running, Err(mpsc::RecvTimeoutError::Timeout));
    }
}
