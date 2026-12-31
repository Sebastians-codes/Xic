//! Where books, web pages and papers were left: one list for all previews of the program, and
//! for the next time it runs. A place is told as soon as somebody goes there and written a
//! moment later, so that it outlives a program that is killed.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fmt;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use std::{fs, thread};

use super::doc::Place;
use super::pages::Zoom;
use crate::desktop;

/// Files remembered.
const KEPT: usize = 500;
/// The list is written once nobody has gone on for this long, or after so many times that.
const MOMENT: Duration = Duration::from_millis(400);
const LONGEST: u32 = 5;

/// Where a file was left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// A book or a web page.
    Book(Place),
    Paper(Stand),
}

/// A place in a paper: what is at the upper edge of the room.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    /// From 0.
    pub page: usize,
    /// How far down that page, from 0 to 1.
    pub share: f64,
    /// How large it is shown beside a list and in the large view, where somebody chose that: a
    /// size that is good in one is not in the other.
    pub zooms: [Option<Zoom>; 2],
}

impl Stand {
    /// The nearest there is in a paper of so many pages.
    pub fn within(self, pages: usize) -> Self {
        let last = pages.saturating_sub(1);
        if self.page > last { Self { page: last, share: 0.0, ..self } } else { self }
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Stand { page, share, zooms } = match self {
            Self::Book(place) => {
                return write!(f, "{} {} {}", place.chapter, place.block, place.byte);
            }
            Self::Paper(stand) => stand,
        };
        write!(f, "p {page} {share:.4}")?;
        zooms.iter().try_for_each(|zoom| match zoom {
            None => f.write_str(" -"),
            Some(Zoom::Fit) => f.write_str(" fit"),
            Some(Zoom::Whole) => f.write_str(" whole"),
            Some(Zoom::By(percent)) => write!(f, " {percent}"),
        })
    }
}

impl Mark {
    fn read(said: &str) -> Option<Self> {
        let Some(said) = said.strip_prefix("p ") else {
            let mut numbers = said.split(' ').map(str::parse::<u32>);
            let mut next = || numbers.next()?.ok();
            return Some(Self::Book(Place { chapter: next()?, block: next()?, byte: next()? }));
        };
        let mut words = said.split(' ');
        let page = words.next()?.parse().ok()?;
        let share = words.next()?.parse().ok().filter(|share| (0.0..=1.0).contains(share))?;
        let mut zoom = || match words.next()? {
            "fit" => Some(Zoom::Fit),
            "whole" => Some(Zoom::Whole),
            percent => percent.parse().ok().filter(|it| (10..=1000).contains(it)).map(Zoom::By),
        };
        Some(Self::Paper(Stand { page, share, zooms: [zoom(), zoom()] }))
    }
}

struct Known {
    mark: Mark,
    /// Its turn among all that was told, until it is written.
    new: Option<u64>,
}

#[derive(Default)]
struct Places {
    known: HashMap<PathBuf, Known>,
    turns: u64,
    /// Whether a thread waits to write them.
    waits: bool,
}

struct Inner {
    file: PathBuf,
    places: Mutex<Places>,
}

/// The list; clones share it.
#[derive(Clone)]
pub struct Shelf(Arc<Inner>);

impl Shelf {
    pub fn new(file: PathBuf) -> Self {
        Self(Arc::new(Inner { file, places: Mutex::default() }))
    }

    fn places(&self) -> MutexGuard<'_, Places> {
        self.0.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the file was left, as far as that is known without the disk.
    pub fn known(&self, path: &Path) -> Option<Mark> {
        self.places().known.get(path).map(|known| known.mark)
    }

    /// The same as the list on the disk has it, which another window may have written since.
    /// Reads that: for a job.
    pub fn look_up(&self, path: &Path) -> Option<Mark> {
        let said = fs::read(&self.0.file).unwrap_or_default();
        let found = said.split(|&byte| byte == b'\n').find_map(|line| {
            let (mark, of) = parted(line)?;
            (of == path).then(|| Mark::read(str::from_utf8(mark).ok()?)).flatten()
        });
        let mut places = self.places();
        match (places.known.get(path), found) {
            (Some(known), _) if known.new.is_some() => return Some(known.mark),
            (_, Some(mark)) => _ = places.known.insert(path.to_owned(), Known { mark, new: None }),
            (_, None) => _ = places.known.remove(path),
        }
        found
    }

    /// Somebody went to this place. Never waits.
    pub fn tell(&self, path: &Path, mark: Mark) {
        let mut places = self.places();
        places.turns += 1;
        let new = Some(places.turns);
        places.known.insert(path.to_owned(), Known { mark, new });
        if !std::mem::replace(&mut places.waits, true) {
            let (list, before) = (Arc::downgrade(&self.0), places.turns);
            thread::spawn(move || write_soon(&list, before));
        }
    }

    /// Writes what isn't written yet: for the end of the program, which no thread outlives. A
    /// list that can't be written is no loss.
    pub fn finish(&self) {
        if self.places().known.values().any(|known| known.new.is_some()) {
            _ = self.write();
        }
    }

    /// Puts what is new before what the list has by now, the last one first.
    fn write(&self) -> io::Result<()> {
        let _lock = desktop::lock(&self.0.file)?;
        let old = match fs::read(&self.0.file) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            old => old.unwrap_or_default(),
        };
        let mut new: Vec<(u64, PathBuf, Mark)> = {
            let places = self.places();
            let new = places.known.iter();
            new.filter_map(|(path, known)| Some((known.new?, path.clone(), known.mark))).collect()
        };
        new.sort_unstable_by_key(|&(turn, ..)| Reverse(turn));
        let mut lines: Vec<Vec<u8>> = Vec::new();
        for (_, path, mark) in &new {
            // a name of two lines can't be told from two names
            if !path.as_os_str().as_bytes().contains(&b'\n') {
                lines.push([format!("{mark}\t").as_bytes(), path.as_os_str().as_bytes()].concat());
            }
        }
        let is_old = |line: &&[u8]| {
            parted(line).is_some_and(|(_, of)| new.iter().all(|(_, path, _)| path != of))
        };
        let others = old.split(|&byte| byte == b'\n').filter(is_old);
        lines.extend(others.map(<[u8]>::to_vec));
        lines.truncate(KEPT);
        let mut said = lines.join(&b'\n');
        said.push(b'\n');
        // what somebody reads is nobody else's business
        desktop::replace_with(&self.0.file, &said, 0o600)?;
        let mut places = self.places();
        for (turn, path, _) in &new {
            if let Some(known) = places.known.get_mut(path).filter(|it| it.new == Some(*turn)) {
                known.new = None;
            }
        }
        Ok(())
    }
}

/// Writes the list once nobody has gone on for a moment, unless it is needed no more by then.
fn write_soon(list: &Weak<Inner>, mut before: u64) {
    for turn in 1..=LONGEST {
        thread::sleep(MOMENT);
        let Some(shelf) = list.upgrade().map(Shelf) else { return };
        let mut places = shelf.places();
        if std::mem::replace(&mut before, places.turns) == places.turns || turn == LONGEST {
            // what is told from here on may come too late for this one
            places.waits = false;
            drop(places);
            return shelf.finish();
        }
    }
}

/// What a line says, and of which file.
fn parted(line: &[u8]) -> Option<(&[u8], &Path)> {
    let tab = line.iter().position(|&byte| byte == b'\t')?;
    Some((&line[..tab], Path::new(OsStr::from_bytes(&line[tab + 1..]))))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::desktop::test::Folder;

    fn at(page: usize) -> Mark {
        Mark::Paper(Stand { page, ..Stand::default() })
    }

    #[test]
    fn a_line_says_all_there_is_to_a_place() {
        let zooms = [Some(Zoom::Whole), Some(Zoom::By(150))];
        let marks = [
            Mark::Book(Place { chapter: 3, block: 12, byte: 40 }),
            Mark::Paper(Stand { page: 7, share: 0.25, zooms }),
            Mark::Paper(Stand { page: 0, share: 1.0, zooms: [Some(Zoom::Fit), None] }),
        ];
        for mark in marks {
            assert_eq!(Mark::read(&mark.to_string()), Some(mark));
        }
        for wrong in ["", "p", "p 3", "p 3 NaN - -", "p 3 7 - -", "p -1 0 - -", "1 2", "1 2 x"] {
            assert_eq!(Mark::read(wrong), None, "{wrong}");
        }
        // a size nobody can have chosen is none
        assert_eq!(Mark::read("p 3 0 0 -5"), Some(at(3)));
    }

    #[test]
    fn the_list_has_the_last_ones_first_and_what_other_windows_wrote() {
        let folder = Folder::new();
        let file = folder.write("files/reading", "3 12 40\t/books/old.epub\n");
        let odd = Path::new(OsStr::from_bytes(b"/books/\xff\tb.pdf"));
        let (one, two) = (Shelf::new(file.clone()), Shelf::new(file.clone()));
        let old = Path::new("/books/old.epub");
        assert_eq!(one.known(old), None);
        let left = Mark::Book(Place { chapter: 3, block: 12, byte: 40 });
        assert_eq!((one.look_up(old), one.known(old)), (Some(left), Some(left)));

        one.tell(odd, at(4));
        two.tell(Path::new("/books/a.pdf"), at(8));
        two.tell(Path::new("/books/two\nlines.pdf"), at(1));
        // what was told here goes before what the disk has
        assert_eq!((one.look_up(odd), two.look_up(odd)), (Some(at(4)), None));
        one.finish();
        two.finish();
        assert_eq!(two.look_up(odd), Some(at(4)));
        two.tell(odd, at(0));
        two.finish();
        assert_eq!(one.look_up(odd), Some(at(0)));
        let lines =
            b"p 0 0.0000 - -\t/books/\xff\tb.pdf\np 8 0.0000 - -\t/books/a.pdf\n3 12 40\t/books/old.epub\n";
        assert_eq!(fs::read(&file).unwrap(), lines);

        for number in 0..KEPT {
            one.tell(Path::new(&format!("/more/{number}")), at(1));
        }
        one.finish();
        let said = fs::read_to_string(&file).unwrap();
        assert!(said.starts_with(&format!("p 1 0.0000 - -\t/more/{}\n", KEPT - 1)), "{said}");
        assert_eq!(said.lines().count(), KEPT);
    }

    #[test]
    fn it_is_written_by_itself_a_moment_later() {
        let folder = Folder::new();
        let shelf = Shelf::new(folder.0.join("files/reading"));
        let path = Path::new("/books/a.pdf");
        shelf.tell(path, at(1));
        shelf.tell(path, at(2));
        let begun = Instant::now();
        while Shelf::new(folder.0.join("files/reading")).look_up(path) != Some(at(2)) {
            assert!(begun.elapsed() < Duration::from_secs(20), "it was never written");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
