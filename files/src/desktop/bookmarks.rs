//! The folders the user has marked: GTK's list, so the other file managers and file
//! choosers show the same.

use super::{Dirs, lock, read_or_empty, replace, uri};
use std::io;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    /// Usually `file://`, but a network place keeps its own kind.
    pub uri: String,
    /// The name the user gave it; else show the folder's.
    pub label: Option<String>,
}

impl Bookmark {
    pub fn path(&self) -> Option<PathBuf> {
        uri::to_path(&self.uri)
    }
}

fn file(dirs: &Dirs) -> PathBuf {
    dirs.config_home.join("gtk-3.0/bookmarks")
}

/// The list, in the user's order.
pub fn load(dirs: &Dirs) -> io::Result<Vec<Bookmark>> {
    Ok(lines(&read_or_empty(&file(dirs))?).map(parse).collect())
}

fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split(|&b| b == b'\n').filter(|l| !l.trim_ascii().is_empty())
}

fn parse(line: &[u8]) -> Bookmark {
    let line = String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(line));
    let (uri, label) = match line.split_once(' ') {
        Some((u, l)) => (u, Some(l.to_string())),
        None => (&*line, None),
    };
    Bookmark { uri: uri.into(), label: label.filter(|l| !l.is_empty()) }
}

/// Reads the list anew, lets `change` have it and writes it, so what another program
/// added meanwhile stays. Gives the list as written. A line that stays as it was is
/// written byte for byte, text or not.
pub fn edit(dirs: &Dirs, change: impl FnOnce(&mut Vec<Bookmark>)) -> io::Result<Vec<Bookmark>> {
    let _held = lock(&file(dirs))?;
    let bytes = read_or_empty(&file(dirs))?;
    let mut old: Vec<(Bookmark, &[u8])> = lines(&bytes).map(|l| (parse(l), l)).collect();
    let mut list: Vec<Bookmark> = old.iter().map(|(b, _)| b.clone()).collect();
    change(&mut list);
    let mut out = Vec::new();
    for b in &list {
        if let Some(at) = old.iter().position(|(o, _)| o == b) {
            out.extend_from_slice(old.remove(at).1);
        } else {
            // a new name for an old address: the address as it was
            let address = old.iter().find(|(o, _)| o.uri == b.uri);
            match address {
                Some((_, line)) => out
                    .extend(line.trim_ascii_end().split(|&c| c == b' ').next().unwrap_or_default()),
                None => out.extend_from_slice(b.uri.as_bytes()),
            }
            if let Some(label) = &b.label {
                out.push(b' ');
                out.extend_from_slice(label.replace(['\n', '\r'], " ").as_bytes());
            }
        }
        out.push(b'\n');
    }
    replace(&file(dirs), &out)?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;

    #[test]
    fn marks_added_at_once_are_all_kept() {
        let f = Folder::new();
        let dirs = f.dirs();
        std::thread::scope(|s| {
            for i in 0..8 {
                let dirs = &dirs;
                s.spawn(move || {
                    let uri = format!("file:///{i}");
                    edit(dirs, |l| l.push(Bookmark { uri, label: None })).unwrap();
                });
            }
        });
        assert_eq!(load(&dirs).unwrap().len(), 8);
    }

    #[test]
    fn a_line_that_is_no_text_keeps_its_bytes() {
        let f = Folder::new();
        let dirs = f.dirs();
        f.write("config/gtk-3.0/bookmarks", b"file:///a caf\xe9\nfile:///b\xff x\n");
        edit(&dirs, |l| {
            l[1].label = Some("y".into());
            l.push(Bookmark { uri: "file:///c".into(), label: None });
        })
        .unwrap();
        assert_eq!(
            std::fs::read(dirs.config_home.join("gtk-3.0/bookmarks")).unwrap(),
            b"file:///a caf\xe9\nfile:///b\xff y\nfile:///c\n"
        );
    }

    #[test]
    fn marks_are_kept_as_they_were() {
        let f = Folder::new();
        let dirs = f.dirs();
        assert_eq!(load(&dirs).unwrap(), []);
        f.write("config/gtk-3.0/bookmarks", "sftp://h/x My host\nfile:///a%20b\n");
        let list = edit(&dirs, |l| {
            l.push(Bookmark { uri: "file:///c".into(), label: Some("two\nlines".into()) })
        })
        .unwrap();
        assert_eq!(list[1].path().unwrap(), PathBuf::from("/a b"));
        assert_eq!(
            std::fs::read_to_string(dirs.config_home.join("gtk-3.0/bookmarks")).unwrap(),
            "sftp://h/x My host\nfile:///a%20b\nfile:///c two lines\n"
        );
    }
}
