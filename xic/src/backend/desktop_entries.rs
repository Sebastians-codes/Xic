//! Finding the desktop entries installed: the files, where `reopen/entries.rs`
//! has what they mean.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::reopen::entries::{self, Entry};

/// Longer than any is.
const MOST_TEXT: u64 = 1 << 18;
/// Folders in folders are looked into this deep.
const DEEPEST: u32 = 8;

/// The folders with entries, those of the user first: from `$XDG_DATA_HOME`,
/// `$HOME` and `$XDG_DATA_DIRS`.
pub fn folders(
    data: Option<OsString>,
    home: Option<OsString>,
    others: Option<OsString>,
) -> Vec<PathBuf> {
    let named = |v: Option<OsString>| v.filter(|v| !v.is_empty());
    let own = named(data).map(PathBuf::from);
    let own = own.or_else(|| Some(PathBuf::from(named(home)?).join(".local/share")));
    let others = named(others).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let all = own.into_iter().chain(std::env::split_paths(&others));
    let all = all.filter(|p| p.is_absolute());
    all.map(|p| p.join("applications")).collect()
}

/// The entries in `folders`; of two of one name only the first counts, even
/// if that one says its app is not to be had.
pub fn scan(folders: &[PathBuf]) -> Vec<Entry> {
    let (mut seen, mut found) = (HashSet::new(), Vec::new());
    for folder in folders {
        let mut files = Vec::new();
        collect(folder, "", DEEPEST, &mut files);
        files.sort();
        for (id, path) in files {
            if seen.insert(id.clone()) {
                found.extend(read(&path).and_then(|text| entries::parse(&id, &text)));
            }
        }
    }
    found
}

/// The entries' files under `folder`, with their ids, which start with
/// `before`.
fn collect(folder: &Path, before: &str, deep: u32, out: &mut Vec<(String, PathBuf)>) {
    let Ok(listed) = fs::read_dir(folder) else {
        return;
    };
    for entry in listed.flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let Some(name) = name.to_str() else {
            continue;
        };
        if let Some(name) = name.strip_suffix(".desktop") {
            out.push((format!("{before}{name}"), path));
        } else if deep > 0 && path.is_dir() {
            collect(&path, &format!("{before}{name}-"), deep - 1, out);
        }
    }
}

fn read(path: &Path) -> Option<String> {
    // A pipe would never end.
    let file = path.is_file().then(|| File::open(path))?.ok()?;
    let mut text = String::new();
    file.take(MOST_TEXT).read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_users_entry_counts_before_the_systems_even_to_hide_it() {
        let dir = Scratch::beside_the_tests("entries");
        let app = "[Desktop Entry]\nType=Application\nExec=";
        for (path, text) in [
            ("own/one.desktop", format!("{app}mine")),
            ("own/gone.desktop", format!("{app}x\nHidden=true")),
            ("all/one.desktop", format!("{app}theirs")),
            ("all/gone.desktop", format!("{app}x")),
            ("all/org/two.desktop", format!("{app}two")),
            ("all/notes.txt", app.to_owned()),
        ] {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let found = scan(&[dir.join("own"), dir.join("none"), dir.join("all")]);
        let found: Vec<_> = found.iter().map(|e| (&*e.id, &*e.argv[0])).collect();
        assert_eq!(found, [("one", "mine"), ("org-two", "two")]);
    }

    #[test]
    fn the_folders_are_the_users_and_then_the_systems() {
        let said = |data: &str, home: &str, others: &str| {
            let found = folders(Some(data.into()), Some(home.into()), Some(others.into()));
            let found = found.iter().map(|p| p.to_str().unwrap().to_owned());
            found.collect::<Vec<_>>()
        };
        assert_eq!(
            said("", "/me", ""),
            [
                "/me/.local/share/applications",
                "/usr/local/share/applications",
                "/usr/share/applications"
            ]
        );
        assert_eq!(
            said("/d", "/me", "/a:relative:/b"),
            ["/d/applications", "/a/applications", "/b/applications"]
        );
    }
}
