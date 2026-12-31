//! `files` as the desktop sees it: a window for it from outside a terminal, its
//! menu entry, and the service behind "show in folder".

use super::filemanager1::{self, Show};
use super::run::{self, Cmd};
use super::{Dirs, apps, replace, terminal, uri};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ENTRY: &str = "files.desktop";

/// A new terminal window running `exe` with `args`: in hyq when it is installed,
/// whatever `$TERMINAL` says, as hyq is where `files` looks its best.
pub fn window(dirs: &Dirs, exe: &Path, args: &[OsString]) -> Option<Cmd> {
    let cmd = Cmd { program: exe.into(), args: args.to_vec(), cwd: None };
    if let Some(hyq) = dirs.which("hyq") {
        let mut words: Vec<OsString> = vec!["--class".into(), "files".into(), "-e".into()];
        words.push(as_text(cmd.program.as_os_str()));
        words.extend(cmd.args.iter().map(|a| as_text(a)));
        return Some(Cmd { program: hyq, args: words, cwd: None });
    }
    terminal::run_in(dirs, cmd)
}

/// A new window of `files` showing `folder`: an archive's inside, the trash and the other
/// places that are no folder on the disk too.
pub fn folder_window(dirs: &Dirs, exe: &Path, folder: &Path) -> Option<Cmd> {
    window(dirs, exe, &["--at".into(), folder.into()])
}

/// hyq takes its command as text: a path that is none goes as a `file://` address,
/// which `files` reads back byte for byte.
fn as_text(word: &OsStr) -> OsString {
    if word.to_str().is_some() { word.into() } else { uri::from_path(Path::new(word)).into() }
}

/// The arguments `files` gets to show `paths`.
pub fn arguments(show: Show, paths: &[PathBuf]) -> Vec<OsString> {
    let flag = match show {
        Show::Folders => None,
        Show::Items => Some("--select"),
        Show::Properties => Some("--properties"),
    };
    flag.map(OsString::from).into_iter().chain(paths.iter().map(OsString::from)).collect()
}

/// What `files --file-manager1` does: opens a window for each call, until none has
/// come for a while.
pub fn service(dirs: &Dirs, address: &OsStr, exe: &Path) -> io::Result<()> {
    filemanager1::serve(
        address,
        Duration::from_secs(600),
        || {},
        |show, paths| {
            // one window for folders, each in a tab; one per folder for what is in them
            let groups = match show {
                Show::Folders => vec![paths],
                Show::Items | Show::Properties => by_folder(paths),
            };
            for group in groups {
                let started = window(dirs, exe, &arguments(show, &group))
                    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no terminal"))
                    .and_then(|cmd| run::detached(dirs, &cmd));
                if let Err(e) = started {
                    eprintln!("files: no window: {e}");
                }
            }
        },
    )
}

fn by_folder(paths: Vec<PathBuf>) -> Vec<Vec<PathBuf>> {
    let mut groups: Vec<Vec<PathBuf>> = Vec::new();
    for path in paths {
        match groups.iter_mut().find(|g| g[0].parent() == path.parent()) {
            Some(group) => group.push(path),
            None => groups.push(vec![path]),
        }
    }
    groups
}

/// The menu entry for the `files` at `exe`.
pub fn entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=files\nGenericName=File Manager\n\
         Comment=Browse, find and open files\nExec={} --window %U\nIcon=system-file-manager\n\
         Terminal=false\nCategories=System;FileTools;FileManager;\nMimeType=inode/directory;\n\
         StartupNotify=false\nStartupWMClass=files\n",
        quoted(exe)
    )
}

/// The file that lets D-Bus start `files` when "show in folder" is asked for.
fn service_file(exe: &Path) -> String {
    let exe = service_word(exe);
    format!("[D-BUS Service]\nName={}\nExec={exe} --file-manager1\n", filemanager1::NAME)
}

/// A path as a word of a D-Bus service's `Exec`: read as a shell would read it,
/// after the value's backslashes.
fn service_word(path: &Path) -> String {
    let quoted = format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"));
    quoted.replace('\\', r"\\")
}

/// A path as a word of an `Exec` line.
fn quoted(path: &Path) -> String {
    let mut out = String::from("\"");
    for c in path.to_string_lossy().chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    // once more for the value itself, where a backslash escapes
    out.replace('\\', "\\\\").replace('%', "%%")
}

/// Writes the menu entry, so `files` can be chosen; changes no default.
pub fn install_entry(dirs: &Dirs, exe: &Path) -> io::Result<()> {
    replace(&dirs.data_home.join("applications").join(ENTRY), entry(exe).as_bytes())
}

/// What `files --make-default` does: folders open in `files`, and so does "show in
/// folder". Changes the user's desktop: only at their word.
pub fn make_default(dirs: &Dirs, exe: &Path) -> io::Result<()> {
    install_entry(dirs, exe)?;
    let service =
        dirs.data_home.join("dbus-1/services").join(format!("{}.service", filemanager1::NAME));
    replace(&service, service_file(exe).as_bytes())?;
    apps::set_default(dirs, super::mime::DIRECTORY, ENTRY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    fn program(f: &Folder, name: &str) {
        let path = f.write(&format!("bin/{name}"), "");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn hyq_is_taken_before_the_terminal_asked_for() {
        let f = Folder::new();
        let mut dirs = f.dirs();
        assert_eq!(window(&dirs, Path::new("/x/files"), &[]), None);
        program(&f, "foot");
        program(&f, "alacritty");
        dirs.terminal = Some("alacritty".into());
        let args = arguments(Show::Items, &["/a b".into()]);
        let cmd = window(&dirs, Path::new("/x/files"), &args).unwrap();
        assert_eq!(cmd.program, f.0.join("bin/alacritty"));
        assert_eq!(cmd.args, ["-e", "/x/files", "--select", "/a b"]);
        program(&f, "hyq");
        let odd = PathBuf::from(OsStr::from_bytes(b"/\xff"));
        let cmd = window(&dirs, Path::new("/x/files"), &[odd.into()]).unwrap();
        assert_eq!(cmd.args, ["--class", "files", "-e", "/x/files", "file:///%FF"]);
    }

    #[test]
    fn items_of_one_folder_share_a_window() {
        let paths = ["/a/1", "/b/2", "/a/3"].map(PathBuf::from).to_vec();
        assert_eq!(by_folder(paths).iter().map(Vec::len).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn the_bus_finds_the_program_the_service_file_names() {
        use crate::desktop::dbus::{Connection, Message, Value};
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let f = Folder::new();
        let exe = f.0.join("o'd \\d%$\" name");
        std::os::unix::fs::symlink("/bin/false", &exe).unwrap();
        f.write(
            &format!("data/dbus-1/services/{}.service", filemanager1::NAME),
            service_file(&exe),
        );
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .arg(format!("--address=unix:tmpdir={}", f.0.display()))
            .env("XDG_DATA_HOME", f.0.join("data"))
            .env("XDG_DATA_DIRS", f.0.join("none"))
            .env("XDG_RUNTIME_DIR", &f.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let mut start = Message::call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "StartServiceByName",
        );
        start.body = vec![Value::Str(filemanager1::NAME.into()), Value::U32(0)];
        let told = Connection::open(address.trim().as_ref()).and_then(|mut c| c.request(start));
        let _ = daemon.kill();
        let _ = daemon.wait();
        // it was run, and ended without taking the name
        let why = told.unwrap_err().to_string();
        assert!(why.contains("Spawn.ChildExited"), "{why}");
    }

    #[test]
    fn made_default_it_is_what_opens_folders() {
        let f = Folder::new();
        let dirs = f.dirs();
        program(&f, "od d%$\"name");
        let exe = f.0.join("bin/od d%$\"name");
        make_default(&dirs, &exe).unwrap();
        let apps = apps::Apps::load(&dirs);
        let found = apps.for_mime(&Default::default(), "inode/directory");
        assert_eq!(found[0].id, ENTRY);
        let cmds = apps::commands(&dirs, found[0], &[apps::Target::Path("/tmp/x".into())]).unwrap();
        assert_eq!(cmds[0].program, exe);
        assert_eq!(cmds[0].args, ["--window", "/tmp/x"]);
    }
}
