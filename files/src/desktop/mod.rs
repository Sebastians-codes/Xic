//! What the desktop around us knows and does: programs for files, places, bookmarks,
//! recently used files, drives, terminals. Every folder and program looked at comes
//! from a [`Dirs`], so a test can hand in its own.

pub mod apps;
pub mod bookmarks;
pub mod dbus;
pub mod drives;
pub mod filemanager1;
pub mod launch;
pub mod mime;
pub mod network;
pub mod places;
pub mod recent;
pub mod run;
pub mod runs;
pub mod terminal;
pub mod uri;

use std::ffi::OsString;
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The folders and settings the desktop functions work with.
#[derive(Debug, Clone, Default)]
pub struct Dirs {
    pub home: PathBuf,
    pub config_home: PathBuf,
    pub config_dirs: Vec<PathBuf>,
    pub data_home: PathBuf,
    pub data_dirs: Vec<PathBuf>,
    /// Where programs are looked up.
    pub path: Vec<PathBuf>,
    /// The desktop's names, lower case, the most telling first.
    pub desktops: Vec<String>,
    /// The language for desktop files' names, as in `sv_SE`; empty for none.
    pub locale: String,
    /// What `$TERMINAL` says.
    pub terminal: Option<OsString>,
}

impl Dirs {
    /// From environment variables; `env` is `std::env::var_os` outside tests.
    pub fn from_env(env: impl Fn(&str) -> Option<OsString>) -> Dirs {
        let set = |name: &str| env(name).filter(|v| !v.is_empty());
        let home = PathBuf::from(set("HOME").unwrap_or_else(|| "/".into()));
        let list = |name: &str, default: &str| -> Vec<PathBuf> {
            split(&set(name).unwrap_or_else(|| default.into()))
        };
        // the specification has relative paths ignored
        let base = |name: &str, default: &str| {
            set(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(default))
        };
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|n| set(n))
            .map(|v| v.to_string_lossy().split(['.', '@']).next().unwrap_or("").to_string())
            .filter(|l| l != "C" && l != "POSIX")
            .unwrap_or_default();
        Dirs {
            config_home: base("XDG_CONFIG_HOME", ".config"),
            config_dirs: list("XDG_CONFIG_DIRS", "/etc/xdg"),
            data_home: base("XDG_DATA_HOME", ".local/share"),
            data_dirs: list("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
            path: set("PATH").map(|v| split(&v)).unwrap_or_default(),
            desktops: set("XDG_CURRENT_DESKTOP")
                .map(|v| {
                    v.to_string_lossy()
                        .split(':')
                        .filter(|s| !s.is_empty())
                        .map(str::to_lowercase)
                        .collect()
                })
                .unwrap_or_default(),
            locale,
            terminal: set("TERMINAL"),
            home,
        }
    }

    /// `data_home`, then `data_dirs`.
    pub fn all_data(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.data_home.as_path()).chain(self.data_dirs.iter().map(PathBuf::as_path))
    }

    /// The program `name` stands for: itself when it is a path, else the first on
    /// `path`; only what may be run.
    pub fn which(&self, name: impl AsRef<Path>) -> Option<PathBuf> {
        let name = name.as_ref();
        if name.as_os_str().as_bytes().contains(&b'/') {
            return executable(name).then(|| name.to_path_buf());
        }
        self.path.iter().map(|d| d.join(name)).find(|p| executable(p))
    }
}

fn split(list: &OsString) -> Vec<PathBuf> {
    list.as_bytes()
        .split(|&b| b == b':')
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(OsString::from_vec(p.to_vec())))
        .collect()
}

fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// A file's text, or nothing when it is missing; other faults are told.
fn read_or_empty(path: &Path) -> io::Result<Vec<u8>> {
    match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        other => other,
    }
}

/// Held from reading a settings file to writing it anew, so that of two changes at
/// once, in this program or in another window of it, neither is lost. It is the
/// folder that is locked: no lock file is left among the user's settings. Where the
/// file system can't lock a folder opened for reading, as NFS can't, the change is
/// made without.
pub(crate) fn lock(path: &Path) -> io::Result<std::fs::File> {
    let folder = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    hold(std::fs::File::open(folder)?)
}

fn hold(folder: std::fs::File) -> io::Result<std::fs::File> {
    match rustix::fs::flock(&folder, rustix::fs::FlockOperation::LockExclusive) {
        Ok(()) | Err(rustix::io::Errno::BADF) => Ok(folder),
        Err(error) => Err(error.into()),
    }
}

/// Replaces a file's contents in one step: a reader sees the old or the new, never
/// half. A link is written through, so a settings file kept elsewhere stays there.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(path, bytes, 0o666)
}

/// [`replace`], a file that was not there made with `mode`.
pub(crate) fn replace_with(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let folder = target.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let mut name = OsString::from(".");
    name.push(target.file_name().unwrap_or_default());
    static WRITES: AtomicU32 = AtomicU32::new(0);
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    name.push(format!(".{}-{write}.new", std::process::id()));
    let new = folder.join(name);
    let written = (|| {
        let mut file = std::fs::File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(&new)?;
        if let Ok(old) = std::fs::metadata(&target) {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&new, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

#[cfg(test)]
pub(crate) mod test {
    use super::Dirs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder of the test's own under the build folder, gone when dropped.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new() -> Folder {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target/test-folders")
                .join(format!("{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        pub fn write(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }

        pub fn dirs(&self) -> Dirs {
            Dirs {
                home: self.0.join("home"),
                config_home: self.0.join("config"),
                config_dirs: vec![self.0.join("etc")],
                data_home: self.0.join("data"),
                data_dirs: vec![self.0.join("share")],
                path: vec![self.0.join("bin")],
                ..Dirs::default()
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn folders_come_from_the_environment_and_relative_ones_are_ignored() {
        let dirs = Dirs::from_env(|n| match n {
            "HOME" => Some("/h".into()),
            "XDG_CONFIG_HOME" => Some("relative".into()),
            "XDG_DATA_HOME" => Some("/d".into()),
            "XDG_CURRENT_DESKTOP" => Some("Hyprland:GNOME".into()),
            "LANG" => Some("sv_SE.UTF-8".into()),
            _ => None,
        });
        assert_eq!(dirs.config_home, Path::new("/h/.config"));
        assert_eq!(dirs.data_home, Path::new("/d"));
        assert_eq!(dirs.data_dirs.len(), 2);
        assert_eq!(dirs.desktops, ["hyprland", "gnome"]);
        assert_eq!(dirs.locale, "sv_SE");
    }

    #[test]
    fn a_link_is_written_through() {
        let f = Folder::new();
        let real = f.write("dotfiles/list", "old");
        let link = f.0.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        super::replace(&link, b"new").unwrap();
        assert_eq!(std::fs::read(&real).unwrap(), b"new");
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_folder_that_cannot_be_locked_is_still_written_to() {
        use std::os::unix::fs::OpenOptionsExt;
        // flock refuses an O_PATH file with the same error as NFS a read-only folder
        let flags = rustix::fs::OFlags::PATH.bits() as i32;
        let folder = std::fs::File::options().read(true).custom_flags(flags).open(".").unwrap();
        assert!(super::hold(folder).is_ok());
    }
}
