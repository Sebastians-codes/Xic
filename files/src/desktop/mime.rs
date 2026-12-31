//! What kind of file a file is, by the shared MIME database's names, then by its
//! first bytes.

use super::Dirs;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;

pub const DIRECTORY: &str = "inode/directory";

#[derive(Debug)]
struct Glob {
    weight: u32,
    pattern: Vec<u8>,
    case: bool,
    mime: String,
}

/// The names, parents and other names of MIME types.
#[derive(Debug, Default)]
pub struct MimeDb {
    /// Whole names, as `makefile`.
    literals: HashMap<Vec<u8>, Vec<Glob>>,
    /// `*.tar.gz` under `.tar.gz`.
    suffixes: HashMap<Vec<u8>, Vec<Glob>>,
    others: Vec<Glob>,
    parents: HashMap<String, Vec<String>>,
    aliases: HashMap<String, String>,
}

impl MimeDb {
    pub fn load(dirs: &Dirs) -> MimeDb {
        let mut db = MimeDb::default();
        // what a folder declares without globs, the folders after it can't add
        let mut emptied = HashSet::new();
        for data in dirs.all_data() {
            let read = |name: &str| {
                std::fs::read_to_string(data.join("mime").join(name)).unwrap_or_default()
            };
            db.add_globs(&read("globs2"), &mut emptied);
            for line in read("subclasses").lines() {
                if let Some((child, parent)) = line.split_once(' ') {
                    let list = db.parents.entry(child.into()).or_default();
                    if !list.iter().any(|p| p == parent) {
                        list.push(parent.into());
                    }
                }
            }
            for line in read("aliases").lines() {
                if let Some((alias, real)) = line.split_once(' ') {
                    db.aliases.entry(alias.into()).or_insert_with(|| real.into());
                }
            }
        }
        db
    }

    fn add_globs(&mut self, text: &str, emptied: &mut HashSet<String>) {
        let mut empties = Vec::new();
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let mut fields = line.split(':');
            let (Some(weight), Some(mime), Some(pattern)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if pattern == "__NOGLOBS__" {
                empties.push(mime.to_string());
                continue;
            }
            if emptied.contains(mime) {
                continue;
            }
            let case = fields.next().is_some_and(|f| f.split(',').any(|f| f == "cs"));
            let mut pattern = pattern.as_bytes().to_vec();
            if !case {
                pattern.make_ascii_lowercase();
            }
            let glob =
                Glob { weight: weight.parse().unwrap_or(50), case, mime: mime.into(), pattern };
            let wild = |p: &[u8]| p.iter().any(|b| b"*?[".contains(b));
            match glob.pattern.strip_prefix(b"*") {
                Some(rest) if rest.first() == Some(&b'.') && !wild(rest) => {
                    self.suffixes.entry(rest.to_vec()).or_default().push(glob);
                }
                _ if !wild(&glob.pattern) => {
                    self.literals.entry(glob.pattern.clone()).or_default().push(glob);
                }
                _ => self.others.push(glob),
            }
        }
        emptied.extend(empties);
    }

    /// The type a file's name gives, `None` when the name says nothing.
    pub fn of_name(&self, name: &OsStr) -> Option<&str> {
        let exact = name.as_bytes();
        let lower = exact.to_ascii_lowercase();
        let key = |g: &Glob| if g.case { exact } else { &lower[..] };
        fn best(found: Vec<&Glob>) -> Option<&Glob> {
            // the heaviest, then the longest, then the first told
            found.into_iter().rev().max_by_key(|g| (g.weight, g.pattern.len(), g.case))
        }
        let literals: Vec<&Glob> = [exact, &lower]
            .iter()
            .filter_map(|k| self.literals.get(*k))
            .flatten()
            .filter(|g| g.pattern == key(g))
            .collect();
        if let Some(g) = best(literals) {
            return Some(&g.mime);
        }
        let mut found = Vec::new();
        for text in [exact, &lower[..]] {
            for (i, _) in text.iter().enumerate().filter(|(_, b)| **b == b'.') {
                let globs = self.suffixes.get(&text[i..]).into_iter().flatten();
                found.extend(globs.filter(|g| key(g).ends_with(&g.pattern[1..])));
            }
        }
        found.extend(self.others.iter().filter(|g| matches(&g.pattern, key(g))));
        best(found).map(|g| g.mime.as_str())
    }

    /// The type of what is at `path`, following links. Reads a file's start when its
    /// name says nothing, so call it off the main thread.
    pub fn of(&self, path: &Path) -> String {
        let by_name = || path.file_name().and_then(|n| self.of_name(n));
        let Ok(meta) = std::fs::metadata(path) else {
            return by_name().unwrap_or("application/octet-stream").into();
        };
        let kind = meta.file_type();
        let special = [
            (kind.is_dir(), DIRECTORY),
            (kind.is_fifo(), "inode/fifo"),
            (kind.is_socket(), "inode/socket"),
            (kind.is_char_device(), "inode/chardevice"),
            (kind.is_block_device(), "inode/blockdevice"),
        ];
        if let Some((_, mime)) = special.iter().find(|s| s.0) {
            return (*mime).into();
        }
        if let Some(mime) = by_name() {
            return mime.into();
        }
        let mut head = Vec::new();
        let read = std::fs::File::open(path).and_then(|f| f.take(4096).read_to_end(&mut head));
        if read.is_err() {
            return "application/octet-stream".into();
        }
        sniff(&head, meta.permissions().mode() & 0o111 != 0).into()
    }

    /// The name a type is known by.
    pub fn unalias<'a>(&'a self, mime: &'a str) -> &'a str {
        self.aliases.get(mime).map_or(mime, String::as_str)
    }

    /// `mime`, then every type it is a kind of, the nearest first. Every `text/` type
    /// is plain text; that all files are bytes is left out, as no program for any
    /// bytes is one for a file.
    pub fn lineage(&self, mime: &str) -> Vec<String> {
        let mut out = vec![self.unalias(mime).to_string()];
        let mut next = 0;
        while next < out.len() {
            let here = out[next].clone();
            let implied = (here.starts_with("text/") && here != "text/plain")
                .then(|| "text/plain".to_string());
            for p in self.parents.get(&here).into_iter().flatten().cloned().chain(implied) {
                if p != "application/octet-stream" && !out.contains(&p) {
                    out.push(p);
                }
            }
            next += 1;
        }
        out
    }
}

fn sniff(head: &[u8], executable: bool) -> &'static str {
    const MAGIC: &[(&[u8], &str)] = &[
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
        (b"%PDF-", "application/pdf"),
        (b"PK\x03\x04", "application/zip"),
        (b"\x1f\x8b", "application/gzip"),
        (b"\x7fELF", "application/x-executable"),
    ];
    if let Some((_, mime)) = MAGIC.iter().find(|(m, _)| head.starts_with(m)) {
        return mime;
    }
    let control = |&b: &u8| b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 12 | 27);
    // the last character may be cut where the reading stopped
    let utf8 = match std::str::from_utf8(head) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none(),
    };
    if !utf8 || head.iter().any(control) {
        return "application/octet-stream";
    }
    if executable && head.starts_with(b"#!") {
        return "application/x-shellscript";
    }
    "text/plain"
}

/// Shell-style `*`, `?` and `[…]`.
fn matches(pattern: &[u8], name: &[u8]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star = None;
    while n < name.len() {
        let step = match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, n));
                p += 1;
                continue;
            }
            Some(b'?') => Some(p + 1),
            Some(b'[') => class(&pattern[p..], name[n]).map(|len| p + len),
            Some(&c) => (c == name[n]).then_some(p + 1),
            None => None,
        };
        match (step, star) {
            (Some(next), _) => {
                p = next;
                n += 1;
            }
            (None, Some((at, from))) => {
                p = at + 1;
                n = from + 1;
                star = Some((at, n));
            }
            (None, None) => return false,
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

/// The length of the class at the start of `pattern` if `c` is in it.
fn class(pattern: &[u8], c: u8) -> Option<usize> {
    let end = 2 + pattern.get(2..)?.iter().position(|&b| b == b']')?;
    let set = &pattern[1..end];
    let mut i = 0;
    let mut hit = false;
    while i < set.len() {
        if set.get(i + 1) == Some(&b'-') && i + 2 < set.len() {
            hit |= (set[i]..=set[i + 2]).contains(&c);
            i += 3;
        } else {
            hit |= set[i] == c;
            i += 1;
        }
    }
    hit.then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;

    fn db(f: &Folder) -> MimeDb {
        f.write(
            "share/mime/globs2",
            "# c\n50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n\
             50:text/x-makefile:makefile\n10:text/x-readme:readme*\n60:application/x-sharedlib:*.so.[0-9]*\n\
             50:text/x-csrc:*.c:cs\n50:text/x-c++src:*.C:cs\n50:text/x-old:*.gone\n",
        );
        f.write("data/mime/globs2", "0:text/x-old:__NOGLOBS__\n");
        f.write("share/mime/subclasses", "text/x-makefile application/x-thing\n");
        f.write("share/mime/aliases", "text/x-c text/x-csrc\n");
        MimeDb::load(&f.dirs())
    }

    #[test]
    fn names_tell_types() {
        let f = Folder::new();
        let db = db(&f);
        let of = |n: &str| db.of_name(OsStr::new(n));
        assert_eq!(of("a.TAR.GZ"), Some("application/x-compressed-tar"));
        assert_eq!(of("a.gz"), Some("application/gzip"));
        assert_eq!(of("Makefile"), Some("text/x-makefile"));
        assert_eq!(of("README.first"), Some("text/x-readme"));
        assert_eq!(of("libx.so.1"), Some("application/x-sharedlib"));
        assert_eq!(of("a.c"), Some("text/x-csrc"));
        assert_eq!(of("a.C"), Some("text/x-c++src"));
        assert_eq!(of("none"), None);
        // the user's database took the glob away
        assert_eq!(of("a.gone"), None);
    }

    #[test]
    fn contents_tell_what_names_do_not() {
        let f = Folder::new();
        let db = db(&f);
        assert_eq!(db.of(&f.write("a", "hej då\n")), "text/plain");
        assert_eq!(db.of(&f.write("b", b"\0\x01\x02")), "application/octet-stream");
        assert_eq!(db.of(&f.write("c", b"%PDF-1.7")), "application/pdf");
        assert_eq!(db.of(&f.0), DIRECTORY);
    }

    #[test]
    fn lineage_goes_to_plain_text() {
        let f = Folder::new();
        let db = db(&f);
        assert_eq!(
            db.lineage("text/x-makefile"),
            ["text/x-makefile", "application/x-thing", "text/plain"]
        );
        assert_eq!(db.lineage("text/x-c"), ["text/x-csrc", "text/plain"]);
    }
}
