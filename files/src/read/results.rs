//! What a [`Search`](super::Search) found, as the rows of a folder: sorted, filtered and grouped
//! like them, each known by an [`Id`](super::Id) that stays while its file is found.

use std::collections::{HashMap, HashSet};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::entry::{Entries, Entry};
use super::folder::{Shown, State, sections};
use super::group::{Days, Group};
use super::key::Keys;
use super::look::{Filter, Look, Order, Sort};
use super::search::Hit;

/// Small: a search gives a thousand hits at most, so all of it is done where it is asked.
pub struct Results {
    root: Arc<Path>,
    entries: Entries,
    keys: Keys,
    /// By slot.
    hits: Vec<Option<Arc<Hit>>>,
    slots: HashMap<PathBuf, u32>,
    /// The slots, as the search gave them.
    found: Vec<u32>,
    done: bool,
}

impl Results {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            entries: Entries::default(),
            keys: Keys::default(),
            hits: Vec::new(),
            slots: HashMap::new(),
            found: Vec::new(),
            done: false,
        }
    }

    /// Takes all there is now; `done` when no more will come.
    pub fn take(&mut self, hits: &[super::Hit], done: bool) {
        self.done = done;
        self.found.clear();
        let mut still = HashSet::with_capacity(hits.len());
        for hit in hits {
            let slot = match self.slots.get(&*hit.path) {
                Some(&slot) => {
                    self.entries.learn(slot, hit.kind, hit.link, hit.facts);
                    slot
                }
                None => self.add(hit),
            };
            self.hits[slot as usize] = Some(Arc::new(hit.clone()));
            self.found.push(slot);
            still.insert(slot);
        }
        self.slots.retain(|_, &mut slot| {
            let stays = still.contains(&slot);
            if !stays {
                self.entries.remove(slot);
                self.hits[slot as usize] = None;
            }
            stays
        });
    }

    fn add(&mut self, hit: &Hit) -> u32 {
        let name = hit.path.file_name().unwrap_or(hit.path.as_os_str()).as_bytes();
        let slot = self.entries.add(name, hit.kind, hit.link);
        self.entries.learn(slot, hit.kind, hit.link, hit.facts);
        self.keys.set(slot, name);
        if self.hits.len() <= slot as usize {
            self.hits.resize(slot as usize + 1, None);
        }
        self.slots.insert(hit.path.to_path_buf(), slot);
        slot
    }

    /// A file that was renamed or moved, with all below it, is the same entry at its new place.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let under: Vec<PathBuf> =
            self.slots.keys().filter(|path| path.starts_with(from)).cloned().collect();
        for old in under {
            let Some(slot) = self.slots.remove(&old) else { continue };
            let Ok(below) = old.strip_prefix(from) else { continue };
            let path = if below.as_os_str().is_empty() { to.into() } else { to.join(below) };
            let name = path.file_name().unwrap_or_default().as_bytes();
            self.entries.rename(slot, name);
            self.keys.set(slot, name);
            if let Some(hit) = &mut self.hits[slot as usize] {
                let hit = Arc::make_mut(hit);
                if hit.path.file_name() != path.file_name() {
                    hit.spots.clear();
                }
                hit.path = path.as_path().into();
            }
            self.slots.insert(path, slot);
        }
    }

    pub fn shown(&self, look: &Look) -> Shown {
        let mut look = look.clone();
        // the best first stand together as they are
        if look.sort == Sort::Found {
            look.group = Group::None;
        }
        let days = Days::now();
        let filter = Filter::new(&look.filter);
        let mut folded = Vec::new();
        let mut rows: Vec<u32> = self
            .found
            .iter()
            .copied()
            .filter(|&slot| self.entries.is_live(slot))
            .filter(|&slot| {
                filter.is_empty() || filter.matches_in(self.entries.name(slot), &mut folded)
            })
            .collect();
        let filtered = self.slots.len() - rows.len();
        if look.sort != Sort::Found {
            let order = Order { look: &look, entries: &self.entries, keys: &self.keys, days };
            order.sort(&mut rows);
        } else if look.descending {
            rows.reverse();
        }
        let (mut folders, mut bytes) = (0, 0);
        for entry in rows.iter().map(|&slot| self.entries.get(slot)) {
            match entry.facts {
                _ if Entry::is_folder(&entry) => folders += 1,
                Some(facts) => bytes += facts.size,
                None => {}
            }
        }
        Shown {
            sections: sections(&look, &self.entries, &rows, &days),
            found: Some(self.hits.clone().into()),
            path: self.root.clone(),
            entries: self.entries.clone(),
            files: rows.len() - folders,
            rows: rows.into(),
            look,
            state: if self.done { State::Ready } else { State::Reading },
            live: false,
            folders,
            bytes,
            hidden: 0,
            filtered,
            settled: self.done,
            branches: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::{Facts, Kind};

    fn hit(path: &str, size: u64) -> Hit {
        Hit {
            path: Path::new(path).into(),
            kind: Kind::File,
            link: false,
            facts: Some(Facts { size, ..Facts::default() }),
            spots: Vec::new(),
            lines: Arc::default(),
            line_count: 0,
        }
    }

    fn paths(shown: &Shown) -> Vec<String> {
        shown.iter().map(|e| shown.path_of(&e).display().to_string()).collect()
    }

    #[test]
    fn hits_are_rows_that_keep_their_identity_and_name_their_true_paths() {
        let mut results = Results::new(Path::new("/r"));
        let mut look = Look { sort: Sort::Found, ..Look::default() };
        results.take(&[hit("/r/a/same", 3), hit("/r/b/same", 1), hit("/r/b/other", 2)], false);
        let first = results.shown(&look);
        assert_eq!(paths(&first), ["/r/a/same", "/r/b/same", "/r/b/other"]);
        assert!(matches!(first.state, State::Reading));
        let id = first.get(1).unwrap().id;

        results.take(&[hit("/r/b/same", 1), hit("/r/b/other", 2)], true);
        look.sort = Sort::Size;
        let second = results.shown(&look);
        assert_eq!(paths(&second), ["/r/b/same", "/r/b/other"]);
        assert_eq!(second.row_of(id), Some(0));

        results.moved(Path::new("/r/b"), Path::new("/r/c"));
        let third = results.shown(&look);
        assert_eq!(paths(&third), ["/r/c/same", "/r/c/other"]);
        assert_eq!(third.row_of(id), Some(0));

        look.filter = "oth".into();
        let fourth = results.shown(&look);
        assert_eq!((paths(&fourth), fourth.filtered), (vec!["/r/c/other".to_owned()], 1));
    }
}
