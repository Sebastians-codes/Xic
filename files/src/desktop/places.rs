//! The user's own folders, as `user-dirs.dirs` names them.

use super::Dirs;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaceKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
    Templates,
    Public,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub kind: PlaceKind,
    /// The folder's own name; "Home" for the home folder.
    pub name: OsString,
    pub path: PathBuf,
}

/// The home folder, then those of the user's folders that are there.
pub fn places(dirs: &Dirs) -> Vec<Place> {
    use PlaceKind::*;
    let text = std::fs::read(dirs.config_home.join("user-dirs.dirs")).unwrap_or_default();
    let mut out = vec![Place { kind: Home, name: "Home".into(), path: dirs.home.clone() }];
    for (kind, key, usual) in [
        (Desktop, "DESKTOP", "Desktop"),
        (Documents, "DOCUMENTS", "Documents"),
        (Downloads, "DOWNLOAD", "Downloads"),
        (Music, "MUSIC", "Music"),
        (Pictures, "PICTURES", "Pictures"),
        (Videos, "VIDEOS", "Videos"),
        (Templates, "TEMPLATES", "Templates"),
        (Public, "PUBLICSHARE", "Public"),
    ] {
        let key = format!("XDG_{key}_DIR=");
        let told = text
            .split(|&b| b == b'\n')
            .filter_map(|l| l.trim_ascii().strip_prefix(key.as_bytes()))
            .next_back()
            .and_then(|v| value(dirs, v));
        let path = told.unwrap_or_else(|| dirs.home.join(usual));
        // a folder pointed at home is one the user has turned off
        if path != dirs.home && path.is_dir() {
            let name = path.file_name().unwrap_or_default().to_os_string();
            out.push(Place { kind, name, path });
        }
    }
    out
}

/// `"$HOME/x"` or `"/x"`, with a shell's backslashes.
fn value(dirs: &Dirs, quoted: &[u8]) -> Option<PathBuf> {
    let inner = quoted.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    let (home, rest) = match inner.strip_prefix(b"$HOME") {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let mut bytes = Vec::new();
    let mut escaped = false;
    for &b in rest {
        if escaped || b != b'\\' {
            bytes.push(b);
            escaped = false;
        } else {
            escaped = true;
        }
    }
    if home {
        let under: Vec<u8> = bytes.into_iter().skip_while(|&b| b == b'/').collect();
        let under = PathBuf::from(OsString::from_vec(under));
        // joining nothing would leave a slash at the end
        return Some(if under.as_os_str().is_empty() {
            dirs.home.clone()
        } else {
            dirs.home.join(under)
        });
    }
    let path = PathBuf::from(OsString::from_vec(bytes));
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;

    #[test]
    fn folders_are_those_told_that_are_there() {
        let f = Folder::new();
        for d in ["home/Desktop", "home/Hämtat \"x\"", "elsewhere"] {
            std::fs::create_dir_all(f.0.join(d)).unwrap();
        }
        let elsewhere = f.0.join("elsewhere");
        f.write(
            "config/user-dirs.dirs",
            format!(
                "# c\nXDG_DOWNLOAD_DIR=\"$HOME/Hämtat \\\"x\\\"\"\nXDG_MUSIC_DIR=\"{}\"\n\
                 XDG_DOCUMENTS_DIR=\"$HOME/\"\nXDG_VIDEOS_DIR=\"$HOME/gone\"\n",
                elsewhere.display()
            ),
        );
        let found: Vec<_> = places(&f.dirs()).into_iter().map(|p| p.kind).collect();
        use PlaceKind::*;
        assert_eq!(found, [Home, Desktop, Downloads, Music]);
    }
}
