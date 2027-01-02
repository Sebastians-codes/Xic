use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal};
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

/// The paths without their `..`, and whether each is a folder. A disk that does not say is taken
/// at its word: the window opens and reads it in its own time.
fn look(paths: &[PathBuf]) -> Vec<(PathBuf, bool)> {
    let (say, hear) = mpsc::channel();
    let asked = paths.to_vec();
    std::thread::spawn(move || {
        let looked = asked.into_iter().map(|asked| {
            let path = app::resolve(&asked).unwrap_or(asked);
            let folder = path.is_dir();
            (path, folder)
        });
        say.send(looked.collect())
    });
    let itself = |path: &PathBuf| (path.clone(), true);
    hear.recv_timeout(Duration::from_millis(200))
        .unwrap_or_else(|_| paths.iter().map(itself).collect())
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
        return Ok(Start { folder: Some(first.clone()), ..Start::default() });
    }
    let looked = look(&paths);
    let (first, folder) = &looked[0];
    let of = |kind: bool| looked.iter().filter(move |(_, folder)| *folder == kind);
    let of = |kind: bool| of(kind).map(|(path, _)| path.clone());
    if !select && *folder {
        let beside = of(true).skip(1).collect();
        return Ok(Start { folder: Some(first.clone()), beside, ..Start::default() });
    }
    let folder = first.parent().unwrap_or(first).to_path_buf();
    let names = looked.iter().filter(|(p, _)| p.parent() == Some(folder.as_path()));
    let names = names.filter_map(|(p, _)| p.file_name().map(OsStr::to_os_string)).collect();
    let view = if select { Vec::new() } else { of(false).collect() };
    Ok(Start { folder: Some(folder), select: names, view, ..Start::default() })
}

/// What opens a file need not know that this wants a terminal: `xdg-open` starts it as it is. It
/// then opens one with itself in it.
fn in_a_window(words: &[OsString]) -> io::Result<()> {
    let dirs = desktop::Dirs::from_env(|n| std::env::var_os(n));
    let words: io::Result<Vec<OsString>> = words
        .iter()
        .map(|word| match word.to_str() {
            Some(option) if option.starts_with("--") => Ok(word.clone()),
            // the window may begin in another folder
            _ => path(word).map(OsString::from),
        })
        .collect();
    let window = desktop::launch::window(&dirs, &std::env::current_exe()?, &words?)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no terminal is installed"))?;
    desktop::run::detached(&dirs, &window)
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
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return in_a_window(&words);
    }
    app::run(start(&words)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own with two folders and two files in it.
    fn folder(test: &str) -> PathBuf {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders").join(test);
        let _ = std::fs::remove_dir_all(&at);
        for name in ["one", "two"] {
            std::fs::create_dir_all(at.join(name)).unwrap();
        }
        for name in ["a b.png", "one/c.pdf"] {
            std::fs::write(at.join(name), "x").unwrap();
        }
        at
    }

    #[test]
    fn a_file_is_looked_at_and_picked_where_it_is_asked_for_by_name() {
        let at = folder("main-file");
        let word = |name: &str| at.join(name).into_os_string();
        let address = OsString::from(format!("file://{}/a%20b.png", at.display()));
        let seen = start(&[address]).unwrap();
        assert_eq!(seen.view, [at.join("a b.png")]);
        assert_eq!((seen.folder, seen.select), (Some(at.clone()), vec!["a b.png".into()]));

        let picked = start(&["--select".into(), word("a b.png")]).unwrap();
        assert!(picked.view.is_empty() && picked.select == ["a b.png"]);

        // of two folders: the first one's is behind them
        let both = start(&[word("one/../a b.png"), word("one/c.pdf")]).unwrap();
        assert_eq!(both.view, [at.join("a b.png"), at.join("one/c.pdf")]);
        assert_eq!((both.folder, both.select), (Some(at.clone()), vec!["a b.png".into()]));
    }

    #[test]
    fn several_folders_are_opened_beside_each_other() {
        let at = folder("main-folders");
        let words = ["one", "two"].map(|name| at.join(name).into_os_string());
        let begun = start(&words).unwrap();
        assert_eq!((begun.folder, begun.beside), (Some(at.join("one")), vec![at.join("two")]));
        assert!(begun.view.is_empty() && begun.select.is_empty());
    }
}
