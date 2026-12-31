//! A folder that is open: read on threads of its own, then kept as the disk has it.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io;
use std::ops::Range;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::entry::{Entries, Entry, Facts, GRAFTED, Id, Kind, PART};
use super::group::{self, Days, Group};
use super::key::Keys;
use super::look::{Filter, Look, Order};
use super::search::Hit;
use super::stat::{Names, Round, Seen, lock, look_at, open_folder, read_names};
use super::unfold::Branches;
use super::watch::{Change, Watch, watch};

/// Before this nobody has seen that nothing is there yet: what is complete by then comes at once
/// and whole.
const FIRST: Duration = Duration::from_millis(12);
/// Between two rounds of news that nobody asked for.
const GAP: Duration = Duration::from_millis(100);
/// Changes seldom come alone: a rename is two of them, an editor's save is more.
const MOMENT: Duration = Duration::from_millis(5);
/// How often a folder that is not there is looked for.
const PROBE: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub enum State {
    /// More is coming: names, or what the disk says of them.
    Reading,
    Ready,
    /// It was moved, deleted or its drive taken away. The rows are the last ones seen; when a
    /// folder is at its place again, its rows come by themselves.
    Gone,
    /// It can't be opened, for the reason given; when it can be again, the rows come by themselves
    /// as long as changes are heard of (`live`), else after a refresh.
    Failed(Arc<io::Error>),
}

/// The rows of a folder at one moment. Cheap to clone and to drop.
#[derive(Clone)]
pub struct Shown {
    pub(super) path: Arc<Path>,
    pub(super) entries: Entries,
    pub(super) rows: Arc<[u32]>,
    /// What the rows were made with.
    pub look: Look,
    pub state: State,
    /// The rows are all there and in their order. What the disk says of some may still be missing.
    pub settled: bool,
    /// Changes on the disk come by themselves; if not, [`Folder::refresh`] is the way.
    pub live: bool,
    /// Of the rows: how many are folders, how many are not, and the bytes in the latter.
    pub folders: usize,
    pub files: usize,
    pub bytes: u64,
    /// Entries left out for being hidden, and by the filter.
    pub hidden: usize,
    pub filtered: usize,
    /// Where each section begins, as a row, and its number. None when not grouped.
    pub(super) sections: Arc<[(u32, u32)]>,
    /// For what a search found, the hit in each slot; None for a folder's rows.
    pub(super) found: Option<Arc<[Option<Arc<Hit>>]>>,
    /// Where folders unfold among the rows, those that are.
    pub(super) branches: Option<Arc<Branches>>,
}

impl Shown {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The first row of each section and what it is called; nothing when not grouped.
    pub fn sections(&self) -> impl ExactSizeIterator<Item = (usize, Cow<'static, str>)> {
        let group = self.look.group;
        self.sections.iter().map(move |&(row, section)| (row as usize, group::name(group, section)))
    }

    pub fn get(&self, row: usize) -> Option<Entry<'_>> {
        self.rows.get(row).map(|&slot| self.entries.get(slot))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = Entry<'_>> {
        self.rows.iter().map(|&slot| self.entries.get(slot))
    }

    /// The entry, whether it has a row or not; None once it is gone.
    pub fn entry(&self, id: Id) -> Option<Entry<'_>> {
        self.entries.slot(id).map(|slot| self.entries.get(slot))
    }

    /// Looks through all rows: for when a new `Shown` came, not for every frame.
    pub fn row_of(&self, id: Id) -> Option<usize> {
        let slot = self.entries.slot(id)?;
        self.rows.iter().position(|&s| s == slot)
    }

    /// Looks through all rows, like [`row_of`](Self::row_of). Of an entry in an unfolded folder,
    /// `name` is the way to it from this one.
    pub fn row_named(&self, name: &OsStr) -> Option<usize> {
        let way = Path::new(name);
        let within = self.path.join(way.parent()?);
        let name = way.file_name()?.as_bytes();
        self.rows.iter().position(|&slot| {
            self.entries.name(slot) == name
                && (self.branches.is_none() || *self.folder_at(slot).0 == *within)
        })
    }

    pub fn path_of(&self, entry: &Entry<'_>) -> PathBuf {
        match self.hit(entry) {
            Some(hit) => hit.path.to_path_buf(),
            None => self.folder_at(entry.id.slot).0.join(entry.name),
        }
    }

    /// The folder an entry lies in, and how many unfolded ones that lies in, itself counted.
    fn folder_at(&self, slot: u32) -> (&Path, usize) {
        let grafted = slot.checked_sub(GRAFTED).zip(self.branches.as_ref());
        grafted.map_or((&self.path, 0), |(slot, branches)| {
            let of = branches.of[slot as usize / PART];
            let (path, depth) = &branches.folders[of as usize];
            (path, *depth)
        })
    }

    /// The folder an entry lies in, for all but what a search found.
    pub fn folder_of(&self, entry: &Entry<'_>) -> &Path {
        self.folder_at(entry.id.slot).0
    }

    /// Whether folders unfold among these rows.
    pub fn is_tree(&self) -> bool {
        self.branches.is_some()
    }

    /// How many unfolded folders an entry lies in.
    pub fn depth_of(&self, entry: &Entry<'_>) -> usize {
        self.folder_at(entry.id.slot).1
    }

    /// Whether a folder is unfolded; None for what can't be.
    pub fn unfolded(&self, entry: &Entry<'_>) -> Option<bool> {
        let branches = self.branches.as_ref().filter(|_| entry.is_folder())?;
        Some(branches.open.contains(&entry.id.slot))
    }

    /// The row of the unfolded folder that the entry in `row` lies in.
    pub fn row_above(&self, row: usize) -> Option<usize> {
        let depth = |row: usize| self.folder_at(self.rows[row]).1;
        let own = self.rows.get(row).map(|_| depth(row)).filter(|&own| own > 0)?;
        (0..row).rev().find(|&above| depth(above) < own)
    }

    /// The rows of what lies in the folder in `row` and shows below it.
    pub fn rows_below(&self, row: usize) -> Range<usize> {
        let depth = |slot: &u32| self.folder_at(*slot).1;
        let own = self.rows.get(row).map_or(0, depth);
        let rest = self.rows.get(row + 1..).unwrap_or_default();
        row + 1..row + 1 + rest.iter().take_while(|slot| depth(slot) > own).count()
    }

    /// How many of `rows` are no entries of unfolded folders.
    pub fn own_rows(&self, rows: Range<usize>) -> usize {
        match self.branches.as_ref().is_some_and(|branches| !branches.folders.is_empty()) {
            true => self.rows[rows].iter().filter(|&&slot| slot < GRAFTED).count(),
            false => rows.len(),
        }
    }

    /// What the search says of an entry it found, whose folder is not this one's path.
    pub fn hit(&self, entry: &Entry<'_>) -> Option<&Hit> {
        self.found.as_ref()?.get(entry.id.slot as usize)?.as_deref()
    }
}

/// A folder kept open. Dropping it ends the reading and watching; news already posted may still
/// arrive, which [`sent`](Self::sent) tells from another folder's.
pub struct Folder(Arc<Shared>);

struct Shared {
    path: Arc<Path>,
    closed: AtomicBool,
    mail: Mutex<Mail>,
    wake: Condvar,
    model: Mutex<Model>,
    watch: Mutex<Option<Watch>>,
}

#[derive(Default)]
struct Mail {
    letters: Vec<Letter>,
    /// A thread is at it. Between news there is none, so an open folder costs only its memory.
    attended: bool,
}

enum Letter {
    Look(Look),
    Refresh,
    InView(Range<usize>),
    Keep(HashSet<OsString>),
    Live(bool),
    Names(Names),
    HiddenList(HashSet<Vec<u8>>),
    NamesDone(io::Result<OwnedFd>),
    Seen(Vec<(Id, Option<Seen>)>),
    SeenAll,
    /// With the number of the reading whose watch saw it.
    Change(u32, Change),
    Changed(Changed),
    /// Whether a folder that was gone can be opened.
    Probed(bool),
}

impl Folder {
    /// Returns at once. `send` is called on other threads, never two at a time.
    pub fn open(
        path: impl Into<PathBuf>,
        look: Look,
        send: impl Fn(Shown) + Send + 'static,
    ) -> Self {
        let path: Arc<Path> = path.into().into();
        let model = Model::new(path.clone(), look, Box::new(send));
        let shared = Arc::new(Shared {
            path,
            closed: AtomicBool::new(false),
            mail: Mutex::default(),
            wake: Condvar::new(),
            model: Mutex::new(model),
            watch: Mutex::new(None),
        });
        shared.clone().read(0);
        Self(shared)
    }

    pub fn path(&self) -> &Path {
        &self.0.path
    }

    pub fn sent(&self, shown: &Shown) -> bool {
        Arc::ptr_eq(&self.0.path, &shown.path)
    }

    /// Another order or filter. The rows come within a frame, also in a big folder.
    pub fn set_look(&self, look: Look) {
        self.0.post(Letter::Look(look));
    }

    /// The rows on the screen: on a slow disk they are looked at before the others.
    pub fn in_view(&self, rows: Range<usize>) {
        self.0.post(Letter::InView(rows));
    }

    /// These names have a row whatever the filter says.
    pub fn keep(&self, names: HashSet<OsString>) {
        self.0.post(Letter::Keep(names));
    }

    /// Reads it again, also after it was gone or failed. Entries that are still there keep
    /// their [`Id`].
    pub fn refresh(&self) {
        self.0.post(Letter::Refresh);
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::SeqCst);
        *lock(&self.0.watch) = None;
        self.0.wake.notify_all();
    }
}

impl Shared {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn post(self: &Arc<Self>, letter: Letter) {
        let mut mail = lock(&self.mail);
        mail.letters.push(letter);
        if mail.attended {
            self.wake.notify_all();
        } else {
            mail.attended = true;
            let shared = self.clone();
            thread::spawn(move || shared.attend());
        }
    }

    /// Handles what comes, until nothing is left to do.
    fn attend(self: Arc<Self>) {
        let mut model = lock(&self.model);
        while let Some(letters) = self.letters(&model) {
            for letter in letters {
                model.take(letter, &self);
            }
            if model.due().is_some_and(|at| at <= Instant::now()) {
                model.act(&self);
            }
        }
    }

    /// What has come; nothing in it when something is due. None: there is nothing to wait for.
    fn letters(&self, model: &Model) -> Option<Vec<Letter>> {
        let mut mail = lock(&self.mail);
        loop {
            if self.is_closed() {
                mail.letters.clear();
                return None;
            }
            if !mail.letters.is_empty() {
                return Some(std::mem::take(&mut mail.letters));
            }
            let Some(due) = model.due() else {
                mail.attended = false;
                return None;
            };
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Some(Vec::new());
            }
            let woken = self.wake.wait_timeout(mail, left);
            mail = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Everything here can hang as long as a dead network drive likes: nobody waits for it.
    fn read(self: Arc<Self>, reading: u32) {
        thread::spawn(move || {
            // before the names, or what comes between the two would be missed
            let weak = Arc::downgrade(&self);
            let watching = watch(&self.path, move |change| {
                if let Some(shared) = weak.upgrade() {
                    shared.post(Letter::Change(reading, change));
                }
            });
            self.post(Letter::Live(watching.is_ok()));
            {
                let mut watch = lock(&self.watch);
                if self.is_closed() {
                    return;
                }
                *watch = watching.ok();
            }
            let done = open_folder(&self.path).and_then(|dir| {
                let mut lists_hidden = false;
                read_names(&dir, |names| {
                    lists_hidden |= names.iter().any(|(name, ..)| name == HIDDEN_LIST);
                    self.post(Letter::Names(names));
                    !self.is_closed()
                })?;
                let list = if lists_hidden { hidden_list(&self.path) } else { HashSet::new() };
                self.post(Letter::HiddenList(list));
                Ok(dir)
            });
            self.post(Letter::NamesDone(done));
        });
    }

    fn look_at_all(self: &Arc<Self>, dir: OwnedFd, round: Arc<Round>) {
        let shared = self.clone();
        thread::spawn(move || {
            round.run(&dir, |seen| {
                shared.post(Letter::Seen(seen));
                !shared.is_closed()
            });
            shared.post(Letter::SeenAll);
        });
    }
}

/// What the disk says of the names that changed.
struct Changed {
    changes: Changes,
    /// In the order of `changes.names`; an error when the folder itself can't be opened.
    seen: io::Result<Vec<Option<Seen>>>,
    hidden_list: Option<HashSet<Vec<u8>>>,
}

impl Changed {
    fn look(changes: Changes, folder: &Path) -> Self {
        let seen = open_folder(folder).map(|dir| {
            changes.names.iter().map(|name| look_at(dir.as_fd(), name)).collect::<Vec<_>>()
        });
        let hidden_list = changes.names.contains(HIDDEN_LIST).then(|| hidden_list(folder));
        Self { changes, seen, hidden_list }
    }
}

const HIDDEN_LIST: &[u8] = b".hidden";

/// Names, one a line, that the folder wants hidden: Nautilus and Dolphin heed it too.
fn hidden_list(folder: &Path) -> HashSet<Vec<u8>> {
    let path = folder.join(OsStr::from_bytes(HIDDEN_LIST));
    let is_file = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 1 << 20);
    let text = if is_file { std::fs::read(path).unwrap_or_default() } else { Vec::new() };
    text.split(|&b| b == b'\n').filter(|name| !name.is_empty()).map(<[u8]>::to_vec).collect()
}

/// What happened to names, in the order it did.
#[derive(Debug)]
enum Step {
    /// Deleted, or moved to another folder.
    Left(Vec<u8>),
    Moved(Vec<u8>, Vec<u8>),
}

/// Changes that have come and aren't in the entries yet.
#[derive(Default)]
struct Changes {
    names: BTreeSet<Vec<u8>>,
    steps: Vec<Step>,
    /// Steps that are half a rename, by its number.
    halves: HashMap<u32, usize>,
    /// The last that came is half a rename, and its other half would be here by then.
    half_until: Option<Instant>,
    /// The folder's own mode changed.
    itself: bool,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.names.is_empty() && !self.itself
    }

    /// Moves the entries of `slots`, by name, to where their files went. Answers with those
    /// whose file is no more, and the names they had.
    fn follow(&self, slots: &mut HashMap<Vec<u8>, u32>) -> HashMap<Vec<u8>, u32> {
        let names: HashMap<u32, Vec<u8>> =
            slots.iter().map(|(name, &slot)| (slot, name.clone())).collect();
        let mut dead = HashMap::new();
        let mut end = |slot: u32| _ = dead.insert(names[&slot].clone(), slot);
        for step in &self.steps {
            match step {
                Step::Left(name) => _ = slots.remove(name).map(&mut end),
                Step::Moved(from, to) => {
                    let Some(slot) = slots.remove(from) else { continue };
                    // what is moved over another file becomes that one: so programs save
                    if slots.contains_key(to) {
                        end(slot);
                    } else {
                        slots.insert(to.clone(), slot);
                    }
                }
            }
        }
        dead
    }
}

struct Model {
    path: Arc<Path>,
    send: Box<dyn Fn(Shown) + Send>,
    look: Look,
    filter: Filter,
    entries: Entries,
    keys: Keys,
    /// The days that `sorted` was made with.
    days: Days,
    /// All entries in order.
    sorted: Vec<u32>,
    rows: Arc<[u32]>,
    /// Slots that came, went or need another place in `sorted`.
    misplaced: HashSet<u32>,
    unsorted: bool,
    hidden_list: HashSet<Vec<u8>>,
    state: State,
    live: bool,
    /// Names are being read; those of a second reading are gathered here to be compared.
    reading: bool,
    /// Counts the readings; what the watch of an older one says of the folder itself is over.
    number: u32,
    /// The folder left its place since this reading began.
    left: bool,
    again: Option<HashMap<Vec<u8>, (Kind, bool, u64)>>,
    read_again: bool,
    round: Option<Arc<Round>>,
    in_view: Range<usize>,
    /// Names the filter does not leave out.
    keep: HashSet<OsString>,
    /// Looked at after the round began, so what it says of them may be older.
    newer: HashSet<Id>,
    /// Files seen under one name after the round began, by inode: what the round then says of
    /// their other names may be older too.
    told: HashSet<u64>,
    /// A name went to another file before the round saw which file it had been.
    unsure: bool,
    changes: Changes,
    /// A thread is looking at names that changed; the next ones wait for it.
    looking: bool,
    /// There is news; `urgent` when somebody waits for it.
    news: bool,
    urgent: bool,
    next: Instant,
    /// A thread is looking whether the folder is there again, and when the next may.
    probing: bool,
    probe_at: Instant,
}

impl Model {
    fn new(path: Arc<Path>, look: Look, send: Box<dyn Fn(Shown) + Send>) -> Self {
        Self {
            path,
            send,
            filter: Filter::new(&look.filter),
            look,
            entries: Entries::default(),
            keys: Keys::default(),
            days: Days::default(),
            sorted: Vec::new(),
            rows: Arc::default(),
            misplaced: HashSet::new(),
            unsorted: false,
            hidden_list: HashSet::new(),
            state: State::Reading,
            live: false,
            reading: true,
            number: 0,
            left: false,
            again: None,
            read_again: false,
            round: None,
            in_view: 0..0,
            keep: HashSet::new(),
            newer: HashSet::new(),
            told: HashSet::new(),
            unsure: false,
            changes: Changes::default(),
            looking: false,
            news: false,
            urgent: false,
            next: Instant::now() + FIRST,
            probing: false,
            probe_at: Instant::now(),
        }
    }

    /// When something is to be done without a letter.
    fn due(&self) -> Option<Instant> {
        if self.news && self.urgent {
            return Some(Instant::now());
        }
        let other = if self.news { Some(self.next) } else { self.next_look() };
        [other, self.next_probe()].into_iter().flatten().min()
    }

    /// When the folder is looked for again, if it is not there.
    fn next_probe(&self) -> Option<Instant> {
        let away = match &self.state {
            State::Gone => true,
            State::Failed(error) => error.kind() == io::ErrorKind::NotFound,
            State::Reading | State::Ready => false,
        };
        (away && !self.reading && !self.probing).then_some(self.probe_at)
    }

    /// When the changed names are looked at, if they can be.
    fn next_look(&self) -> Option<Instant> {
        let can = !self.reading && !self.looking && !self.changes.is_empty();
        can.then(|| self.changes.half_until.map_or(self.next, |until| until.max(self.next)))
    }

    fn act(&mut self, shared: &Arc<Shared>) {
        if self.next_look().is_some_and(|at| at <= Instant::now()) {
            self.looking = true;
            let (mut changes, shared) = (std::mem::take(&mut self.changes), shared.clone());
            // what they lead to may be beside them, and nobody says when that changes
            let links = self.entries.live().filter(|&slot| self.entries.get(slot).link);
            changes.names.extend(links.map(|slot| self.entries.name(slot).to_vec()));
            thread::spawn(move || {
                let changed = Changed::look(changes, &shared.path);
                shared.post(Letter::Changed(changed));
            });
        }
        if self.next_probe().is_some_and(|at| at <= Instant::now()) {
            (self.probing, self.probe_at) = (true, Instant::now() + PROBE);
            let shared = shared.clone();
            // a dead drive may never answer: then this thread waits, and nothing else does
            thread::spawn(move || {
                let there = open_folder(&shared.path).is_ok();
                shared.post(Letter::Probed(there));
            });
        }
        if self.news && (self.urgent || self.next <= Instant::now()) {
            self.show(shared);
        }
    }

    fn take(&mut self, letter: Letter, shared: &Arc<Shared>) {
        match letter {
            Letter::Look(look) => self.set_look(look),
            Letter::InView(rows) => {
                let others = self.in_view != rows;
                self.in_view = rows;
                self.look_first();
                self.urgent |= self.news && others && self.knows_view();
            }
            Letter::Keep(names) => {
                self.keep = names;
                if !self.filter.is_empty() {
                    (self.news, self.urgent) = (true, true);
                }
            }
            Letter::Refresh if self.reading || self.round.is_some() => self.read_again = true,
            Letter::Refresh => self.start_again(shared),
            Letter::Live(live) => self.live = live,
            Letter::Names(names) => self.add_names(&names),
            Letter::HiddenList(list) => self.hidden_list = list,
            Letter::NamesDone(Ok(dir)) => self.names_done(dir, shared),
            Letter::NamesDone(Err(error)) => {
                self.reading = false;
                self.again = None;
                self.fail(error);
                (self.news, self.urgent) = (true, true);
                if std::mem::take(&mut self.read_again) {
                    self.start_again(shared);
                }
            }
            Letter::Seen(seen) => self.learn(seen),
            Letter::SeenAll => {
                self.round = None;
                self.newer.clear();
                self.told.clear();
                if std::mem::take(&mut self.unsure) {
                    let shared = self.entries.live().filter(|&s| self.shared_file(s).is_some());
                    let names: Vec<_> = shared.map(|s| self.entries.name(s).to_vec()).collect();
                    self.changes.names.extend(names);
                }
                if !matches!(self.state, State::Gone) {
                    self.state = State::Ready;
                }
                (self.news, self.urgent) = (true, true);
                if std::mem::take(&mut self.read_again) {
                    self.start_again(shared);
                }
            }
            Letter::Change(reading, change) => self.note(reading, change, shared),
            Letter::Probed(there) => {
                self.probing = false;
                if there && !self.reading {
                    self.start_again(shared);
                }
            }
            Letter::Changed(changed) => {
                self.looking = false;
                self.apply(changed, shared);
                (self.news, self.urgent) = (true, true);
            }
        }
    }

    fn start_again(&mut self, shared: &Arc<Shared>) {
        (self.reading, self.left) = (true, false);
        self.number += 1;
        self.again = Some(HashMap::new());
        shared.clone().read(self.number);
    }

    /// The folder can't be opened, for now at least.
    fn fail(&mut self, error: io::Error) {
        let gone = matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory);
        // of a folder that never was there, the reason says more
        self.state = match gone && !self.sorted.is_empty() {
            true => State::Gone,
            false => State::Failed(error.into()),
        };
    }

    fn look_first(&self) {
        if let Some(round) = &self.round {
            let to = self.in_view.end.min(self.rows.len());
            round.look_first(&self.rows[self.in_view.start.min(to)..to]);
        }
    }

    fn set_look(&mut self, look: Look) {
        if look == self.look {
            return;
        }
        let order = |look: &Look| (look.sort, look.descending, look.folders_first, look.group);
        self.unsorted |= order(&look) != order(&self.look);
        self.filter = Filter::new(&look.filter);
        self.look = look;
        (self.news, self.urgent) = (true, true);
    }

    fn add(&mut self, name: &[u8], kind: Kind, link: bool) -> u32 {
        let slot = self.entries.add(name, kind, link);
        self.keys.set(slot, name);
        slot
    }

    fn add_names(&mut self, names: &Names) {
        if let Some(again) = &mut self.again {
            let all = names.iter().zip(names.inodes());
            again.extend(all.map(|((name, kind, link), &ino)| (name.to_vec(), (kind, link, ino))));
            return;
        }
        for (name, kind, link) in names.iter() {
            self.add(name, kind, link);
        }
        (self.unsorted, self.news) = (true, true);
    }

    fn names_done(&mut self, dir: OwnedFd, shared: &Arc<Shared>) {
        self.reading = false;
        if let Some(mut again) = self.again.take() {
            let left: Vec<u32> = self
                .entries
                .live()
                .filter(|&slot| again.remove(self.entries.name(slot)).is_none())
                .collect();
            self.renamed_unheard(&dir, left, &mut again);
            for (name, (kind, link, _)) in again {
                self.add(&name, kind, link);
            }
            self.unsorted = true;
        }
        self.state = match self.state {
            _ if self.left => State::Gone,
            State::Ready => State::Ready,
            // also when it was gone or failed: it is there again
            _ => State::Reading,
        };
        self.settle();
        let mut slots = self.rows.to_vec();
        let shown: HashSet<u32> = slots.iter().copied().collect();
        slots.extend(self.sorted.iter().filter(|slot| !shown.contains(slot)));
        let round = Arc::new(Round::new(self.entries.clone(), slots));
        self.round = Some(round.clone());
        self.look_first();
        (self.news, self.urgent) = (true, true);
        shared.look_at_all(dir, round);
    }

    /// Whether the disk has been asked about all rows on the screen.
    fn knows_view(&self) -> bool {
        let slots = self.in_view.clone().filter_map(|row| self.rows.get(row));
        let mut there = slots.filter(|&&slot| self.entries.is_live(slot));
        there.all(|&slot| self.entries.get(slot).facts.is_some())
    }

    /// Of the entries whose names are no more, those that are under a new name stay what they
    /// were, and the others go: a reading may come before the word of a rename.
    fn renamed_unheard(
        &mut self,
        dir: &OwnedFd,
        left: Vec<u32>,
        new: &mut HashMap<Vec<u8>, (Kind, bool, u64)>,
    ) {
        let by_inode: HashMap<u64, Vec<u8>> = match left.is_empty() {
            true => HashMap::new(),
            false => new.iter().map(|(name, &(.., ino))| (ino, name.clone())).collect(),
        };
        for slot in left {
            let was = self.entries.get(slot).facts.copied();
            let name =
                was.and_then(|was| by_inode.get(&was.inode).filter(|n| new.contains_key(*n)));
            // a number is soon given to a new file: its size and time say it is the same one
            let same = name.filter(|name| {
                let now = look_at(dir.as_fd(), name).and_then(|seen| seen.facts);
                now.zip(was)
                    .is_some_and(|(now, was)| (now.size, now.modified) == (was.size, was.modified))
            });
            match same {
                Some(name) => {
                    new.remove(name);
                    self.entries.rename(slot, name);
                    self.keys.set(slot, name);
                    self.misplaced.insert(slot);
                }
                None => self.entries.remove(slot),
            }
        }
    }

    fn learn(&mut self, seen: Vec<(Id, Option<Seen>)>) {
        let knew = self.knows_view();
        for (id, seen) in seen {
            let Some(slot) = self.entries.slot(id) else { continue };
            if self.newer.contains(&id) {
                continue;
            }
            match seen {
                Some(seen) => {
                    self.entries.learn(slot, seen.kind, seen.link, seen.facts);
                    if self.inode(slot).is_some_and(|inode| self.told.contains(&inode)) {
                        self.changes.names.insert(self.entries.name(slot).to_vec());
                    }
                }
                None => self.entries.remove(slot),
            }
        }
        (self.unsorted, self.news) = (true, true);
        // these are waited for, the others come with the next news
        self.urgent |= !knew && self.knows_view();
    }

    fn note(&mut self, reading: u32, change: Change, shared: &Arc<Shared>) {
        let changes = &mut self.changes;
        if changes.is_empty() {
            self.next = self.next.max(Instant::now() + MOMENT);
        }
        let half = matches!(change, Change::MovedFrom(..));
        changes.half_until = half.then(|| Instant::now() + MOMENT);
        match change {
            Change::Touched(name) => _ = changes.names.insert(name),
            Change::Deleted(name) => {
                changes.steps.push(Step::Left(name.clone()));
                changes.names.insert(name);
            }
            Change::MovedFrom(number, name) => {
                changes.halves.insert(number, changes.steps.len());
                changes.steps.push(Step::Left(name.clone()));
                changes.names.insert(name);
            }
            Change::MovedTo(number, name) => {
                if let Some(at) = changes.halves.remove(&number)
                    && let Step::Left(from) = &mut changes.steps[at]
                {
                    changes.steps[at] = Step::Moved(std::mem::take(from), name.clone());
                }
                changes.names.insert(name);
            }
            Change::Itself => changes.itself = true,
            Change::Gone if reading == self.number => {
                (self.state, self.left, self.live) = (State::Gone, true, false);
                (self.news, self.urgent) = (true, true);
            }
            Change::Gone => {}
            Change::Lost => self.take(Letter::Refresh, shared),
        }
    }

    /// Makes the entries whose names were touched what they are on the disk now. The events only
    /// tell which entry a file belongs to; whether it is there, and what it is, the disk says.
    fn apply(&mut self, Changed { changes, seen, hidden_list }: Changed, shared: &Arc<Shared>) {
        let seen = match seen {
            Ok(_) if self.left => return,
            Ok(seen) => seen,
            Err(error) => return self.fail(error),
        };
        if matches!(self.state, State::Gone | State::Failed(_)) {
            // it is there again, and what changed meanwhile nobody knows
            return self.take(Letter::Refresh, shared);
        }
        if let Some(list) = hidden_list {
            self.hidden_list = list;
        }
        let mut slots: HashMap<Vec<u8>, u32> = HashMap::new();
        for slot in self.entries.live() {
            if let Some(name) = changes.names.get(self.entries.name(slot)) {
                slots.insert(name.clone(), slot);
            }
        }
        let mut dead = changes.follow(&mut slots);
        let mut there = Vec::new();
        for (name, seen) in changes.names.into_iter().zip(seen) {
            match (seen, slots.remove(&name)) {
                (Some(seen), slot) => there.push((name, seen, slot)),
                (None, Some(slot)) => _ = dead.insert(self.entries.name(slot).to_vec(), slot),
                (None, None) => {}
            }
        }
        let unseen = |slot: u32| self.entries.get(slot).facts.is_none();
        self.unsure |= self.round.is_some()
            && (there.iter().filter_map(|&(.., slot)| slot).any(unseen)
                || dead.values().copied().any(unseen));
        let mut others = HashMap::new();
        for (name, seen, slot) in there {
            // a new file under the name of one that is no more is that one, saved anew
            let slot = match slot.or_else(|| dead.remove(&name)) {
                Some(slot) => slot,
                None => self.add(&name, seen.kind, seen.link),
            };
            if self.entries.name(slot) != name {
                self.entries.rename(slot, &name);
                self.keys.set(slot, &name);
                self.misplaced.insert(slot);
            }
            if let Some(was) = self.shared_file(slot) {
                others.entry(was.inode).or_insert(None);
            }
            self.learn_now(slot, seen);
            if let Some(facts) = self.shared_file(slot) {
                others.insert(facts.inode, Some(seen));
            }
        }
        for slot in dead.into_values() {
            if let Some(was) = self.shared_file(slot) {
                others.entry(was.inode).or_insert(None);
            }
            self.entries.remove(slot);
            self.misplaced.insert(slot);
        }
        if !others.is_empty() {
            self.tell_others(&others);
        }
    }

    /// The facts of a file that has other names, which may be in this folder.
    fn shared_file(&self, slot: u32) -> Option<Facts> {
        let facts = self.entries.get(slot).facts.filter(|facts| facts.links > 1);
        facts.filter(|_| self.inode(slot).is_some()).copied()
    }

    fn inode(&self, slot: u32) -> Option<u64> {
        let entry = self.entries.get(slot);
        entry.facts.filter(|_| !entry.link && !entry.is_folder()).map(|facts| facts.inode)
    }

    /// A change is told of one name only, but every name of a file shows it. `files`, by inode,
    /// are seen anew or, where a name of one is gone, still to be looked at.
    ///
    /// A name that comes, is written to and goes, all between two looks, tells nobody which file
    /// that was: the others keep what they show until the file changes again.
    fn tell_others(&mut self, files: &HashMap<u64, Option<Seen>>) {
        if self.round.is_some() {
            self.told.extend(files.keys());
        }
        for slot in self.entries.live().collect::<Vec<_>>() {
            // one that had no other name when it was last looked at may have one by now
            match self.inode(slot).and_then(|inode| files.get(&inode)) {
                Some(Some(seen)) => self.learn_now(slot, *seen),
                Some(None) if self.shared_file(slot).is_some() => {
                    self.changes.names.insert(self.entries.name(slot).to_vec());
                }
                _ => {}
            }
        }
    }

    /// What a look after the round began says, which the round then doesn't undo.
    fn learn_now(&mut self, slot: u32, Seen { kind, link, facts }: Seen) {
        let entry = self.entries.get(slot);
        if (entry.kind, entry.link, entry.facts) != (kind, link, facts.as_ref()) {
            self.entries.learn(slot, kind, link, facts);
            self.misplaced.insert(slot);
        }
        if self.round.is_some() {
            self.newer.insert(self.entries.id(slot));
        }
    }

    /// Brings `sorted` and `rows` up to date.
    fn settle(&mut self) {
        // only a whole sort moves on to a new day, or the order would not hold
        if self.unsorted {
            self.days = Days::now();
        }
        let (look, entries, keys) = (&self.look, &self.entries, &self.keys);
        let order = Order { look, entries, keys, days: self.days };
        if std::mem::take(&mut self.unsorted) {
            self.sorted = self.entries.live().collect();
            order.sort(&mut self.sorted);
        } else if !self.misplaced.is_empty() {
            self.sorted.retain(|slot| !self.misplaced.contains(slot));
            let new: Vec<u32> =
                self.misplaced.iter().copied().filter(|&s| self.entries.is_live(s)).collect();
            order.insert(&mut self.sorted, &new);
        }
        self.misplaced.clear();
        let mut folded = Vec::new();
        self.rows = (self.sorted.iter().copied())
            .filter(|&slot| {
                let name = self.entries.name(slot);
                (self.look.hidden || !self.is_hidden(name))
                    && (self.filter.is_empty()
                        || self.filter.matches_in(name, &mut folded)
                        || self.keep.contains(OsStr::from_bytes(name)))
            })
            .collect();
    }

    fn is_hidden(&self, name: &[u8]) -> bool {
        name.first() == Some(&b'.')
            || (!self.hidden_list.is_empty() && self.hidden_list.contains(name))
    }

    fn show(&mut self, shared: &Shared) {
        let began = Instant::now();
        self.settle();
        self.look_first();
        let (mut folders, mut bytes) = (0, 0);
        for &slot in self.rows.iter() {
            let entry = self.entries.get(slot);
            match entry.facts {
                _ if entry.is_folder() => folders += 1,
                Some(facts) => bytes += facts.size,
                None => {}
            }
        }
        let hidden = match self.look.hidden {
            true => 0,
            false => self.sorted.iter().filter(|&&s| self.is_hidden(self.entries.name(s))).count(),
        };
        let sections = sections(&self.look, &self.entries, &self.rows, &self.days);
        let shown = Shown {
            sections,
            found: None,
            branches: None,
            path: self.path.clone(),
            entries: self.entries.clone(),
            rows: self.rows.clone(),
            look: self.look.clone(),
            state: self.state.clone(),
            settled: !self.reading && (self.round.is_none() || !self.look.needs_facts()),
            live: self.live,
            folders,
            files: self.rows.len() - folders,
            bytes,
            hidden,
            filtered: self.sorted.len() - hidden - self.rows.len(),
        };
        (self.news, self.urgent) = (false, false);
        if !shared.is_closed() {
            (self.send)(shown);
        }
        // a folder so big that this takes long gets its news less often
        self.next = Instant::now() + GAP.max(began.elapsed() * 8);
    }
}

/// Where the sections of the rows begin.
pub(super) fn sections(
    look: &Look,
    entries: &Entries,
    rows: &[u32],
    days: &Days,
) -> Arc<[(u32, u32)]> {
    if look.group == Group::None {
        return Arc::default();
    }
    let mut sections: Vec<(u32, u32)> = Vec::new();
    for (row, &slot) in rows.iter().enumerate() {
        let entry = entries.get(slot);
        let section = match look.folders_first && entry.is_folder() {
            true => group::FOLDERS,
            false => group::section(look.group, &entry, days),
        };
        if sections.last().is_none_or(|&(_, last)| last != section) {
            sections.push((row as u32, section));
        }
    }
    sections.into()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::{Receiver, channel};

    use super::super::place;
    use super::*;

    /// A folder nobody reads: the letters come from the test.
    fn unread(path: &Path) -> (Arc<Shared>, Model) {
        let path: Arc<Path> = path.into();
        let model = || Model::new(path.clone(), Look::default(), Box::new(|_| {}));
        let shared = Arc::new(Shared {
            path: path.clone(),
            closed: AtomicBool::new(false),
            // nobody attends, so that nothing happens but what the test does
            mail: Mutex::new(Mail { attended: true, ..Mail::default() }),
            wake: Condvar::new(),
            model: Mutex::new(model()),
            watch: Mutex::new(None),
        });
        (shared, model())
    }

    fn until(news: &Receiver<Shown>, names: &str) -> Shown {
        loop {
            let shown = news.recv_timeout(Duration::from_secs(10)).expect(names);
            let now: Vec<_> = shown.iter().map(|e| e.name.to_str().unwrap().to_owned()).collect();
            if matches!(shown.state, State::Ready) && now.join(" ") == names {
                return shown;
            }
        }
    }

    #[test]
    fn half_a_rename_waits_for_the_other_half() {
        let (shared, mut model) = unread(&place("half"));
        (model.reading, model.next) = (false, Instant::now());
        model.note(0, Change::MovedFrom(1, b"a".to_vec()), &shared);
        assert!(model.due().unwrap() > Instant::now() + MOMENT / 2);
        // also when others came long before it
        model.next = Instant::now();
        assert!(model.due().unwrap() > Instant::now() + MOMENT / 2);
        model.note(0, Change::MovedTo(1, b"b".to_vec()), &shared);
        assert!(model.due().unwrap() <= Instant::now());
    }

    #[test]
    fn what_follows_a_change_at_once_is_looked_at_with_it() {
        let (shared, mut model) = unread(&place("together"));
        (model.reading, model.next) = (false, Instant::now());
        model.note(0, Change::Touched(b"a".to_vec()), &shared);
        let due = model.due().unwrap();
        assert!(due > Instant::now() + MOMENT / 2);
        // but more and more of them don't put it off
        model.note(0, Change::Touched(b"b".to_vec()), &shared);
        assert_eq!(model.due().unwrap(), due);
    }

    #[test]
    fn a_round_that_looked_before_a_change_does_not_undo_it() {
        let place = place("older");
        fs::write(place.join("a"), "old").unwrap();
        let (shared, mut model) = unread(&place);
        let slot = model.add(b"a", Kind::File, false);
        let id = model.entries.id(slot);
        let dir = open_folder(&place).unwrap();
        let old = look_at(dir.as_fd(), b"a");
        model.names_done(dir, &shared);
        fs::write(place.join("a"), "longer").unwrap();
        let changes = Changes { names: [b"a".to_vec()].into(), ..Changes::default() };
        model.take(Letter::Changed(Changed::look(changes, &place)), &shared);
        model.take(Letter::Seen(vec![(id, old)]), &shared);
        assert_eq!(model.entries.get(slot).facts.unwrap().size, 6);
    }

    /// Looks at `names`, and at what else the model wants looked at.
    fn touched(model: &mut Model, shared: &Arc<Shared>, place: &Path, names: &[&str]) {
        let mut changes = std::mem::take(&mut model.changes);
        changes.names.extend(names.iter().map(|name| name.as_bytes().to_vec()));
        model.take(Letter::Changed(Changed::look(changes, place)), shared);
    }

    type Looked = (Id, Option<Seen>);

    /// Two names of one file, not looked at yet, and what a look at each says at first.
    fn twins(name: &str) -> (PathBuf, Arc<Shared>, Model, [Looked; 2]) {
        let place = place(name);
        fs::write(place.join("a"), "").unwrap();
        fs::hard_link(place.join("a"), place.join("b")).unwrap();
        let (shared, mut model) = unread(&place);
        let dir = open_folder(&place).unwrap();
        let old = ["a", "b"].map(|name| {
            let slot = model.add(name.as_bytes(), Kind::File, false);
            (model.entries.id(slot), look_at(dir.as_fd(), name.as_bytes()))
        });
        model.names_done(dir, &shared);
        (place, shared, model, old)
    }

    fn facts(model: &Model, id: Id) -> Facts {
        *model.entries.get(model.entries.slot(id).unwrap()).facts.unwrap()
    }

    #[test]
    fn a_file_that_gets_another_name_changes_under_both() {
        let place = place("second");
        fs::write(place.join("a"), "").unwrap();
        let (shared, mut model) = unread(&place);
        (model.reading, model.state) = (false, State::Ready);
        touched(&mut model, &shared, &place, &["a"]);
        let a = model.entries.id(0);
        fs::hard_link(place.join("a"), place.join("b")).unwrap();
        fs::write(place.join("b"), "more").unwrap();
        touched(&mut model, &shared, &place, &["b"]);
        assert_eq!((facts(&model, a).links, facts(&model, a).size), (2, 4));
    }

    #[test]
    fn an_older_look_at_another_name_of_a_file_is_taken_again() {
        let (place, shared, mut model, [a, b]) = twins("twins");
        model.take(Letter::Seen(vec![a]), &shared);
        fs::write(place.join("a"), "longer").unwrap();
        touched(&mut model, &shared, &place, &["a"]);
        model.take(Letter::Seen(vec![b]), &shared);
        model.take(Letter::SeenAll, &shared);
        touched(&mut model, &shared, &place, &[]);
        assert_eq!(facts(&model, b.0).size, 6);
        // what was told while one round ran is nothing to the next
        assert!(model.told.is_empty());
    }

    #[test]
    fn a_name_gone_before_it_was_looked_at_may_have_changed_another() {
        for replaced in [false, true] {
            let (place, shared, mut model, [_, b]) = twins("unseen");
            fs::write(place.join("a"), "longer").unwrap();
            fs::remove_file(place.join("a")).unwrap();
            if replaced {
                fs::write(place.join("a"), "").unwrap();
            }
            touched(&mut model, &shared, &place, &["a"]);
            model.take(Letter::Seen(vec![b]), &shared);
            model.take(Letter::SeenAll, &shared);
            touched(&mut model, &shared, &place, &[]);
            assert_eq!((facts(&model, b.0).size, facts(&model, b.0).links), (6, 1));
        }
    }

    #[test]
    fn when_changes_were_lost_the_names_are_read_again() {
        let place = place("lost");
        for name in ["a", "b"] {
            fs::write(place.join(name), "").unwrap();
        }
        let (send, news) = channel();
        let folder = Folder::open(&place, Look::default(), move |shown| _ = send.send(shown));
        let b = until(&news, "a b").get(1).unwrap().id;
        *lock(&folder.0.watch) = None;
        fs::remove_file(place.join("a")).unwrap();
        fs::write(place.join("c"), "").unwrap();
        folder.0.post(Letter::Change(0, Change::Lost));
        assert_eq!(until(&news, "b c").row_of(b), Some(0));
    }

    #[test]
    fn files_stand_under_the_day_their_own_time_says() {
        let place = place("days");
        let day = Duration::from_secs(86_400);
        for (name, age) in [("new", 0), ("old", 800)] {
            let file = fs::File::create(place.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - day * age).unwrap();
        }
        let (send, news) = channel();
        let look = Look { group: Group::Date, ..Look::default() };
        let folder = Folder::open(&place, look, move |shown| _ = send.send(shown));
        let shown = until(&news, "new old");
        let said: Vec<_> = shown.sections().map(|(row, name)| (row, name.into_owned())).collect();
        assert_eq!(said, [(0, "Today".to_owned()), (1, "Earlier".to_owned())]);
        drop(folder);
    }

    /// The names of the entries that were there, after `changes` and what the disk says then.
    fn after(place: &Path, before: &[&str], changes: Vec<Change>) -> Vec<Option<String>> {
        let (shared, mut model) = unread(place);
        (model.reading, model.state) = (false, State::Ready);
        let slots: Vec<u32> =
            before.iter().map(|name| model.add(name.as_bytes(), Kind::File, false)).collect();
        let ids: Vec<Id> = slots.iter().map(|&slot| model.entries.id(slot)).collect();
        changes.into_iter().for_each(|change| model.note(0, change, &shared));
        let changed = Changed::look(std::mem::take(&mut model.changes), place);
        model.take(Letter::Changed(changed), &shared);
        let name = |id| {
            let slot = model.entries.slot(id)?;
            Some(String::from_utf8_lossy(model.entries.name(slot)).into_owned())
        };
        ids.into_iter().map(name).collect()
    }

    fn moved(number: u32, from: &str, to: &str) -> [Change; 2] {
        [Change::MovedFrom(number, from.into()), Change::MovedTo(number, to.into())]
    }

    #[test]
    fn each_entry_goes_where_its_own_file_went() {
        let place = place("follow");
        for name in ["log", "log.1", "log.2", "x", "y"] {
            fs::write(place.join(name), "").unwrap();
        }
        let some = |names: &[&str]| -> Vec<_> {
            names.iter().map(|&name| (!name.is_empty()).then(|| name.to_owned())).collect()
        };
        let all = |changes: &[&[Change]]| changes.concat();

        let rotated = all(&[&moved(1, "log.1", "log.2"), &moved(2, "log", "log.1")]);
        assert_eq!(after(&place, &["log", "log.1"], rotated), some(&["log.1", "log.2"]));
        let last_goes = all(&[
            &[Change::Deleted("log.2".into())],
            &moved(1, "log.1", "log.2"),
            &moved(2, "log", "log.1"),
            &[Change::Touched("log".into())],
        ]);
        let three = after(&place, &["log", "log.1", "log.2"], last_goes);
        assert_eq!(three, some(&["log.1", "log.2", ""]));
        let swapped = all(&[&moved(1, "x", "t"), &moved(2, "y", "x"), &moved(3, "t", "y")]);
        assert_eq!(after(&place, &["x", "y"], swapped), some(&["y", "x"]));
        let onward = all(&[&moved(1, "a", "b"), &moved(2, "b", "x")]);
        assert_eq!(after(&place, &["a"], onward), some(&["x"]));
        let saved_over = moved(1, "x.new", "x").to_vec();
        assert_eq!(after(&place, &["x", "x.new"], saved_over), some(&["x", ""]));
        let saved_beside = all(&[&moved(1, "x", "x~"), &[Change::Deleted("x~".into())]]);
        assert_eq!(after(&place, &["x"], saved_beside), some(&["x"]));
    }

    #[test]
    fn a_folder_that_leaves_while_it_is_read_is_gone() {
        let place = place("leaves");
        let (shared, mut model) = unread(&place);
        model.note(0, Change::Gone, &shared);
        model.take(Letter::NamesDone(open_folder(&place)), &shared);
        model.take(Letter::SeenAll, &shared);
        assert!(matches!(model.state, State::Gone));
        // read again, what the first watch still has to say counts no more
        model.take(Letter::Refresh, &shared);
        model.note(0, Change::Gone, &shared);
        model.take(Letter::NamesDone(open_folder(&place)), &shared);
        model.take(Letter::SeenAll, &shared);
        assert!(matches!(model.state, State::Ready));
    }

    #[test]
    fn a_reading_before_the_word_of_a_rename_keeps_the_entry() {
        let place = place("renamed-unheard");
        fs::write(place.join("a"), "abc").unwrap();
        let (shared, mut model) = unread(&place);
        let read_again = |model: &mut Model| {
            (model.again, model.reading) = (Some(HashMap::new()), true);
            let dir = open_folder(&place).unwrap();
            read_names(&dir, |names| {
                model.add_names(&names);
                true
            })
            .unwrap();
            model.take(Letter::NamesDone(Ok(dir)), &shared);
        };
        let slot = model.add(b"a", Kind::File, false);
        let dir = open_folder(&place).unwrap();
        model.learn_now(slot, look_at(dir.as_fd(), b"a").unwrap());
        let id = model.entries.get(slot).id;

        fs::rename(place.join("a"), place.join("b")).unwrap();
        read_again(&mut model);
        assert_eq!((model.entries.slot(id), model.entries.name(slot)), (Some(slot), &b"b"[..]));

        // another file, though it may well have been given the same number
        fs::remove_file(place.join("b")).unwrap();
        fs::write(place.join("c"), "longer").unwrap();
        read_again(&mut model);
        assert_eq!(model.entries.slot(id), None);
    }

    #[test]
    fn a_folder_that_is_there_again_comes_back_by_itself() {
        let place = place("comes-back");
        let at = place.join("f");
        fs::create_dir(&at).unwrap();
        fs::write(at.join("a"), "").unwrap();
        let (send, news) = channel();
        let _folder = Folder::open(&at, Look::default(), move |shown| _ = send.send(shown));
        until(&news, "a");
        fs::rename(&at, place.join("away")).unwrap();
        while !matches!(news.recv_timeout(Duration::from_secs(10)).unwrap().state, State::Gone) {}
        fs::create_dir(&at).unwrap();
        fs::write(at.join("b"), "").unwrap();
        until(&news, "b");
    }

    #[test]
    fn asked_to_read_again_during_a_reading_that_fails_it_does() {
        let (shared, mut model) = unread(&place("again"));
        model.take(Letter::Refresh, &shared);
        model.take(Letter::NamesDone(Err(io::Error::other("no"))), &shared);
        assert!(model.reading);
    }

    #[test]
    fn a_second_reading_without_a_hidden_list_hides_nothing() {
        let place = place("unlisted");
        for name in ["a", "b"] {
            fs::write(place.join(name), "").unwrap();
        }
        fs::write(place.join(".hidden"), "b").unwrap();
        let (send, news) = channel();
        let folder = Folder::open(&place, Look::default(), move |shown| _ = send.send(shown));
        until(&news, "a");
        *lock(&folder.0.watch) = None;
        fs::remove_file(place.join(".hidden")).unwrap();
        folder.refresh();
        until(&news, "a b");
    }

    #[test]
    fn rows_said_to_be_in_view_before_there_were_any_are_looked_at_first() {
        let place = place("view");
        let (shared, mut model) = unread(&place);
        (0..100).for_each(|n| _ = model.add(format!("{n:02}").as_bytes(), Kind::File, false));
        model.unsorted = true;
        model.take(Letter::InView(90..95), &shared);
        model.settle();
        let round = Arc::new(Round::new(model.entries.clone(), model.sorted.clone()));
        model.round = Some(round.clone());
        model.look_first();
        let first = Mutex::new(None);
        round.run(&open_folder(&place).unwrap(), |seen| {
            lock(&first).get_or_insert(seen[0].0);
            false
        });
        let first = first.into_inner().unwrap().unwrap();
        assert_eq!(model.entries.get(model.entries.slot(first).unwrap()).name, "90");
    }

    #[test]
    fn a_folder_closed_while_it_is_read_leaves_no_watch() {
        let (shared, _) = unread(&place("closed"));
        shared.closed.store(true, Ordering::SeqCst);
        shared.clone().read(0);
        while Arc::strong_count(&shared) > 1 {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(lock(&shared.watch).is_none());
    }
}
