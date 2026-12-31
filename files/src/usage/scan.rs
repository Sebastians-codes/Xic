//! A count of folders as the pieces the view takes.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use crate::read::{At, Count, Counted, FolderState};

use super::arcs::{Cut, LEVELS, Piece, deepen};
use super::saved::{self, NOTES, Node, Saved};

/// The most rows the middle lists by themselves; a folder of more gathers the rest, so that
/// no news names and sorts them all on the window's thread.
const ROWS: usize = 1000;

/// Turns a [`Count`] into pieces, and the view's keys back into paths. Clones are one.
#[derive(Clone)]
pub struct Scan {
    count: Count,
    known: Arc<Mutex<Known>>,
    /// Sizes by the files' lengths, not by the room they take on the disk.
    by_length: bool,
}

/// What the keys given out stand for: an even one a folder, an odd one a file.
#[derive(Default)]
struct Known {
    folders: Vec<At>,
    folder_keys: HashMap<At, u64>,
    files: Vec<(At, OsString)>,
    file_keys: HashMap<(At, OsString), u64>,
}

impl Known {
    fn folder(&mut self, at: At) -> u64 {
        *self.folder_keys.entry(at).or_insert_with(|| {
            self.folders.push(at);
            (self.folders.len() as u64 - 1) * 2
        })
    }

    fn file(&mut self, at: At, name: OsString) -> u64 {
        *self.file_keys.entry((at, name)).or_insert_with_key(|file| {
            self.files.push(file.clone());
            (self.files.len() as u64 - 1) * 2 + 1
        })
    }
}

impl Scan {
    pub fn new(count: Count, by_length: bool) -> Self {
        Self { count, known: Arc::default(), by_length }
    }

    /// The folder `keys` lead to from the root, cut as `cut` wants it.
    pub fn piece(&self, keys: &[u64], cut: Cut) -> Option<Piece> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let at = match keys.last() {
            None => Counted::ROOT,
            Some(&key) if key % 2 == 0 => *known.folders.get(key as usize / 2)?,
            Some(_) => return None,
        };
        let look = self.count.look();
        let folder = look.folder(at);
        if folder.state == FolderState::Gone {
            return None;
        }
        let total = if self.by_length { folder.size.bytes } else { folder.size.disk };
        // what is narrower than a ring piece can be is only summed, but for the list's rows
        let mut piece = match cut {
            Cut::Rings => self.build(&look, at, LEVELS, total / 180, &mut known),
            Cut::Web { depth, most } => {
                let root = self.build(&look, at, 0, 0, &mut known);
                deepen(root, at, usize::MAX, (depth, most), |at, cap| {
                    let (shown, rest) = self.held(&look, at, cap, None);
                    let below = shown.into_iter().map(|(size, _, child)| match child {
                        Child::Folder(below) => {
                            let mut piece = self.build(&look, below, 0, 0, &mut known);
                            piece.key = known.folder(below);
                            (piece, Some(below))
                        }
                        Child::File(name, elsewhere) => {
                            (file(&mut known, at, name, elsewhere, size), None)
                        }
                    });
                    (below.collect(), rest)
                })
            }
        };
        piece.key = keys.last().copied().unwrap_or(0);
        Some(piece)
    }

    /// What is kept of the count, for another day.
    pub fn keep(&self) -> Saved {
        let look = self.count.look();
        let node = |at: At, name: &OsStr| {
            let folder = look.folder(at);
            let note = note_of(folder.state, folder.size.unreadable);
            Node {
                name: name.to_owned(),
                size: if self.by_length { folder.size.bytes } else { folder.size.disk },
                files: folder.size.files,
                folders: folder.size.folders.saturating_sub(1),
                folder: true,
                note: note.map_or(0, |n| n + 1),
                ..Node::default()
            }
        };
        let root = node(Counted::ROOT, look.folder(Counted::ROOT).name);
        // told apart by their numbers, which the heap can order
        let mut found = vec![Counted::ROOT];
        let tree = saved::grow(root, 0usize, |n| {
            let at = found[n];
            let mut below = Vec::new();
            for folder in look.folders_in(at) {
                below.push((node(folder.at, folder.name), Some(found.len())));
                found.push(folder.at);
            }
            for file in look.files_in(at) {
                let size = if self.by_length { file.bytes } else { file.disk };
                let size = if file.counted_elsewhere { 0 } else { size };
                let name = file.name.to_owned();
                below.push((Node { name, size, files: 1, ..Node::default() }, None));
            }
            below
        });
        Saved::new(self.count.root().to_path_buf(), tree)
    }

    /// The way the view takes from the root to the folder at `path`. None where this count has
    /// not got it: outside, not found yet, or on another drive.
    pub fn way(&self, path: &Path) -> Option<Vec<(u64, String)>> {
        let below = path.strip_prefix(self.count.root()).ok()?;
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let look = self.count.look();
        let mut at = self.count.root().to_path_buf();
        let mut way = Vec::new();
        for part in below.components() {
            at.push(part);
            let found = look.find(&at)?;
            let folder = look.folder(found);
            if matches!(folder.state, FolderState::Gone | FolderState::Mount) {
                return None;
            }
            way.push((known.folder(found), folder.name.to_string_lossy().into_owned()));
        }
        Some(way)
    }

    /// Where the piece of the last of `keys` is on the disk.
    pub fn path(&self, keys: &[u64]) -> Option<PathBuf> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(&key) = keys.last() else { return Some(self.count.root().to_path_buf()) };
        let index = key as usize / 2;
        if key % 2 == 0 {
            return Some(self.count.look().path(*known.folders.get(index)?));
        }
        let (at, name) = known.files.get(index)?;
        Some(self.count.look().path(*at).join(name))
    }

    /// What lies in `at`: the largest `cap` of more than `least` bytes, and the rest as one.
    fn held<'a>(
        &self,
        look: &'a Counted<'_>,
        at: At,
        cap: usize,
        least: Option<u64>,
    ) -> (Vec<(u64, u64, Child<'a>)>, Piece) {
        let mut rest = Piece::default();
        let mut gather = |size: u64, files: u64| {
            rest.smaller += 1;
            rest.size += size;
            rest.files += files;
        };
        let small = |size: u64| least.is_some_and(|least| size <= least);
        let mut shown = Vec::new();
        for below in look.folders_in(at) {
            let size = if self.by_length { below.size.bytes } else { below.size.disk };
            if small(size) {
                gather(size, below.size.files);
                continue;
            }
            shown.push((size, below.size.files, Child::Folder(below.at)));
        }
        for file in look.files_in(at) {
            let size = if self.by_length { file.bytes } else { file.disk };
            // another of its names counted it
            let size = if file.counted_elsewhere { 0 } else { size };
            if small(size) {
                gather(size, 1);
                continue;
            }
            shown.push((size, 1, Child::File(file.name, file.counted_elsewhere)));
        }
        if shown.len() > cap {
            shown.select_nth_unstable_by(cap, |a, b| b.0.cmp(&a.0));
            for (size, files, _) in shown.drain(cap..) {
                gather(size, files);
            }
        }
        (shown, rest)
    }

    fn build(
        &self,
        look: &Counted<'_>,
        at: At,
        depth: u32,
        least: u64,
        known: &mut Known,
    ) -> Piece {
        let folder = look.folder(at);
        let note = note_of(folder.state, folder.size.unreadable);
        let note = note.map(|n| NOTES[usize::from(n)]);
        let mut piece = Piece {
            name: folder.name.to_string_lossy().into_owned(),
            size: if self.by_length { folder.size.bytes } else { folder.size.disk },
            files: folder.size.files,
            folders: folder.size.folders.saturating_sub(1),
            note,
            folder: true,
            ..Piece::default()
        };
        if depth == 0 {
            return piece;
        }
        // the folder in the middle lists its largest; further out only what a ring can show
        let above = if depth == LEVELS { None } else { Some(least) };
        let (shown, mut rest) = self.held(look, at, ROWS, above);
        for (size, _, child) in shown {
            piece.below.push(match child {
                Child::Folder(below) => {
                    let mut child = self.build(look, below, depth - 1, least, known);
                    child.key = known.folder(below);
                    child
                }
                Child::File(name, elsewhere) => file(known, at, name, elsewhere, size),
            });
        }
        piece.below.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        if rest.smaller > 0 {
            rest.name = format!("{} smaller", rest.smaller);
            rest.key = u64::MAX;
            piece.below.push(rest);
        }
        piece
    }
}

/// The piece of the file `name` in the folder `at`.
fn file(known: &mut Known, at: At, name: &OsStr, elsewhere: bool, size: u64) -> Piece {
    let mut piece = Piece::file(name.to_string_lossy(), size);
    piece.key = known.file(at, name.to_os_string());
    piece.note = elsewhere.then_some("counted under another name");
    piece
}

/// Which of [`NOTES`] is said of a folder.
fn note_of(state: FolderState, unreadable: u64) -> Option<u8> {
    match state {
        FolderState::Unreadable => Some(0),
        FolderState::Mount => Some(1),
        _ if unreadable > 0 => Some(2),
        _ => None,
    }
}

enum Child<'a> {
    Folder(At),
    /// Its name, and whether another of its names counted it.
    File(&'a OsStr, bool),
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// A new empty folder beside the test program, in the build folder.
    fn place(name: &str) -> PathBuf {
        let program = std::env::current_exe().unwrap();
        let place = program.parent().unwrap().join(format!("usage-{name}"));
        let _ = fs::remove_dir_all(&place);
        fs::create_dir_all(&place).unwrap();
        place
    }

    fn counted(root: &Path) -> Scan {
        let (send, news) = mpsc::channel();
        let count = Count::files(root, move |p| {
            let _ = send.send(p.is_done());
        });
        while !news.recv_timeout(Duration::from_secs(20)).unwrap() {}
        Scan::new(count, false)
    }

    #[test]
    fn pieces_have_the_room_taken_and_lead_back_to_their_paths() {
        let root = place("pieces");
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join("a/b/large"), vec![1; 400_000]).unwrap();
        fs::write(root.join("a/small"), b"x").unwrap();
        fs::hard_link(root.join("a/b/large"), root.join("again")).unwrap();
        let scan = counted(&root);
        let top = scan.piece(&[], Cut::Rings).unwrap();
        let taken: u64 = ["", "a", "a/b", "a/b/large", "a/small"]
            .map(|p| fs::metadata(root.join(p)).unwrap().blocks() * 512)
            .iter()
            .sum();
        assert_eq!(top.size, taken, "the file with two names once");
        assert_eq!(top.files, 3);
        let a = top.below.iter().find(|p| p.name == "a").unwrap();
        let in_a = scan.piece(&[a.key], Cut::Rings).unwrap();
        assert_eq!((in_a.name.as_str(), in_a.size), ("a", a.size));
        assert_eq!(scan.path(&[a.key]).unwrap(), root.join("a"));
        let small = in_a.below.iter().find(|p| p.name == "small").unwrap();
        assert_eq!(scan.path(&[a.key, small.key]).unwrap(), root.join("a/small"));
    }

    #[test]
    fn folders_say_so_however_deep_and_a_long_one_gathers_its_tail() {
        let root = place("deep");
        fs::create_dir_all(root.join("a/b/c/d/e")).unwrap();
        // large enough to have arcs of their own
        fs::write(root.join("a/b/c/d/e/large"), vec![1; 4_000_000]).unwrap();
        fs::create_dir(root.join("many")).unwrap();
        for n in 0..ROWS + 5 {
            fs::write(root.join(format!("many/{n:04}")), b"x").unwrap();
        }
        let scan = counted(&root);
        let top = scan.piece(&[], Cut::Rings).unwrap();
        let step =
            |p: &Piece, name: &str| p.below.iter().find(|p| p.name == name).cloned().unwrap();
        let d = ["a", "b", "c", "d"].iter().fold(top.clone(), |p, name| step(&p, name));
        assert!(d.folder && d.below.is_empty(), "the outermost ring");
        let many = scan.piece(&[step(&top, "many").key], Cut::Rings).unwrap();
        assert_eq!(many.below.len(), ROWS + 1);
        let rest = many.below.last().unwrap();
        assert_eq!((rest.smaller, rest.files, many.files), (5, 5, ROWS as u64 + 5));
    }
}
