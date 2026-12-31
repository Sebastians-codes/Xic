//! The small pictures of the grid: only of what is in view, the first there first. Those in the
//! cache are fetched on threads of their own, and never wait for one that has to be made.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use qxtui::Size;
use qxtui::core::{Cancel, Picture};

use super::kept::{Most, trim};
use super::lanes::{Lanes, Work};
use crate::preview::{Edge, Failed, Thumb, Thumbs, Types};

/// The bytes are those of the pixels. What is dropped is fetched from the cache when back.
const KEPT: Most = Most { count: 600, bytes: 64 << 20 };

/// A file as it was when its picture was asked for, and how large it is to be.
pub type Of = (PathBuf, i128, Edge);

impl Work for Of {
    type Thing = (PathBuf, Edge);

    fn thing(&self) -> Self::Thing {
        (self.0.clone(), self.2)
    }
}

struct Held {
    time: i128,
    edge: Edge,
    /// `None`: there is no picture of it.
    made: Option<(Picture, Size)>,
    /// When it was last in view, by [`Pictures::turn`].
    seen: u64,
}

impl Held {
    fn bytes(&self) -> usize {
        let Some((_, size)) = &self.made else { return 0 };
        4 * size.w.max(0) as usize * size.h.max(0) as usize
    }
}

#[derive(Default)]
pub struct Pictures {
    held: HashMap<PathBuf, Held>,
    /// Counts the times asked.
    turn: u64,
    lanes: Arc<Lanes<Of>>,
}

impl Pictures {
    /// Starts the threads that fetch and make pictures; `done` is told each, on one of them, and
    /// `fetched` is called when all that only have to be fetched have been.
    pub fn start(
        &self,
        thumbs: &Thumbs,
        types: &Types,
        done: impl Fn(Of, Option<Thumb>) + Clone + Send + 'static,
        fetched: impl Fn() + Clone + Send + 'static,
    ) {
        let cache = thumbs.clone();
        let quick = move |of: &Of| cache.cached(&of.0, of.2).map(Some);
        let (thumbs, types) = (thumbs.clone(), Arc::clone(types));
        let at_once = thumbs.at_once();
        let slow = move |of: &Of, cancel: &Cancel| {
            let made = thumbs.get(&of.0, &types(&of.0), of.2, cancel);
            (!matches!(made, Err(Failed::Cancelled))).then(|| made.ok())
        };
        self.lanes.start(at_once, quick, slow, done, fetched);
    }

    /// The picture of `path`; while a new one is made, the one there was.
    pub fn of(&self, path: &Path) -> Option<&(Picture, Size)> {
        self.held.get(path)?.made.as_ref()
    }

    /// Asks for those of `files` that there are none of, the first of them first. What was asked
    /// for before and is not among them is given up, also when it is being made.
    pub fn want(&mut self, files: Vec<(PathBuf, i128)>, edge: Edge) {
        self.turn += 1;
        for (path, _) in &files {
            if let Some(held) = self.held.get_mut(path) {
                held.seen = self.turn;
            }
        }
        trim(&mut self.held, self.turn, &KEPT, |held| (held.seen, held.bytes()));
        let missing = |(path, time): &(PathBuf, i128)| {
            self.held.get(path).is_none_or(|held| held.time != *time || held.edge < edge)
        };
        let waiting = files.into_iter().filter(missing).map(|(path, time)| (path, time, edge));
        self.lanes.want(&waiting.collect::<Vec<Of>>());
    }

    pub fn made(&mut self, (path, time, edge): Of, made: Option<(Picture, Size)>) {
        self.held.insert(path, Held { time, edge, made, seen: self.turn });
    }

    /// There is no picture of a file. Answers whether the one from before it changed shows on.
    pub fn failed(&mut self, of: Of) -> bool {
        let before = self.held.remove(&of.0).and_then(|held| held.made);
        let kept = before.is_some();
        self.made(of, before);
        kept
    }

    /// Drops the picture that shows on, unless the file has changed once more.
    pub fn gone(&mut self, (path, time, _): &Of) {
        if let Some(held) = self.held.get_mut(path).filter(|held| held.time == *time) {
            held.made = None;
        }
    }

    /// Whether some that only have to be fetched aren't there yet.
    pub fn is_fetching(&self) -> bool {
        self.lanes.is_fetching()
    }

    /// The files that a picture is still to come of.
    #[cfg(test)]
    pub fn asked(&self) -> Vec<PathBuf> {
        self.lanes.all().into_iter().map(|(path, ..)| path).collect()
    }

    /// Gives up what was asked for.
    pub fn rest(&self) {
        self.lanes.want(&[]);
    }

    /// Drops all, too.
    pub fn forget(&mut self) {
        self.rest();
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(range: std::ops::Range<usize>) -> Vec<(PathBuf, i128)> {
        range.map(|n| (PathBuf::from(n.to_string()), 0)).collect()
    }

    #[test]
    fn a_view_of_more_than_is_kept_asks_for_each_once() {
        let mut pictures = Pictures::default();
        let edge = Edge::filling(100);
        pictures.want(files(0..KEPT.count + 100), edge);
        assert_eq!(pictures.lanes.all().len(), KEPT.count + 100);
        for of in pictures.lanes.all() {
            pictures.made(of, None);
        }
        for _ in 0..3 {
            pictures.want(files(0..KEPT.count + 100), edge);
            assert_eq!((pictures.held.len(), pictures.lanes.all().len()), (KEPT.count + 100, 0));
        }
        // scrolled on: what is still in view stays, of the rest as many as are kept
        pictures.want(files(KEPT.count..KEPT.count + 150), edge);
        assert_eq!((pictures.held.len(), pictures.lanes.all().len()), (KEPT.count, 50));
        assert!(
            files(KEPT.count..KEPT.count + 100)
                .iter()
                .all(|(path, _)| pictures.held.contains_key(path))
        );
    }

    #[test]
    fn a_changed_file_and_a_larger_picture_are_asked_for_a_smaller_one_is_not() {
        let mut pictures = Pictures::default();
        let (small, large) = (Edge::filling(100), Edge::filling(400));
        assert!(small < large);
        let asked = |pictures: &mut Pictures, time, edge| {
            pictures.want(vec![(PathBuf::from("a"), time)], edge);
            pictures.lanes.all().len()
        };
        assert_eq!(asked(&mut pictures, 1, large), 1);
        pictures.made((PathBuf::from("a"), 1, large), None);
        assert_eq!(asked(&mut pictures, 1, small), 0);
        assert_eq!(asked(&mut pictures, 2, small), 1, "it changed");
        pictures.made((PathBuf::from("a"), 2, small), None);
        assert_eq!(asked(&mut pictures, 2, large), 1, "too small now");
        pictures.forget();
        assert!(pictures.lanes.all().is_empty());
    }
}
