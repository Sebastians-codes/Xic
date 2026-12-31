//! Finding files below a folder by their names or by what is in them, while somebody types.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{CWD, OFlags};

use super::entry::{Facts, Kind};
use super::key::{fold, sort_key};
use super::lines::{Line, Needle, Scratch, lines_with};
use super::look::{Filter, find, fold_with_places, join};
use super::stat::{lock, look_at};
use super::tree::{Dir, Part, THREADS, Tree};

/// More hits than this nobody reads: the best of them are shown and the rest counted.
pub const LIMIT: usize = 1000;
/// With fewer names found than this, those come too that only have the letters in this order.
const FEW: usize = 20;
/// Between two rounds of news while the disk is read.
const GAP: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Within {
    /// Each word must be in the name or in that of a folder above, at least one in the name.
    /// `src/main` wants `src` above; `*.jpg` is a pattern for the whole name. The best hits come
    /// first.
    #[default]
    Names,
    /// The text as it is typed, in files that are text. Hits come as they are found and keep
    /// their place. What git, npm and caches keep for themselves is left out.
    Contents,
    /// Files whose name another file has too, those of one name together. The text says which
    /// names, as in a [`Filter`]; empty means all of them.
    Twins,
}

#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Query {
    pub text: String,
    pub within: Within,
}

/// What was found so far.
#[derive(Clone)]
pub struct Found {
    pub query: Query,
    pub hits: Arc<[Hit]>,
    /// How many there are, with those beyond the thousand that are shown. A search in contents
    /// ends at the thousandth.
    pub total: usize,
    /// How many names, or files, were looked through.
    pub seen: usize,
    /// Folders and files that can't be read.
    pub unreadable: usize,
    pub done: bool,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub path: Arc<Path>,
    pub kind: Kind,
    pub link: bool,
    /// None until it was looked at, which is done within moments.
    pub facts: Option<Facts>,
    /// What matched in the name, as byte ranges in `name()`.
    pub spots: Vec<Range<usize>>,
    /// The first lines with the text, and how many have it.
    pub lines: Arc<[Line]>,
    pub line_count: usize,
}

impl Hit {
    pub fn name(&self) -> std::borrow::Cow<'_, str> {
        self.path.file_name().unwrap_or_default().to_string_lossy()
    }

    /// Its folder as seen from `root`, empty for a hit right in it.
    pub fn folder_below(&self, root: &Path) -> &Path {
        let folder = self.path.parent().unwrap_or(Path::new(""));
        folder.strip_prefix(root).unwrap_or(folder)
    }
}

/// A search below one folder. The names are read once, when it opens, and each query is
/// answered from memory. Dropping it ends everything.
pub struct Search(Arc<Shared>);

struct Shared {
    tree: Arc<Tree>,
    query: Mutex<Query>,
    /// Counts the queries; one is over when the next was asked.
    asked: AtomicU64,
    closed: AtomicBool,
}

impl Search {
    /// Returns at once. `send` is called on another thread, never two at a time; each time with
    /// all there is for the last query.
    pub fn open(
        root: impl Into<PathBuf>,
        hidden: bool,
        send: impl Fn(Found) + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            tree: Tree::read(root.into().into(), hidden),
            query: Mutex::default(),
            asked: AtomicU64::new(0),
            closed: AtomicBool::new(false),
        });
        let finder = shared.clone();
        thread::spawn(move || finder.answer(&send));
        Self(shared)
    }

    pub fn root(&self) -> &Path {
        &self.0.tree.root
    }

    /// The query before it is dropped, also in the middle.
    pub fn ask(&self, query: Query) {
        *lock(&self.0.query) = query;
        self.0.asked.fetch_add(1, Ordering::SeqCst);
        self.0.tree.wake();
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::SeqCst);
        self.0.tree.end();
        self.0.tree.wake();
    }
}

/// Where a name stands in the tree: its part and its row there.
type Place = (u32, u32);

type Tell<'a> = &'a dyn Fn(Found);

impl Shared {
    fn is_over(&self, asked: u64) -> bool {
        self.closed.load(Ordering::Relaxed) || self.asked.load(Ordering::Relaxed) != asked
    }

    fn answer(&self, send: Tell<'_>) {
        let mut last = 0;
        loop {
            drop(self.tree.wait(None, |_| self.is_over(last)));
            if self.closed.load(Ordering::SeqCst) {
                return;
            }
            last = self.asked.load(Ordering::SeqCst);
            let query = lock(&self.query).clone();
            match query.within {
                Within::Names => self.names(&query, last, send),
                Within::Contents => self.contents(&query, last, send),
                Within::Twins => self.twins(&query, last, send),
            }
        }
    }

    fn names(&self, query: &Query, asked: u64, send: Tell<'_>) {
        let words = Words::new(&query.text);
        let mut round = Names::new(&words);
        let mut facts: HashMap<Place, Option<(Kind, Facts)>> = HashMap::new();
        loop {
            let (new, seen, unreadable, done) = {
                let grown = self.tree.wait(None, |grown| {
                    grown.parts.len() > round.parts.len() || grown.done || self.is_over(asked)
                });
                let new = grown.parts[round.parts.len()..].to_vec();
                (new, grown.names, grown.unreadable, grown.done)
            };
            let next = Instant::now() + GAP;
            round.add(new, &self.tree.dirs(), || self.is_over(asked));
            let best = round.best(&self.tree.dirs());
            let mut looked = 0;
            // most often all facts are there within this time, and one answer is enough
            for time in [Duration::from_millis(3), Duration::MAX] {
                let mut any = false;
                let began = Instant::now();
                while looked < best.len() && began.elapsed() < time && !self.is_over(asked) {
                    let place = best[looked];
                    facts.entry(place).or_insert_with(|| {
                        any = true;
                        let path = self.path(&round.parts, place);
                        let seen = look_at(CWD, path.as_os_str().as_bytes())?;
                        Some((seen.kind, seen.facts?))
                    });
                    looked += 1;
                    if time == Duration::MAX && !done && Instant::now() >= next {
                        break;
                    }
                }
                if self.is_over(asked) {
                    return;
                }
                if time < Duration::MAX || any {
                    let hits: Vec<Hit> = best
                        .iter()
                        .filter_map(|&place| {
                            let known = facts.get(&place).copied();
                            self.hit(&round.parts, place, known, |name| words.spots(name))
                        })
                        .collect();
                    let gone = best.len() - hits.len();
                    send(Found {
                        query: query.clone(),
                        total: round.total() - gone,
                        hits: hits.into(),
                        seen,
                        unreadable,
                        done: done && looked == best.len(),
                    });
                }
                if looked == best.len() {
                    break;
                }
            }
            if done {
                return;
            }
            drop(self.tree.wait(Some(next), |_| self.is_over(asked)));
        }
    }

    fn path(&self, parts: &[Arc<Part>], (part, row): Place) -> PathBuf {
        let (part, row) = (&parts[part as usize], row as usize);
        self.tree.path_of(&self.tree.dirs(), part.dir(row), part.name(row))
    }

    /// `known` is None when it wasn't looked at yet, Some(None) when it is gone.
    fn hit(
        &self,
        parts: &[Arc<Part>],
        place: Place,
        known: Option<Option<(Kind, Facts)>>,
        spots: impl Fn(&str) -> Vec<Range<usize>>,
    ) -> Option<Hit> {
        let part = &parts[place.0 as usize];
        let (kind, link) = part.kind(place.1 as usize);
        let (kind, facts) = match known {
            None => (kind, None),
            Some(known) => known.map(|(kind, facts)| (kind, Some(facts)))?,
        };
        let spots = spots(&String::from_utf8_lossy(part.name(place.1 as usize)));
        let path = self.path(parts, place).into();
        Some(Hit { path, kind, link, facts, spots, lines: Arc::default(), line_count: 0 })
    }

    fn contents(&self, query: &Query, asked: u64, send: Tell<'_>) {
        let Some(needle) = Needle::new(&query.text) else {
            return send(Found {
                query: query.clone(),
                hits: Arc::default(),
                total: 0,
                seen: 0,
                unreadable: 0,
                done: true,
            });
        };
        let hunt = Hunt {
            shared: self,
            needle,
            asked,
            next: Mutex::default(),
            found: Mutex::default(),
            count: AtomicUsize::new(0),
            seen: AtomicUsize::new(0),
            unreadable: AtomicUsize::new(0),
            left: AtomicUsize::new(THREADS),
        };
        thread::scope(|scope| {
            for _ in 0..THREADS {
                scope.spawn(|| {
                    hunt.work();
                    hunt.left.fetch_sub(1, Ordering::SeqCst);
                    self.tree.wake();
                });
            }
            let mut hits: Vec<Hit> = Vec::new();
            let mut next = Instant::now() + GAP / 2;
            loop {
                let over = || hunt.left.load(Ordering::SeqCst) == 0;
                let folders =
                    self.tree.wait(Some(next), |_| over() || self.is_over(asked)).unreadable;
                if self.is_over(asked) {
                    return;
                }
                next = Instant::now() + GAP;
                let done = over();
                let mut new = std::mem::take(&mut *lock(&hunt.found));
                new.sort_unstable_by_key(|&(place, _)| place);
                hits.extend(new.into_iter().map(|(_, hit)| hit));
                hits.truncate(LIMIT);
                send(Found {
                    query: query.clone(),
                    total: hits.len(),
                    hits: hits.as_slice().into(),
                    seen: hunt.seen.load(Ordering::Relaxed),
                    unreadable: folders + hunt.unreadable.load(Ordering::Relaxed),
                    done,
                });
                if done {
                    return;
                }
            }
        });
    }

    fn twins(&self, query: &Query, asked: u64, send: Tell<'_>) {
        let mut found = Found {
            query: query.clone(),
            hits: Arc::default(),
            total: 0,
            seen: 0,
            unreadable: 0,
            done: false,
        };
        let parts = loop {
            let until = Instant::now() + GAP;
            let grown = self.tree.wait(Some(until), |g| g.done || self.is_over(asked));
            if self.is_over(asked) {
                return;
            }
            (found.seen, found.unreadable) = (grown.names, grown.unreadable);
            if grown.done {
                break grown.parts.clone();
            }
            drop(grown);
            send(found.clone());
        };
        let name = |(part, row): Place| parts[part as usize].name(row as usize);
        let filter = Filter::new(&query.text);
        let (mut files, mut folded) = (Vec::new(), Vec::new());
        {
            let dirs = self.tree.dirs();
            for (at, part) in parts.iter().enumerate() {
                for row in 0..part.len() {
                    let noise = || dirs[part.dir(row) as usize].noise;
                    if part.kind(row) == (Kind::File, false)
                        && !noise()
                        && (filter.is_empty() || filter.matches_in(part.name(row), &mut folded))
                    {
                        let mut hash = DefaultHasher::new();
                        part.name(row).hash(&mut hash);
                        files.push((hash.finish(), (at as u32, row as u32)));
                    }
                }
            }
        }
        files.sort_unstable();
        let mut groups: Vec<_> = files
            .chunk_by(|a, b| a.0 == b.0 && name(a.1) == name(b.1))
            .filter(|group| group.len() > 1)
            .map(|group| {
                let mut key = Vec::new();
                sort_key(name(group[0].1), &mut folded, &mut key);
                (key, group)
            })
            .collect();
        groups.sort_unstable();
        found.total = groups.iter().map(|(_, group)| group.len()).sum();
        let mut hits = Vec::new();
        for (_, group) in groups {
            if hits.len() >= LIMIT || self.is_over(asked) {
                break;
            }
            let of_one_name = group.iter().filter_map(|&(_, place)| {
                let path = self.path(&parts, place);
                let seen = look_at(CWD, path.as_os_str().as_bytes());
                let known = seen.and_then(|seen| Some((seen.kind, seen.facts?)));
                self.hit(&parts, place, Some(known), |name| filter.spots(name))
            });
            let mut of_one_name: Vec<Hit> = of_one_name.collect();
            of_one_name.sort_by(|a, b| a.path.cmp(&b.path));
            hits.extend(of_one_name);
        }
        if !self.is_over(asked) {
            (found.hits, found.done) = (hits.into(), true);
            send(found);
        }
    }
}

/// Looking through the contents of files.
struct Hunt<'a> {
    shared: &'a Shared,
    needle: Needle,
    asked: u64,
    next: Mutex<(usize, usize)>,
    found: Mutex<Vec<(Place, Hit)>>,
    count: AtomicUsize,
    seen: AtomicUsize,
    unreadable: AtomicUsize,
    left: AtomicUsize,
}

impl Hunt<'_> {
    fn is_over(&self) -> bool {
        self.shared.is_over(self.asked) || self.count.load(Ordering::Relaxed) >= LIMIT
    }

    fn work(&self) {
        let mut scratch = Scratch::default();
        while let Some((part, at, rows)) = self.take() {
            for row in rows {
                if self.is_over() {
                    return;
                }
                if part.kind(row) != (Kind::File, false) {
                    continue;
                }
                let path = {
                    let dirs = self.shared.tree.dirs();
                    let dir = part.dir(row);
                    if dirs[dir as usize].noise {
                        continue;
                    }
                    self.shared.tree.path_of(&dirs, dir, part.name(row))
                };
                self.look_into(path, (at as u32, row as u32), &mut scratch);
            }
        }
    }

    /// Some files to look into, waiting for them while the tree still grows.
    fn take(&self) -> Option<(Arc<Part>, usize, Range<usize>)> {
        const BITE: usize = 32;
        let mut next = lock(&self.next);
        loop {
            let (at, row) = *next;
            let part = {
                let more = |parts: usize| parts > at;
                let grown = self
                    .shared
                    .tree
                    .wait(None, |grown| more(grown.parts.len()) || grown.done || self.is_over());
                grown.parts.get(at)?.clone()
            };
            if row < part.len() {
                let to = part.len().min(row + BITE);
                next.1 = to;
                return Some((part, at, row..to));
            }
            *next = (at + 1, 0);
        }
    }

    fn look_into(&self, path: PathBuf, place: Place, scratch: &mut Scratch) {
        self.seen.fetch_add(1, Ordering::Relaxed);
        let open = |more: OFlags| {
            let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK | more;
            OpenOptions::new().read(true).custom_flags(flags.bits() as i32).open(&path)
        };
        // a search isn't reading: the time of the last access stays, where that is allowed
        let file = open(OFlags::NOATIME).or_else(|_| open(OFlags::empty()));
        let lines = file.and_then(|mut file| {
            lines_with(&mut file, &self.needle, scratch, || self.shared.is_over(self.asked))
        });
        match lines {
            Err(_) => _ = self.unreadable.fetch_add(1, Ordering::Relaxed),
            Ok(Some((lines, line_count))) if line_count > 0 => {
                let seen = look_at(CWD, path.as_os_str().as_bytes());
                let hit = Hit {
                    path: path.into(),
                    kind: Kind::File,
                    link: false,
                    facts: seen.and_then(|seen| seen.facts),
                    spots: Vec::new(),
                    lines: lines.into(),
                    line_count,
                };
                lock(&self.found).push((place, hit));
                self.count.fetch_add(1, Ordering::Relaxed);
            }
            Ok(_) => {}
        }
    }
}

/// A query for names, taken apart.
struct Words {
    /// All of it, folded.
    whole: Vec<u8>,
    filter: Filter,
    /// Words that must be in a folder above: those before a slash.
    above: Vec<Vec<u8>>,
}

impl Words {
    fn new(text: &str) -> Self {
        let mut above = Vec::new();
        let mut rest = String::new();
        for word in text.split_whitespace() {
            let mut parts: Vec<&str> = word.split('/').filter(|part| !part.is_empty()).collect();
            rest.push_str(parts.pop().unwrap_or_default());
            rest.push(' ');
            above.extend(parts.into_iter().map(|part| {
                let mut folded = Vec::new();
                fold(part.as_bytes(), &mut folded);
                folded
            }));
        }
        let mut whole = Vec::new();
        fold(rest.trim().as_bytes(), &mut whole);
        above.truncate(16);
        Self { whole, filter: Filter::new(&rest), above }
    }

    /// As many as there are bits for them.
    fn in_name(&self) -> &[Vec<u8>] {
        let words = self.filter.words();
        &words[..words.len().min(16)]
    }

    fn is_empty(&self) -> bool {
        self.filter.is_empty()
    }

    /// The one word whose letters may also stand apart.
    fn letters(&self) -> Option<&[u8]> {
        match self.filter.words() {
            [word] if word.len() >= 3 && !self.filter.has_patterns() => Some(word),
            _ => None,
        }
    }

    fn spots(&self, name: &str) -> Vec<Range<usize>> {
        let spots = self.filter.spots(name);
        let Some(letters) = self.letters().filter(|_| spots.is_empty()) else { return spots };
        let (folded, from) = fold_with_places(name);
        let Some(span) = letters_in(&folded, letters) else { return spots };
        let mut rest = letters.iter().peekable();
        let mut spots: Vec<Range<usize>> = span
            .filter(|&at| rest.next_if(|&&letter| letter == folded[at]).is_some())
            .map(|at| from[at].clone())
            .collect();
        join(&mut spots);
        spots
    }
}

/// The part of `name` that has all of `letters` in order, if they don't stand too far apart.
fn letters_in(name: &[u8], letters: &[u8]) -> Option<Range<usize>> {
    let mut rest = letters.iter().peekable();
    let end = name.iter().position(|&b| {
        rest.next_if(|&&letter| letter == b);
        rest.peek().is_none()
    })?;
    // the last place to begin for this end
    let mut rest = letters.iter().rev().peekable();
    let from = (0..=end).rev().find(|&at| {
        rest.next_if(|&&letter| letter == name[at]);
        rest.peek().is_none()
    })?;
    (end + 1 - from <= letters.len() * 2 + 2).then_some(from..end + 1)
}

/// How well a name fits, the best highest. In this order: not in a noise folder, how it fits,
/// short, near.
type Rank = u32;

mod fit {
    pub const LETTERS: u32 = 1;
    /// Some words are only in folders above.
    pub const ABOVE: u32 = 2;
    pub const INSIDE: u32 = 3;
    /// Every word begins where a word of the name does.
    pub const WORDS: u32 = 4;
    pub const BEGIN: u32 = 5;
    /// But for what follows a dot.
    pub const STEM: u32 = 6;
    pub const WHOLE: u32 = 7;
}

fn rank(dir: &Dir, fit: u32, length: usize) -> Rank {
    let short = 255 - length.min(255) as u32;
    u32::from(!dir.noise) << 31 | fit << 27 | short << 16 | u32::from(u16::MAX - dir.depth)
}

/// What was found of one query so far; only grows with the tree.
struct Names<'a> {
    words: &'a Words,
    parts: Vec<Arc<Part>>,
    /// For each folder, which words are in its name or above.
    above: Vec<u32>,
    good: Best,
    letters: Best,
}

#[derive(Default)]
struct Best {
    all: usize,
    best: Vec<(Rank, Place)>,
}

impl Best {
    fn add(&mut self, rank: Rank, place: Place) {
        self.all += 1;
        self.best.push((rank, place));
        if self.best.len() >= LIMIT * 8 {
            self.trim();
        }
    }

    fn trim(&mut self) {
        if self.best.len() > LIMIT {
            self.best.select_nth_unstable_by(LIMIT, |a, b| b.cmp(a));
            self.best.truncate(LIMIT);
        }
    }

    fn join(&mut self, other: Self) {
        self.all += other.all;
        self.best.extend(other.best);
        self.trim();
    }
}

/// Of a row while its part is looked through.
#[derive(Clone, Copy)]
struct Got {
    words: u32,
    /// How the worst word fits, but for the one looked for now.
    others: u32,
    this: u32,
}

const NOTHING: Got = Got { words: 0, others: fit::WHOLE, this: fit::WHOLE };

impl<'a> Names<'a> {
    fn new(words: &'a Words) -> Self {
        let (good, letters) = (Best::default(), Best::default());
        Self { words, parts: Vec::new(), above: Vec::new(), good, letters }
    }

    fn total(&self) -> usize {
        self.good.all + if self.good.all < FEW { self.letters.all } else { 0 }
    }

    /// The best places, best first.
    fn best(&mut self, dirs: &[Dir]) -> Vec<Place> {
        let letters = if self.good.all < FEW { &self.letters.best[..] } else { &[] };
        let mut best: Vec<(Rank, Place)> = [&self.good.best, letters].concat();
        // of two that fit alike the one first in the alphabet, wherever the disk had them
        let name = |(part, row): Place| {
            let part = &self.parts[part as usize];
            (part.name(row as usize), &dirs[part.dir(row as usize) as usize].name)
        };
        best.sort_unstable_by(|a, b| {
            b.0.cmp(&a.0).then_with(|| name(a.1).cmp(&name(b.1))).then(a.1.cmp(&b.1))
        });
        best.truncate(LIMIT);
        best.into_iter().map(|(_, place)| place).collect()
    }

    fn add(&mut self, new: Vec<Arc<Part>>, dirs: &[Dir], is_over: impl Fn() -> bool + Sync) {
        let from = self.parts.len();
        self.parts.extend(new);
        if self.words.is_empty() {
            return;
        }
        self.look_above(dirs);
        let next = AtomicUsize::new(from);
        let good = AtomicUsize::new(self.good.all);
        let look = || {
            let (mut found, mut letters) = (Best::default(), Best::default());
            let mut got = Vec::new();
            while !is_over() {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(part) = self.parts.get(at) else { break };
                let before = found.all;
                self.look_through(part, at as u32, dirs, &mut got, &mut found);
                let all = good.fetch_add(found.all - before, Ordering::Relaxed);
                if let Some(word) = self.words.letters().filter(|_| all < FEW) {
                    look_for_letters(part, at as u32, dirs, word, &got, &mut letters);
                }
            }
            (found, letters)
        };
        let threads = THREADS.min(self.parts.len() - from);
        let all = if threads < 2 {
            vec![look()]
        } else {
            thread::scope(|scope| {
                let threads: Vec<_> = (0..threads).map(|_| scope.spawn(look)).collect();
                threads.into_iter().filter_map(|thread| thread.join().ok()).collect()
            })
        };
        for (found, letters) in all {
            self.good.join(found);
            self.letters.join(letters);
        }
    }

    /// Bits of words that only count above the name come after the others.
    fn above_bits(&self) -> u32 {
        let words = self.words.in_name().len();
        ((1 << self.words.above.len()) - 1) << words
    }

    fn look_above(&mut self, dirs: &[Dir]) {
        let words: Vec<&Vec<u8>> = self.words.in_name().iter().chain(&self.words.above).collect();
        // a single word has to be in the name itself
        if words.len() < 2 && self.words.above.is_empty() {
            return;
        }
        let new = &dirs[self.above.len()..];
        let own = |dirs: &[Dir]| {
            let mut folded = Vec::new();
            let bits = |dir: &Dir| {
                folded.clear();
                fold(&dir.name, &mut folded);
                let has = |(bit, word): (usize, &&Vec<u8>)| {
                    u32::from(find(&folded, word).is_some()) << bit
                };
                words.iter().enumerate().map(has).sum::<u32>()
            };
            dirs.iter().map(bits).collect::<Vec<u32>>()
        };
        if new.len() < 4096 {
            self.above.extend(own(new));
        } else {
            let share = new.len().div_ceil(THREADS);
            thread::scope(|scope| {
                let own = &own;
                let threads: Vec<_> =
                    new.chunks(share).map(|dirs| (dirs.len(), scope.spawn(|| own(dirs)))).collect();
                for (len, thread) in threads {
                    let bits = thread.join().unwrap_or_else(|_| vec![0; len]);
                    self.above.extend(bits);
                }
            });
        }
        for (at, dir) in dirs.iter().enumerate().skip(dirs.len() - new.len()) {
            self.above[at] |= self.above[dir.up as usize];
        }
    }

    fn look_through(
        &self,
        part: &Part,
        at: u32,
        dirs: &[Dir],
        got: &mut Vec<Got>,
        found: &mut Best,
    ) {
        got.clear();
        got.resize(part.len(), NOTHING);
        let words = self.words.in_name();
        for (bit, word) in words.iter().enumerate() {
            let (mut from, mut row) = (0, 0);
            let mut name = part.folded_at(0);
            while let Some(found) = find(&part.folded[from..], word) {
                let place = from + found;
                while name.end <= place {
                    row += 1;
                    name = part.folded_at(row);
                }
                let fit = match place - name.start {
                    0 => fit::BEGIN,
                    before if begins_word(part, row, &name, before) => fit::WORDS,
                    _ => fit::INSIDE,
                };
                let got = &mut got[row];
                if got.words & 1 << bit == 0 {
                    got.words |= 1 << bit;
                    (got.others, got.this) = (got.others.min(got.this), fit);
                } else {
                    got.this = got.this.max(fit);
                }
                // no other place in this name is better than its beginning
                from = if fit == fit::BEGIN { name.end } else { place + 1 };
            }
        }
        let own = (1u32 << words.len()) - 1;
        let all = own | self.above_bits();
        for (row, got) in got.iter_mut().enumerate() {
            if got.words == 0 && !words.is_empty() {
                continue;
            }
            let dir = part.dir(row) as usize;
            if all != got.words && all != got.words | self.above.get(dir).copied().unwrap_or(0) {
                continue;
            }
            let name = &part.folded[part.folded_at(row)];
            if !self.words.filter.fits_patterns(name) {
                got.words = 0;
                continue;
            }
            let whole = &self.words.whole;
            let fit = match name.strip_prefix(&whole[..]) {
                _ if words.is_empty() => fit::WORDS,
                Some([]) => fit::WHOLE,
                Some([b'.', ..]) => fit::STEM,
                _ if got.words & own != own => fit::ABOVE,
                // several words: only one of them can be at the beginning
                _ if words.len() > 1 && name.starts_with(&words[0]) => {
                    if got.others.min(got.this) >= fit::WORDS { fit::BEGIN } else { fit::INSIDE }
                }
                _ => got.others.min(got.this),
            };
            found.add(rank(&dirs[dir], fit, name.len()), (at, row as u32));
        }
    }
}

/// Whether a word of the name begins `before` bytes into it: after a sign, or at a big letter
/// after a small one.
fn begins_word(part: &Part, row: usize, folded: &Range<usize>, before: usize) -> bool {
    let sign = part.folded[folded.start + before - 1];
    if sign.is_ascii() && !sign.is_ascii_alphanumeric() {
        return true;
    }
    let name = part.name(row);
    name.len() == folded.len()
        && name[before].is_ascii_uppercase()
        && !name[before - 1].is_ascii_uppercase()
}

fn look_for_letters(
    part: &Part,
    at: u32,
    dirs: &[Dir],
    letters: &[u8],
    got: &[Got],
    found: &mut Best,
) {
    for row in (0..part.len()).filter(|&row| got[row].words == 0) {
        let name = &part.folded[part.folded_at(row)];
        if let Some(span) = letters_in(name, letters) {
            let apart = span.len() - letters.len();
            let length = apart * 8 + name.len() / 4;
            let dir = &dirs[part.dir(row) as usize];
            found.add(rank(dir, fit::LETTERS, length), (at, row as u32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_search_reads_no_further() {
        let search = Search::open(super::super::place("unread"), false, |_| {});
        let shared = search.0.clone();
        drop(search);
        assert!(shared.tree.stop.load(Ordering::SeqCst));
    }
}
