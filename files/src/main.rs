use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use files::app::{self, Start};
use files::desktop::{self, uri};

/// A path, also when it comes as a `file://` address; from here when it is relative.
fn path(word: &OsStr) -> io::Result<PathBuf> {
    let address = word.to_str().and_then(uri::to_path);
    std::path::absolute(address.as_deref().unwrap_or(Path::new(word)))
}

/// The path without its `..`, and whether it is a folder. A disk that does not say is taken
/// at its word: the window opens and reads it in its own time.
fn look(path: &Path) -> (PathBuf, bool) {
    let (say, hear) = mpsc::channel();
    let asked = path.to_owned();
    std::thread::spawn(move || {
        let path = app::resolve(&asked).unwrap_or(asked);
        let folder = path.is_dir();
        say.send((path, folder))
    });
    hear.recv_timeout(Duration::from_millis(200)).unwrap_or_else(|_| (path.to_owned(), true))
}

fn start(words: &[OsString]) -> io::Result<Start> {
    let mut paths = Vec::new();
    let mut select = false;
    let mut at = false;
    for word in words {
        match word.to_str() {
            Some("--window") => {}
            // from a window already open: the place is taken as it is named
            Some("--at") => at = true,
            // properties have no window of their own yet: the file is picked
            Some("--select" | "--properties") => select = true,
            Some(option) if option.starts_with("--") => {
                return Err(io::Error::other(format!("unknown option {option}")));
            }
            _ => paths.push(path(word)?),
        }
    }
    let Some(first) = paths.first() else { return Ok(Start::default()) };
    if at {
        return Ok(Start { folder: Some(first.clone()), select: Vec::new() });
    }
    let (first, folder) = look(first);
    let first = &first;
    if !select && folder {
        return Ok(Start { folder: Some(first.clone()), select: Vec::new() });
    }
    let folder = first.parent().unwrap_or(first).to_path_buf();
    let names = paths.iter().filter(|p| p.parent() == Some(folder.as_path()));
    let select = names.filter_map(|p| p.file_name().map(OsStr::to_os_string)).collect();
    Ok(Start { folder: Some(folder), select })
}

fn main() -> io::Result<()> {
    let words: Vec<OsString> = std::env::args_os().skip(1).collect();
    if words.first().is_some_and(|word| word == "--file-manager1") {
        let dirs = desktop::Dirs::from_env(|n| std::env::var_os(n));
        let address = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
        return desktop::launch::service(&dirs, &address, &std::env::current_exe()?);
    }
    // which sources it was built from: the installer asks
    if words.len() == 1 && words[0] == "--version" {
        println!("files {}", env!("SOURCE_VERSION"));
        return Ok(());
    }
    app::run(start(&words)?)
}
