//! The view: the rings, or tiles of characters where there are no pictures, and the
//! same folder as a list beside them.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc as Shared, Mutex, PoisonError};
use std::time::Duration;
use std::time::Instant;

use qxtui::anim::Transition;
use qxtui::core::canvas::Canvas;
use qxtui::core::{App, Cx, Flags, Picture, View, Widget, WidgetId};
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::terminal::pictures::{Colors, Format, Still};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use qxtui::text::syntax::TokenKind;
use qxtui::widgets::Strip;
use qxtui::{Color, Point, Rect, Size};

use crate::read::{Category, Kind as Entry};

use super::arcs::{Arc, Cut, GATHERED, MORE, Piece, lay, under};
use super::glide::{Change, GROW, LIGHT, Painter, Way};
use super::graph::{Graph, Inks, Shape};
use super::middle::{self, around, fitted};
use super::paint::{Dial, Slice};
use super::treemap::squarify;

mod rest;

pub use rest::Rested;
use rest::{By, Rest};

/// What was done in the view, with pieces named by the keys on the way from the root.
#[derive(Clone, Debug, PartialEq)]
pub enum UsageEvent {
    /// Another folder is in the middle.
    Entered(Vec<u64>),
    /// Enter on something that has no pieces.
    Opened(Vec<u64>),
    /// A right click on a piece, at this cell of the screen.
    Menu(Vec<u64>, Point),
    /// A right click on the graph beside its dots, where only the levels are to be chosen.
    Levels(Point),
    /// Another look, or another number of levels: to be remembered.
    Chosen,
    /// A dot of the graph has been rested on for a moment, or no longer is.
    Rested(Option<Box<Rested>>),
}

/// Where the view's pieces come from: the folder that the keys lead to from the root, with
/// what is below it as deep as the rings go. None where it is no longer there.
pub type Source = Shared<dyn Fn(&[u64], Cut) -> Option<Piece> + Send + Sync>;

/// With more dots than this the graph is cut and placed beside the window, which goes on.
const BIG: usize = 30_000;
/// The levels below the middle the graph shows at first.
pub const DEPTH: u32 = 2;
/// The most levels a key steps to before all of them.
const DEEPEST: u32 = 9;
/// The key of the look at whether that is done.
const WAIT: u32 = 100;
/// While the files are counted, how long a graph of a great many stays before the next.
const AGAIN: Duration = Duration::from_secs(4);

/// A graph being made: of which folder, and where it will be.
struct Job {
    way: Vec<u64>,
    depth: u32,
    done: Shared<Mutex<Option<(Piece, Graph)>>>,
}

/// How the folder in the middle is pictured.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Look {
    #[default]
    Rings,
    Blocks,
    Graph,
}

impl Look {
    /// The looks there are a choice of: rings need pictures.
    fn word(self) -> &'static str {
        match self {
            Self::Rings => "rings",
            Self::Blocks => "blocks",
            Self::Graph => "graph",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        [Self::Rings, Self::Blocks, Self::Graph].into_iter().find(|look| look.word() == word)
    }

    fn offered(pictures: bool) -> &'static [Look] {
        if pictures {
            &[Self::Rings, Self::Blocks, Self::Graph]
        } else {
            &[Self::Blocks, Self::Graph]
        }
    }
}

pub struct UsageView {
    source: Source,
    /// The folder whose pieces are all in the middle, made beside the window, and to how
    /// many levels.
    full: Option<(Vec<u64>, u32)>,
    /// The levels below the middle the graph shows, 0 for all there are.
    depth: u32,
    /// The graph of the folder in the middle has too many dots to be cut here.
    big: bool,
    job: Option<Job>,
    /// There is news since the job's source was asked, and when that was.
    stale: bool,
    asked: Option<Instant>,
    waiting: bool,
    /// The way from the root to the folder in the middle: each step's key and name.
    way: Vec<(u64, String)>,
    root: String,
    middle: Piece,
    /// Counts the times the middle changed.
    version: u64,
    /// The folders still to be counted.
    left: u32,
    arcs: Vec<Arc>,
    /// The way from the middle to what the keyboard is on, once it was used; never empty.
    chosen: Option<Vec<u32>>,
    /// The list is to show the chosen row, however it was scrolled.
    follow: bool,
    /// The way from the middle to what the pointer is on.
    pointed: Option<Vec<u32>>,
    /// The keys of the piece a menu or a question is about, marked whatever the pointer does.
    held: Option<Vec<u64>>,
    /// That menu or question: the mark goes once it has closed.
    held_for: Option<WidgetId>,
    places: Places,
    look: Look,
    graph: Graph,
    rest: Rest,
    /// Where the pointer is while on the choice between the two.
    over_switch: Option<(i32, i32)>,
    /// Whether pictures can be drawn, and so there is a choice.
    pictures: bool,
    rings: Option<Rings>,
    /// A way through a folder that the next frame starts.
    wanted: Option<Way>,
    /// The list's rows: pieces of the middle, and [`MORE`] for the row that holds the
    /// smallest until it is opened.
    rows: Vec<u32>,
    unfolded: bool,
    /// The hue each of the largest took, so it keeps it while they are counted.
    slots: HashMap<u64, usize>,
    /// When news of the count was last taken.
    told: Option<Instant>,
    /// The size of what is pointed at, in large figures.
    large: Option<Large>,
}

/// The large figures as they were last made, and what from: their words, where the rings'
/// centre was and the colour.
struct Large {
    of: (String, Dial, Size, [u8; 3]),
    /// In cells from the rings' top left corner.
    area: Rect,
    picture: Picture,
}

/// How many of the largest have a hue of their own.
const HUES: usize = 6;

/// A share under this is folded away in the list.
const TINY: f64 = 0.001;

/// Where the parts are, in cells of the view.
#[derive(Clone, Copy, Debug, Default)]
struct Places {
    chart: Rect,
    list: Rect,
    /// The list's first row shown.
    first: usize,
    cell: Size,
}

struct Rings {
    video: Picture,
    painter: Painter,
    /// What it shows.
    shown: Vec<Slice>,
    /// What that was made from: the folder, what stands out, where and in what colours.
    of: (u64, Vec<u32>, Dial, Colours),
}

impl Rings {
    fn dial(&self) -> Dial {
        self.of.2
    }
}

/// The theme's colours that the pieces take.
#[derive(Clone, PartialEq)]
struct Colours {
    hues: Vec<Color>,
    ground: Color,
    dull: Color,
}

impl UsageView {
    pub fn new(source: Source) -> Self {
        let middle = source(&[], Cut::Rings).unwrap_or_default();
        let arcs = lay(&middle);
        let root = middle.name.clone();
        let (way, version, left, chosen, pointed, held) = Default::default();
        let held_for = None;
        let follow = false;
        let (places, look, pictures, rings, wanted) = Default::default();
        let graph = Graph::default();
        let (rows, unfolded, slots, told) = Default::default();
        let large = Default::default();
        Self {
            source,
            full: None,
            depth: DEPTH,
            big: false,
            job: None,
            stale: false,
            asked: None,
            waiting: false,
            way,
            root,
            middle,
            version,
            left,
            arcs,
            chosen,
            follow,
            pointed,
            held,
            held_for,
            places,
            look,
            graph,
            rest: Rest::default(),
            over_switch: None,
            pictures,
            rings,
            wanted,
            rows,
            unfolded,
            slots,
            told,
            large,
        }
        .listed()
    }

    fn listed(mut self) -> Self {
        self.list_rows();
        self
    }

    /// Which pieces have a row, and which hues the largest have.
    fn list_rows(&mut self) {
        let total = self.middle.size.max(1) as f64;
        let tiny = |p: &Piece| p.smaller == 0 && (p.size as f64) < total * TINY;
        let all = 0..self.middle.below.len() as u32;
        let fold = !self.unfolded && self.middle.below.iter().filter(|p| tiny(p)).count() > 1;
        self.rows = all.filter(|&n| !fold || !tiny(&self.middle.below[n as usize])).collect();
        if fold {
            self.rows.push(MORE);
        }
        let mut largest: Vec<&Piece> =
            self.middle.below.iter().filter(|p| p.smaller == 0).collect();
        largest.sort_by_key(|p| std::cmp::Reverse(p.size));
        largest.truncate(HUES);
        // one that stays among the largest keeps its hue, even as they pass each other
        self.slots.retain(|key, _| largest.iter().any(|p| p.key == *key));
        // its name says which hue is its own, whichever the count finds first
        largest.sort_by(|a, b| a.name.cmp(&b.name));
        for piece in largest {
            if self.slots.contains_key(&piece.key) {
                continue;
            }
            let own = own_hue(&piece.name);
            let mut free = (0..HUES).map(|n| (own + n) % HUES);
            if let Some(free) = free.find(|n| !self.slots.values().any(|taken| taken == n)) {
                self.slots.insert(piece.key, free);
            }
        }
    }

    /// How many pieces the fold's row stands for, and their size.
    fn folded(&self) -> (usize, u64, u64) {
        let listed: std::collections::HashSet<u32> = self.rows.iter().copied().collect();
        let below = self.middle.below.iter().enumerate();
        let folded = below.filter(|(n, _)| !listed.contains(&(*n as u32)));
        folded.fold((0, 0, 0), |(n, size, files), (_, p)| (n + 1, size + p.size, files + p.files))
    }

    /// A view of a tree that is all there. Its pieces are named by where they are in it.
    pub fn of(tree: Piece) -> Self {
        fn number(piece: &mut Piece) {
            for (n, below) in piece.below.iter_mut().enumerate() {
                below.key = n as u64;
                number(below);
            }
        }
        let mut tree = tree;
        number(&mut tree);
        Self::new(std::sync::Arc::new(move |keys: &[u64], _: Cut| {
            let path: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
            tree.get(&path).cloned()
        }))
    }

    /// Takes what the source has now, with `left` folders still to be counted. Where the
    /// folder in the middle is gone, the nearest one above it takes its place.
    pub fn refresh(&mut self, left: u32) {
        // a few a second are seen, more only flicker and cost
        if left > 0 && self.told.is_some_and(|told| told.elapsed() < GROW) {
            return;
        }
        self.told = Some(Instant::now());
        self.left = left;
        self.stale = true;
        if self.look == Look::Graph && self.big && self.is_full(&self.way()) {
            return;
        }
        loop {
            let keys = self.keys(&[]);
            match self.fetch(&keys) {
                Some(mut middle) => {
                    // while they are counted, the pieces keep their places
                    if left > 0 {
                        keep_order(&mut middle, &self.middle);
                    }
                    let more = self.chosen.as_deref() == Some(&[MORE]);
                    // nothing where it is gone: a key would act on what took its place
                    let chosen = self.chosen.as_ref().and_then(|path| {
                        if more {
                            return Some(path.clone());
                        }
                        let keys = &self.keys(path)[self.way.len()..];
                        Some(find(&middle, keys)).filter(|found| found.len() == keys.len())
                    });
                    let pointed = self.pointed.take().map(|path| (self.keys(&path), path));
                    // the list stays where it was scrolled to, but for a chosen row in view
                    let rows = self.places.list.h.max(1) as usize;
                    let seen = self.places.first..self.places.first + rows;
                    let seen = self.row().is_some_and(|row| seen.contains(&row));
                    let follow = self.follow || seen;
                    self.show(middle, chosen);
                    self.follow = follow;
                    if more && self.rows.last() != Some(&MORE) {
                        self.chosen = None;
                    }
                    // what the pointer is on stays lit while it keeps its place
                    self.pointed =
                        pointed.filter(|(keys, path)| self.keys(path) == *keys).map(|p| p.1);
                    return;
                }
                None if self.way.pop().is_none() => return,
                None => {}
            }
        }
    }

    fn show(&mut self, middle: Piece, chosen: Option<Vec<u32>>) {
        self.full = None;
        self.arcs = lay(&middle);
        self.middle = middle;
        self.version += 1;
        (self.chosen, self.pointed, self.follow) = (chosen, None, true);
        self.list_rows();
    }

    fn keys(&self, path: &[u32]) -> Vec<u64> {
        let mut keys: Vec<u64> = self.way.iter().map(|(key, _)| *key).collect();
        let mut piece = &self.middle;
        for &n in path {
            let Some(below) = piece.below.get(n as usize) else { break };
            keys.push(below.key);
            piece = below;
        }
        keys
    }

    /// The keys on the way from the root to the folder in the middle.
    pub fn way(&self) -> Vec<u64> {
        self.way.iter().map(|(key, _)| *key).collect()
    }

    /// Takes another source for the same folders, in one step: `way` is its way to the folder
    /// that shows. Its keys are its own, so what is chosen and pointed at is looked up by the
    /// names on the way to it, and `same` says whether an old and a new key stand for one
    /// thing: two names may read alike. What is gone leaves nothing chosen, for a key would
    /// act on whatever took its place.
    pub fn take_over(
        &mut self,
        source: Source,
        way: Vec<(u64, String)>,
        left: u32,
        same: impl Fn(&[u64], &[u64]) -> bool,
    ) {
        let keys: Vec<u64> = way.iter().map(|(key, _)| *key).collect();
        self.source = source;
        // what was started on the old one would come back with the old keys
        self.job = None;
        let Some(middle) = self.fetch(&keys) else { return };
        let across = |path: &Vec<u32>| {
            if path[..] == [MORE] {
                return Some(path.clone());
            }
            let (mut piece, mut new) = (&middle, keys.clone());
            let mut found = Vec::new();
            for depth in 1..=path.len() {
                let was = self.middle.get(&path[..depth])?;
                let old = self.keys(&path[..depth]);
                let n = piece.below.iter().position(|p| {
                    if was.smaller > 0 || p.smaller > 0 {
                        return was.smaller > 0 && p.smaller > 0;
                    }
                    p.name == was.name && same(&old, &[new.as_slice(), &[p.key]].concat())
                })?;
                piece = &piece.below[n];
                new.push(piece.key);
                found.push(n as u32);
            }
            Some(found)
        };
        let chosen = self.chosen.as_ref().and_then(across);
        let held = self.held.as_ref().and_then(|keys| self.path_of(keys));
        let held = held.as_ref().and_then(across);
        let pointed = self.pointed.as_ref().and_then(across);
        let slots = self.slots.iter().filter_map(|(key, &slot)| {
            let was = self.middle.below.iter().find(|p| p.key == *key)?;
            let now = middle.below.iter().find(|p| p.name == was.name)?;
            Some((now.key, slot))
        });
        self.slots = slots.collect();
        (self.way, self.left, self.told) = (way, left, Some(Instant::now()));
        self.wanted = None;
        self.show(middle, chosen);
        self.pointed = pointed;
        self.held = held.map(|path| self.keys(&path));
        if self.chosen.as_deref() == Some(&[MORE]) && self.rows.last() != Some(&MORE) {
            self.chosen = None;
        }
        // the list stays where it was scrolled to
        self.follow = false;
    }

    /// Shows the folder at the end of `way`, each step's key and name; a glide leads to one a
    /// step away. Nothing is said of it: whoever asked knows.
    pub fn go(&mut self, way: Vec<(u64, String)>) {
        let keys: Vec<u64> = way.iter().map(|(key, _)| *key).collect();
        let now = self.way();
        if keys == now {
            return;
        }
        if keys.len() + 1 == now.len() && now.starts_with(&keys) {
            self.leave();
            return;
        }
        if keys.len() == now.len() + 1 && keys.starts_with(&now) {
            let below = self.middle.below.iter().position(|p| p.folder && p.key == keys[now.len()]);
            if let Some(n) = below {
                self.enter(&[n as u32]);
                return;
            }
        }
        if let Some(middle) = self.fetch(&keys) {
            self.way = way;
            self.start_over();
            self.show(middle, None);
        }
    }

    /// The keys of the piece that stands out, the one a key would act on. None for the rows
    /// that stand for several.
    pub fn on(&self) -> Option<Vec<u64>> {
        let lit = self.lit();
        let one = self.middle.get(&lit).is_some_and(|p| p.smaller == 0);
        (!lit.is_empty() && one).then(|| self.keys(&lit))
    }

    /// Looks at the piece `path` leads to from the folder in the middle, if it has pieces.
    fn enter(&mut self, path: &[u32]) -> Option<UsageEvent> {
        if path == [MORE] {
            self.unfold();
            return None;
        }
        let piece = self.middle.get(path)?;
        if piece.smaller > 0 {
            return None;
        }
        if !piece.folder {
            return Some(UsageEvent::Opened(self.keys(path)));
        }
        let keys = self.keys(path);
        let middle = self.fetch(&keys)?;
        let mut piece = &self.middle;
        for &n in path {
            piece = &piece.below[n as usize];
            self.way.push((piece.key, piece.name.clone()));
        }
        // the glide follows the arc that was taken, if it is one
        let taken = self.arcs.iter().find(|a| a.smaller == 0 && a.path == path).cloned();
        let slices = self.glide_from();
        self.start_over();
        self.show(middle, self.chosen.as_ref().map(|_| vec![0]));
        self.wanted = taken.map(|arc| Way { slices, arc, inwards: true });
        Some(UsageEvent::Entered(keys))
    }

    fn leave(&mut self) -> Option<UsageEvent> {
        let from = self.way.pop()?.0;
        let keys = self.keys(&[]);
        let Some(middle) = self.fetch(&keys) else {
            self.refresh(self.left);
            return Some(UsageEvent::Entered(self.keys(&[])));
        };
        let chosen = middle.below.iter().position(|p| p.key == from);
        self.start_over();
        self.show(middle, chosen.map(|n| vec![n as u32]));
        // the one come from is not left folded away
        if chosen.is_some_and(|n| !self.rows.contains(&(n as u32))) {
            (self.unfolded, self.follow) = (true, true);
            self.list_rows();
        }
        let came = chosen.map(|n| [n as u32]);
        let taken =
            self.arcs.iter().find(|a| a.smaller == 0 && came.is_some_and(|c| a.path == c)).cloned();
        let slices = self.glide_from();
        self.wanted = taken.map(|arc| Way { slices, arc, inwards: false });
        Some(UsageEvent::Entered(keys))
    }

    /// The pieces as they are painted now, for a glide to move.
    fn glide_from(&self) -> Vec<Slice> {
        self.rings.as_ref().map_or_else(Vec::new, |r| self.slices(&r.of.3, &[]))
    }

    /// Another folder: its own rows and hues.
    fn start_over(&mut self) {
        (self.unfolded, self.places.first) = (false, 0);
        self.slots.clear();
    }

    fn unfold(&mut self) {
        let first = self.rows.len().saturating_sub(1);
        self.unfolded = true;
        self.list_rows();
        self.chosen = self.rows.get(first).map(|&n| vec![n]);
        self.follow = true;
    }

    /// The pieces to paint, with the one `lit` leads to standing out and the way to it lit.
    fn slices(&self, colours: &Colours, lit: &[u32]) -> Vec<Slice> {
        // what has no arc of its own lies among the smaller ones beside it
        let hidden = !self.arcs.iter().any(|a| a.path == lit);
        self.arcs
            .iter()
            .map(|arc| {
                let parent = arc.path.len() - 1;
                let holds = hidden
                    && arc.smaller > 0
                    && lit.len() == arc.path.len()
                    && lit[..parent] == arc.path[..parent];
                let chosen = !lit.is_empty() && (arc.path == lit || holds);
                let inside = !lit.is_empty() && arc.path.starts_with(lit);
                let way = lit.starts_with(&arc.path);
                let mut colour = self.shade(colours, arc);
                let (mut push, mut raised) = ([0.0, 0.0], 0.0);
                if chosen {
                    colour = fuller(colour, 0.22);
                    (push, raised) = ([13.0, 13.0], 1.0);
                } else if !lit.is_empty() && !way && !inside {
                    // what lies in it stays clear
                    colour = colour.mix(colours.ground, 0.3);
                }
                Slice {
                    id: self.identity(&arc.path),
                    ring: arc.ring,
                    from: arc.from,
                    to: arc.to,
                    colour: [colour.r(), colour.g(), colour.b()],
                    push,
                    raised,
                }
            })
            .collect()
    }

    /// The folder `keys` lead to, cut as the look wants it.
    fn fetch(&mut self, keys: &[u64]) -> Option<Piece> {
        let rings = (self.source)(keys, Cut::Rings)?;
        self.big = false;
        if self.look != Look::Graph {
            return Some(rings);
        }
        // all of a great many is for the job to fetch
        if self.depth == 0 && rings.files > BIG as u64 {
            self.big = true;
            return Some(rings);
        }
        let web = (self.source)(keys, Cut::Web { depth: self.depth, most: BIG })?;
        self.big = more_than(&web, BIG);
        Some(if self.big { rings } else { web })
    }

    /// Whether the graph's dots are those of the folder in the middle.
    fn placed(&self) -> bool {
        !self.big || self.is_full(&self.way())
    }

    /// Whether the job's graph of the folder `way` leads to is the one that shows.
    fn is_full(&self, way: &[u64]) -> bool {
        self.full.as_ref().is_some_and(|(full, depth)| full == way && *depth == self.depth)
    }

    /// Takes the job's graph when it is done, and starts one where there is need. True while
    /// there is something to wait for.
    fn work(&mut self) -> bool {
        if let Some(job) = self.job.take() {
            let done = job.done.lock().unwrap_or_else(PoisonError::into_inner).take();
            match done {
                Some((middle, graph)) if job.way == self.way() && job.depth == self.depth => {
                    self.install(middle, graph);
                }
                Some(_) => {}
                None if Shared::strong_count(&job.done) > 1 => {
                    self.job = Some(job);
                    return true;
                }
                // the folder has gone
                None => return false,
            }
        }
        if !self.big {
            return false;
        }
        let way = self.way();
        let placed = self.is_full(&way);
        let due = self.left == 0 || self.asked.is_none_or(|at| at.elapsed() > AGAIN);
        if placed && !(self.stale && due) {
            return self.stale;
        }
        // the chart's size is known once it was painted
        let Some(mut graph) = self.graph.afresh() else { return true };
        let done = Shared::new(Mutex::new(None));
        let (source, slot, keys) = (Shared::clone(&self.source), Shared::clone(&done), way.clone());
        let chart = self.places.chart;
        let cells = (chart.w.max(0) * chart.h.max(0)) as usize;
        let depth = self.depth;
        std::thread::spawn(move || {
            let Some(middle) = source(&keys, Cut::Web { depth, most: usize::MAX }) else { return };
            graph.set_depth(depth);
            graph.sync(&middle, &keys, 0, cells);
            graph.settle();
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some((middle, graph));
        });
        self.job = Some(Job { way, depth, done });
        (self.stale, self.asked) = (false, Some(Instant::now()));
        true
    }

    /// Puts a job's graph and its pieces in place of what shows, what is chosen staying so.
    fn install(&mut self, middle: Piece, mut graph: Graph) {
        let way = self.way();
        let chosen = self
            .chosen
            .as_ref()
            .map(|path| if path[..] == [MORE] { None } else { Some(self.keys(path)) });
        graph.take_look(&self.graph);
        let chosen = match chosen {
            Some(Some(keys)) => Some(find(&middle, &keys[way.len()..])),
            Some(None) => Some(vec![MORE]),
            None => None,
        };
        let follow = self.follow;
        self.show(middle, chosen.filter(|path| !path.is_empty()));
        self.follow = follow;
        graph.of(self.version);
        (self.graph, self.full) = (graph, Some((way, self.depth)));
    }

    /// The look that shows: rings give way to tiles where there are no pictures.
    fn shown_look(&self) -> Look {
        match self.look {
            Look::Rings if !self.pictures => Look::Blocks,
            look => look,
        }
    }

    fn set_look(&mut self, look: Look) {
        let was = self.look;
        self.look = look;
        self.rings = None;
        if (was == Look::Graph) == (look == Look::Graph) {
            return;
        }
        let chosen = self.chosen.as_ref().map(|path| self.keys(path));
        if let Some(middle) = self.fetch(&self.keys(&[])) {
            let chosen = chosen.map(|keys| find(&middle, &keys[self.way.len()..]));
            self.show(middle, chosen.filter(|path| !path.is_empty()));
            self.follow = false;
        }
    }

    /// The look's word and the levels of the graph, as they are remembered.
    pub fn choice(&self) -> (&'static str, u32) {
        (self.look.word(), self.depth)
    }

    /// Takes what was chosen before.
    pub fn set_choice(&mut self, look: &str, depth: u32) {
        self.set_depth(depth);
        if let Some(look) = Look::from_word(look) {
            self.set_look(look);
        }
    }

    /// Shows `depth` levels below the middle in the graph, 0 for all there are.
    pub fn set_depth(&mut self, depth: u32) {
        if depth == self.depth {
            return;
        }
        self.depth = depth;
        if self.look != Look::Graph {
            return;
        }
        let chosen = self.chosen.as_ref().map(|path| self.keys(path));
        if let Some(middle) = self.fetch(&self.keys(&[])) {
            let chosen = chosen.map(|keys| find(&middle, &keys[self.way.len()..]));
            self.show(middle, chosen.filter(|path| !path.is_empty()));
            self.follow = false;
        }
    }

    /// The next of the looks there are.
    fn switch(&mut self) {
        let offered = Look::offered(self.pictures);
        let at = offered.iter().position(|&l| l == self.shown_look()).unwrap_or(0);
        self.set_look(offered[(at + 1) % offered.len()]);
    }

    /// Cuts the graph's dots anew where need be.
    fn sync_graph(&mut self) {
        if !self.placed() {
            self.graph.clear();
            return;
        }
        let way = self.way();
        let chart = self.places.chart;
        let cells = (chart.w.max(0) * chart.h.max(0)) as usize;
        self.graph.set_depth(self.depth);
        self.graph.sync(&self.middle, &way, self.version, cells);
    }

    /// Asks the graph for more of what a gathered dot stands for.
    fn open_more(&mut self, opened: bool) {
        if opened {
            self.sync_graph();
        }
    }

    /// The graph's colours: a piece takes the hue of the one of the middle's it lies in.
    fn inks(&self, theme: &qxtui::core::theme::Theme) -> Inks {
        let (hues, dull) = (palette(theme), theme.dim.to_rgb());
        let ground = ground(theme.panel_bg);
        let title = theme.title.to_rgb();
        let of = self.graph.dots.iter().map(|dot| {
            let top = dot.path.first().and_then(|&n| self.middle.below.get(n as usize));
            let slot = top.and_then(|p| self.slots.get(&p.key)).copied();
            let colour = match slot {
                _ if dot.path.is_empty() => title,
                _ if dot.shape == Shape::Rest => theme.text.to_rgb().mix(ground, 0.4),
                Some(slot) => hue(&hues, slot, dull),
                None => dull,
            };
            colour.mix(ground, 0.1 * dot.path.len().saturating_sub(1).min(3) as f32)
        });
        Inks {
            panel: theme.panel_bg,
            ground,
            text: theme.text,
            dim: theme.dim,
            title: theme.title,
            accent: theme.accent,
            faint: theme.faint,
            of: of.collect(),
        }
    }

    /// Keeps the piece `keys` lead to from the root marked, as if the pointer stayed on it,
    /// while the overlay `over` is open.
    pub fn hold(&mut self, keys: Vec<u64>, over: WidgetId) {
        (self.held, self.held_for) = (Some(keys), Some(over));
    }

    /// The way from the middle to the piece with these keys from the root, if it shows.
    fn path_of(&self, keys: &[u64]) -> Option<Vec<u32>> {
        let way = self.way();
        let mut piece = &self.middle;
        let below = keys.strip_prefix(way.as_slice())?.iter().map(|&key| {
            let n = piece.below.iter().position(|p| p.key == key)?;
            piece = &piece.below[n];
            Some(n as u32)
        });
        below.collect::<Option<Vec<u32>>>().filter(|path| !path.is_empty())
    }

    /// The way to what counts as pointed at: the held piece, else what the pointer is on.
    fn under(&self) -> Option<Vec<u32>> {
        let held = self.held.as_ref().and_then(|keys| self.path_of(keys));
        held.or_else(|| self.pointed.clone())
    }

    /// The way to what stands out: what is pointed at, or the row the keys are on. Empty
    /// where nothing does.
    fn lit(&self) -> Vec<u32> {
        let pointed = self.under().filter(|p| !p.is_empty());
        pointed.or_else(|| self.chosen.clone()).unwrap_or_default()
    }

    /// The same for the same piece, whatever its place.
    fn identity(&self, path: &[u32]) -> u64 {
        let mut piece = &self.middle;
        let mut id = DefaultHasher::new();
        for &n in path {
            let below = piece.below.get(n as usize);
            below.map_or(u64::MAX, |p| p.key).hash(&mut id);
            n.eq(&GATHERED).hash(&mut id);
            let Some(below) = below else { break };
            piece = below;
        }
        id.finish()
    }

    /// The colour an arc has at rest.
    fn shade(&self, colours: &Colours, arc: &Arc) -> Color {
        let top = arc.path.first().and_then(|&n| self.middle.below.get(n as usize));
        let slot = top.and_then(|p| self.slots.get(&p.key)).copied();
        let mut colour = match slot {
            Some(slot) if arc.smaller == 0 => hue(&colours.hues, slot, colours.dull),
            _ if arc.smaller > 0 => colours.dull.mix(colours.ground, 0.35),
            _ => colours.dull,
        };
        colour = colour.mix(colours.ground, 0.13 * arc.ring as f32);
        if arc.path.last().is_some_and(|n| n % 2 == 1) && arc.ring > 0 {
            colour = colour.mix(colours.ground, 0.18);
        }
        colour
    }

    /// The names from the root down to `lit`.
    fn path_text(&self, lit: &[u32]) -> String {
        let mut names = vec![self.root.clone()];
        names.extend(self.way.iter().map(|(_, name)| name.clone()));
        let mut piece = &self.middle;
        for &n in lit {
            let Some(below) = piece.below.get(n as usize) else { break };
            names.push(below.name.clone());
            piece = below;
        }
        // the whole disk's name is a stroke already
        if let [first, _, ..] = names.as_mut_slice() {
            first.truncate(first.trim_end_matches('/').len());
        }
        names.join("/")
    }

    /// The list's row of the piece the keys are on, or of the folder it is in.
    fn row(&self) -> Option<usize> {
        let top = self.chosen.as_ref()?[0];
        self.rows.iter().position(|&n| n == top)
    }

    /// Moves the keys' place `by` pieces along those beside it.
    fn step(&mut self, by: isize) {
        let Some(mut path) = self.chosen.take() else {
            // End asks for the last, every other key starts at the first
            let row = if by == isize::MAX { self.rows.last() } else { self.rows.first() };
            self.chosen = row.map(|&n| vec![n]);
            return;
        };
        let last = path.len() - 1;
        let beside = match last {
            0 => self.rows.len(),
            _ => self.middle.get(&path[..last]).map_or(0, |p| p.below.len()),
        };
        let now = match last {
            0 => self.rows.iter().position(|&n| n == path[0]).unwrap_or(0),
            _ => path[last] as usize,
        };
        let next = (now as isize).saturating_add(by).clamp(0, beside.saturating_sub(1) as isize);
        path[last] = match last {
            0 => self.rows.get(next as usize).copied().unwrap_or(0),
            _ => next as u32,
        };
        self.chosen = Some(path);
    }

    /// One ring further out: the largest piece of the chosen one, if it has an arc.
    fn outwards(&mut self) -> bool {
        let Some(mut path) = self.chosen.clone() else { return false };
        path.push(0);
        let drawn = self.arcs.iter().any(|a| a.path == path);
        if drawn {
            self.chosen = Some(path);
        }
        drawn
    }

    /// What is to be said of the piece `lit` leads to.
    fn about(&self, lit: &[u32]) -> Option<About> {
        if lit.is_empty() {
            return None;
        }
        if let Some(a) = self.arcs.iter().find(|a| a.smaller > 0 && a.path == lit) {
            let name = format!("{} smaller", a.smaller);
            return Some(About { name, size: a.size, files: a.files, folders: 0, note: None });
        }
        if self.look == Look::Graph && lit.last() == Some(&GATHERED) {
            let dot = &self.graph.dots[self.graph.dot_of(lit)? as usize];
            let name = format!("{} smaller", count_text(dot.smaller.into()));
            let (size, files) = (dot.size, dot.files);
            return Some(About { name, size, files, folders: 0, note: None });
        }
        if lit == [MORE] {
            let (count, size, files) = self.folded();
            let name = format!("{count} more");
            return Some(About { name, size, files, folders: 0, note: None });
        }
        let p = self.middle.get(lit)?;
        let name = p.name.clone();
        Some(About { name, size: p.size, files: p.files, folders: p.folders, note: p.note })
    }

    fn clicked<A: App>(&mut self, cx: &mut Cx<'_, A, UsageEvent>, path: &[u32]) -> bool {
        if let Some(done) = self.enter(path) {
            cx.ui.emit(done);
        }
        cx.ui.repaint();
        true
    }

    /// The way from the middle to what lies at a cell, and at the pixel where one is known.
    fn hit(&self, at: Point, pixel: Option<(f64, f64)>) -> Option<Vec<u32>> {
        let Places { chart, list, first, cell } = self.places;
        if list.contains(at.x, at.y) {
            let row = first + (at.y - list.y) as usize;
            return self.rows.get(row).map(|&n| vec![n]);
        }
        if !chart.contains(at.x, at.y) {
            return None;
        }
        // the graph's dots are found by their units
        if self.look == Look::Graph {
            return None;
        }
        if let Some(rings) = &self.rings {
            let dial = rings.dial();
            let (x, y) = pixel.unwrap_or_else(|| {
                let half = |n: i32| f64::from(n) + 0.5;
                (half(at.x - chart.x) * f64::from(cell.w), half(at.y - chart.y) * f64::from(cell.h))
            });
            if dial.in_middle(x, y) {
                return Some(Vec::new());
            }
            let (ring, turn) = dial.at(x, y)?;
            return under(&self.arcs, ring, turn).map(|n| self.arcs[n].path.clone());
        }
        let inside = |&(n, tile): &(usize, Rect)| {
            let below = inner(&self.middle.below[n], tile);
            let small = below.iter().find(|(_, r)| r.contains(at.x, at.y));
            let path = [Some(n), small.map(|&(m, _)| m)];
            path.into_iter().flatten().map(|n| n as u32).collect()
        };
        let tiles = tiles(&self.middle, chart);
        tiles.iter().find(|(_, t)| t.contains(at.x, at.y)).map(inside)
    }

    /// The picture whose name is under the pointer.
    fn on_switch<A: App>(&self, cx: &Cx<'_, A, UsageEvent>, event: &MouseEvent) -> Option<usize> {
        let rect = cx.ui.rect();
        let switch = switch_at(Size::new(rect.w, rect.h), self.pictures);
        let (x, y) = (event.x - rect.x, event.y - rect.y);
        if y != switch.y {
            return None;
        }
        Strip::at(names(self.pictures), x - switch.x)
    }

    /// The levels taken by a pointer on their choice, 0 for all.
    fn on_levels<A: App>(&self, cx: &Cx<'_, A, UsageEvent>, event: &MouseEvent) -> Option<u32> {
        let rect = cx.ui.rect();
        if self.look != Look::Graph || event.y - rect.y != 1 {
            return None;
        }
        let options = levels(self.depth);
        let x = rect.w - Strip::width(&options) - 1;
        let at = Strip::at(&options, event.x - rect.x - x)?;
        Some(options[at].parse().unwrap_or(0))
    }

    fn pointer<'a, A: App>(
        &self,
        cx: &Cx<'a, A, UsageEvent>,
        event: &MouseEvent,
    ) -> Option<Vec<u32>> {
        let rect = cx.ui.rect();
        let Places { chart, cell, .. } = self.places;
        let pixel = (event.px >= 0 && cell.w > 0).then(|| {
            let x = event.px - (rect.x + chart.x) * cell.w;
            let y = event.py - (rect.y + chart.y) * cell.h;
            (f64::from(x) + 0.5, f64::from(y) + 0.5)
        });
        self.hit(Point::new(event.x - rect.x, event.y - rect.y), pixel)
    }

    fn places(&self, size: Size, cell: Size, pictures: bool, web: bool) -> Places {
        let body = Rect::new(2, 2, size.w - 4, size.h - 4);
        // an odd number of rows puts the rings' centre half way down a row, so that the
        // middle's lines, the large one two rows high, are whole rows
        let high = if pictures { body.h - (body.h + 1) % 2 } else { body.h };
        let wide = if pictures {
            // as wide as it is tall, in pixels
            (high * cell.h / cell.w.max(1)).min(body.w * 55 / 100)
        } else {
            body.w * 55 / 100
        };
        // the graph has no shape of its own to keep
        let (high, wide) = if web { (body.h, body.w * 62 / 100) } else { (high, wide) };
        let chart = if body.w >= 60 {
            Rect::new(body.x, body.y, wide, high)
        } else {
            Rect::new(body.x, body.y, 0, 0)
        };
        let left = if chart.w > 0 { chart.w + 3 } else { 0 };
        let list = Rect::new(body.x + left, body.y, body.w - left, body.h);
        let rows = list.h.max(1) as usize;
        let mut first = self.places.first.min(self.rows.len().saturating_sub(rows));
        if self.follow {
            let chosen = self.row().unwrap_or(0);
            first = first.min(chosen).max((chosen + 1).saturating_sub(rows));
        }
        Places { chart, list, first, cell }
    }
}

impl UsageView {
    /// What the mouse does over the graph. False for what the rest of the view takes: the
    /// list, the switch and a right click, once it knows what is pointed at.
    fn graph_mouse<A: App>(&mut self, cx: &mut Cx<'_, A, UsageEvent>, event: &MouseEvent) -> bool {
        let chart = self.places.chart;
        let rect = cx.ui.rect();
        let inside = chart.contains(event.x - rect.x, event.y - rect.y);
        if !inside && !self.graph.is_pressed() {
            return false;
        }
        let units = cx.ui.units_at(event);
        let at = [units[0] - chart.x as f32 * 2.0, units[1] - chart.y as f32 * self.graph.row()];
        let under = self.graph.at(at).map(|n| self.graph.dots[n as usize].path.clone());
        match event.kind {
            MouseKind::Motion if self.graph.drag(cx, at) => {}
            MouseKind::Motion => {
                self.rest.by = By::Pointer;
                cx.ui.repaint();
                if under != self.pointed || self.over_switch.take().is_some() {
                    self.pointed = under;
                    cx.ui.repaint();
                }
            }
            MouseKind::WheelUp | MouseKind::WheelDown => {
                let opened = self.graph.zoom(cx, event.kind == MouseKind::WheelUp, at);
                self.open_more(opened);
                cx.ui.repaint();
            }
            MouseKind::Press if event.button == 0 => self.graph.press(at),
            MouseKind::Press if event.button == 2 => {
                let one = |p: &Vec<u32>| self.middle.get(p).is_some_and(|x| x.smaller == 0);
                let Some(path) = under.filter(|p| !p.is_empty() && one(p)) else {
                    cx.ui.emit(UsageEvent::Levels(Point::new(event.x, event.y)));
                    return true;
                };
                let keys = self.keys(&path);
                cx.ui.emit(UsageEvent::Menu(keys, Point::new(event.x, event.y)));
            }
            MouseKind::Release => {
                if let Some(dot) = self.graph.release().filter(|_| !event.is_lost_release()) {
                    self.clicked_dot(cx, dot);
                }
                cx.ui.repaint();
            }
            _ => return false,
        }
        true
    }

    /// A click on a dot: into a folder or out of the middle one, a file is chosen, a gathered
    /// one gives more of itself or else what holds it is gone into.
    fn clicked_dot<A: App>(&mut self, cx: &mut Cx<'_, A, UsageEvent>, dot: u32) {
        let of = &self.graph.dots[dot as usize];
        let (mut path, shape) = (of.path.clone(), of.shape);
        let done = match shape {
            Shape::Folder if path.is_empty() => self.leave(),
            Shape::Folder => self.enter(&path),
            Shape::File => {
                self.chosen = Some(path);
                None
            }
            Shape::Rest => {
                let opened = self.graph.open(dot);
                self.open_more(opened);
                path.pop();
                match () {
                    () if opened => None,
                    () if !path.is_empty() => self.enter(&path),
                    () => {
                        if self.rows.last() == Some(&MORE) {
                            self.unfold();
                        }
                        None
                    }
                }
            }
        };
        if let Some(done) = done {
            self.pointed = None;
            cx.ui.emit(done);
        }
    }
}

struct About {
    name: String,
    size: u64,
    files: u64,
    folders: u64,
    note: Option<&'static str>,
}

/// Lighter and richer, the hue kept.
fn fuller(colour: Color, more: f32) -> Color {
    let channels = [colour.r(), colour.g(), colour.b()].map(f32::from);
    let grey = channels.iter().sum::<f32>() / 3.0;
    let [r, g, b] = channels.map(|c| grey + (c - grey) * (1.0 + 2.5 * more) + 255.0 * more * 0.6);
    Color::rgb(r.clamp(0.0, 255.0) as u8, g.clamp(0.0, 255.0) as u8, b.clamp(0.0, 255.0) as u8)
}

fn share_text(share: f64) -> String {
    if share > 0.0 && share < TINY {
        "<0.1 %".to_owned()
    } else {
        format!("{:.1} %", share * 100.0)
    }
}

fn files_text(files: u64) -> String {
    format!("{} {}", count_text(files), if files == 1 { "file" } else { "files" })
}

/// The files, and the folders when there are any.
fn holds_text(about: &About) -> String {
    let files = files_text(about.files);
    match about.folders {
        0 => files,
        1 => format!("{files} · 1 folder"),
        n => format!("{files} · {} folders", count_text(n)),
    }
}

/// Puts the pieces of `new` where `old` had them; what it did not have comes after.
fn keep_order(new: &mut Piece, old: &Piece) {
    let was: HashMap<u64, usize> = old.below.iter().enumerate().map(|(n, p)| (p.key, n)).collect();
    // the gathered ones stay last
    new.below.sort_by_key(|p| (p.smaller > 0, was.get(&p.key).copied().unwrap_or(usize::MAX)));
    for below in &mut new.below {
        if let Some(&n) = was.get(&below.key) {
            keep_order(below, &old.below[n]);
        }
    }
}

/// The blocks of what lies in `middle`, each with the room it has.
fn tiles(middle: &Piece, chart: Rect) -> Vec<(usize, Rect)> {
    let sizes: Vec<u64> = middle.below.iter().map(|p| p.size).collect();
    let tiles = squarify(&sizes, chart).into_iter().enumerate();
    // a column of the ground between two tiles
    tiles
        .map(|(n, t)| (n, Rect::new(t.x, t.y, t.w - 1, t.h)))
        .filter(|(_, t)| t.w > 0 && t.h > 0)
        .collect()
}

/// The blocks within the block of `piece`, under its name and size.
fn inner(piece: &Piece, tile: Rect) -> Vec<(usize, Rect)> {
    let inside = Rect::new(tile.x + 1, tile.y + 3, tile.w - 1, tile.h - 3);
    if inside.w >= 10 && inside.h >= 3 { tiles(piece, inside) } else { Vec::new() }
}

/// The columns of a count such as "1 234", the least the middle's five lines are shown with.
const COUNT: i32 = 5;

/// One level more or fewer; past the deepest lies all of them.
fn stepped(depth: u32, more: bool) -> u32 {
    match (depth, more) {
        (0, true) => 0,
        (0, false) => 4,
        (d, true) if d >= DEEPEST => 0,
        (d, true) => d + 1,
        (d, false) => (d - 1).max(1),
    }
}

/// How a number of levels is written in their choice.
fn level_name(depth: u32) -> String {
    match depth {
        0 => "all".to_owned(),
        depth => depth.to_string(),
    }
}

/// The numbers of levels to choose from, one past the one taken, and all.
fn levels(depth: u32) -> Vec<String> {
    let numbers = (depth + 1).clamp(4, DEEPEST);
    let mut levels: Vec<String> = (1..=numbers).map(level_name).collect();
    if depth > numbers {
        levels.push(level_name(depth));
    }
    levels.push(level_name(0));
    levels
}

/// Whether `piece` and what lies in it are more than `most`.
fn more_than(piece: &Piece, most: usize) -> bool {
    fn count(piece: &Piece, left: &mut usize) -> bool {
        match left.checked_sub(piece.below.len()) {
            Some(rest) => *left = rest,
            None => return true,
        }
        piece.below.iter().any(|below| count(below, left))
    }
    count(piece, &mut { most })
}

/// The choice of picture in the title row.
fn names(pictures: bool) -> &'static [&'static str] {
    if pictures { &["rings", "blocks", "graph"] } else { &["blocks", "graph"] }
}

fn switch_at(size: Size, pictures: bool) -> Rect {
    let wide = Strip::width(names(pictures));
    Rect::new(size.w - wide - 1, 0, wide, 1)
}

/// One of the middle's lines, centred on the circle to less than a cell; `row` counts from
/// the middle. Answers the cells it is in.
fn label(
    canvas: &mut Canvas<'_>,
    chart: Rect,
    row: f32,
    line: &str,
    wide: i32,
    style: TextStyle,
) -> Rect {
    let mut used = 0;
    let line: String = line
        .chars()
        .take_while(|&c| {
            used += width::of(c);
            used <= wide
        })
        .collect();
    let middle = |from: i32, length: i32| from as f32 + length as f32 / 2.0;
    let at = [middle(chart.x, chart.w), middle(chart.y, chart.h) + row];
    canvas.free_text(at, &line, style, Anchor::Middle)
}

/// The way down `tree` along `keys`, as far as they are still there.
fn find(tree: &Piece, keys: &[u64]) -> Vec<u32> {
    let mut piece = tree;
    let mut path = Vec::new();
    for &key in keys {
        let Some(n) = piece.below.iter().position(|p| p.key == key) else { break };
        path.push(n as u32);
        piece = &piece.below[n];
    }
    path
}

fn columns(text: &str) -> i32 {
    text.chars().map(width::of).sum()
}

/// The hue a name asks for: the same in every run.
fn own_hue(name: &str) -> usize {
    let mix = |hash: u64, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    (name.bytes().fold(0xcbf2_9ce4_8422_2325, mix) % HUES as u64) as usize
}

/// The colour of the middle's piece `n`: each of the largest its own, the rest all `other`.
fn hue(hues: &[Color], n: usize, other: Color) -> Color {
    hues.get(n).copied().unwrap_or(other)
}

/// The hues the largest pieces of the middle take.
fn palette(theme: &qxtui::core::theme::Theme) -> Vec<Color> {
    use TokenKind as K;
    let mut hues = Vec::new();
    for kind in [K::Function, K::Keyword, K::Number, K::Type, K::String, K::Property] {
        let hue = theme.syntax_color(kind).to_rgb();
        if !hues.contains(&hue) && hue != theme.text.to_rgb() {
            hues.push(hue);
        }
    }
    if hues.is_empty() {
        hues.push(theme.accent.to_rgb());
    }
    hues
}

fn ground(panel: Color) -> Color {
    if panel.is_default() { Color::rgb(18, 18, 18) } else { panel.to_rgb() }
}

pub(super) fn size_text(bytes: u64) -> String {
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 999.5 && unit < 5 {
        size /= 1000.0;
        unit += 1;
    }
    let digits = usize::from(unit > 0 && size < 9.95);
    format!("{size:.digits$} {}", ["B", "kB", "MB", "GB", "TB", "PB"][unit])
}

pub(super) fn count_text(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// `share` of `columns` cells as blocks, to an eighth of a cell.
fn bar(share: f64, columns: i32) -> String {
    let eighths = (share * f64::from(columns) * 8.0).round().max(1.0) as usize;
    let mut bar = "█".repeat(eighths / 8);
    if !eighths.is_multiple_of(8) {
        bar.push(['▏', '▎', '▍', '▌', '▋', '▊', '▉'][eighths % 8 - 1]);
    }
    bar
}

impl<A: App> Widget<A> for UsageView {
    type Event = UsageEvent;

    fn flags(&self) -> Flags {
        Flags {
            focusable: true,
            takes_right_button: true,
            captures_mouse: true,
            ..Flags::default()
        }
    }

    fn watch(&self, cx: &View<'_, A>) -> u64 {
        let graphics = cx.graphics();
        let colors = u64::from(graphics.colors == Colors::Full);
        colors | (graphics.cell.w as u64) << 1 | (graphics.cell.h as u64) << 20
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, UsageEvent>) {
        let full = cx.ui.pictures_can().colors == Colors::Full;
        let cell = cx.ui.cell_pixels();
        // an overlay says nothing of closing, and closing it paints what was under it
        if self.held_for.is_some_and(|over| !cx.ui.is_open(over)) {
            (self.held, self.held_for) = (None, None);
        }
        let rect = cx.ui.rect();
        self.pictures = full && cell.w > 0 && cell.h > 0;
        let rings = self.shown_look() == Look::Rings;
        let web = self.look == Look::Graph;
        self.places = self.places(Size::new(rect.w, rect.h), cell, rings, web);
        self.follow = false;
        let chart = self.places.chart;
        if web {
            self.sync_graph();
            if self.work() && !std::mem::replace(&mut self.waiting, true) {
                let along =
                    Transition { duration: Duration::from_millis(100), ..Transition::default() };
                cx.ui.animate(WAIT, 0.0, 1.0, along);
            }
            let pointed = self.under().and_then(|path| self.graph.dot_of(&path));
            self.graph.prepare(&mut cx.ui, pointed);
        }
        self.watch_rest(cx);
        if !rings || chart.w <= 0 || chart.h <= 0 {
            self.rings = None;
            return;
        }
        let theme = cx.ui.theme();
        let (hues, ground, dull) = (palette(theme), ground(theme.panel_bg), theme.dim.to_rgb());
        let strong = theme.title.to_rgb();
        let colours = Colours { hues, ground, dull };
        let dial = Dial::fit(chart.w * cell.w, chart.h * cell.h);
        let lit = self.lit();
        // the size of what is pointed at, in figures of its own
        let about = self.under().filter(|p| !p.is_empty()).and_then(|p| self.about(&p));
        let ink = [strong.r(), strong.g(), strong.b()];
        let of = about.map(|a| (size_text(a.size), dial, cell, ink));
        if self.large.as_ref().map(|l| &l.of) != of.as_ref() {
            self.large = of.and_then(|of| {
                let centre = (f64::from(dial.width) / 2.0, f64::from(dial.height) / 2.0);
                let large = middle::large(&of.0, ink, centre, cell, dial.open())?;
                let still = Still::pixels(large.size, Format::Rgba, large.pixels);
                Some(Large { of, area: large.area, picture: cx.ui.picture(still) })
            });
        }
        let way = self.wanted.take();
        let of = (self.version, lit.clone(), dial, colours.clone());
        if way.is_none() && self.rings.as_ref().is_some_and(|r| r.of == of) {
            return;
        }
        let shown = self.slices(&colours, &lit);
        let Some(mut rings) = self.rings.take() else {
            let (video, frames) = cx.ui.video(Size::new(dial.width, dial.height), Format::Bgra);
            let painter = Painter::start(frames, shown.clone(), dial);
            self.rings = Some(Rings { video, painter, shown, of });
            return;
        };
        let change = match way {
            Some(way) => Change::Zoom(way),
            None => Change::Over(if rings.of.0 != of.0 { GROW } else { LIGHT }),
        };
        rings.painter.show(shown.clone(), dial, change);
        (rings.shown, rings.of) = (shown, of);
        self.rings = Some(rings);
    }

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        // braille takes another cut of the graph, which only a paint knows of
        if self.look == Look::Graph {
            self.graph.set_coarse(!canvas.has_shapes());
            self.graph.measure(canvas, self.places.chart);
            self.sync_graph();
        }
        let theme = canvas.theme();
        let (text, dim, title, panel) = (theme.text, theme.dim, theme.title, theme.panel_bg);
        let dull = dim.to_rgb();
        let hues = palette(theme);
        let ground = ground(panel);
        let plain = |fg| TextStyle { fg, bg: panel, bold: false };
        let strong = |fg| TextStyle { fg, bg: panel, bold: true };
        canvas.fill(panel);
        let size = canvas.size();
        let Places { chart, list, first, .. } = self.places;
        let middle = &self.middle;
        let total = middle.size.max(1) as f64;

        let mut way = self.root.clone();
        for (_, name) in &self.way {
            way.push_str(" › ");
            way.push_str(name);
        }
        canvas.text(2, 0, &way, strong(title));
        let mut sum = format!("{}  ·  {}", size_text(middle.size), files_text(middle.files));
        if self.left > 0 {
            sum = format!("counting, {} folders to go  ·  {sum}", count_text(self.left.into()));
        }
        let offered = Look::offered(self.pictures);
        let switch = switch_at(size, self.pictures);
        let strip = Strip {
            options: names(self.pictures),
            current: offered.iter().position(|&l| l == self.shown_look()).unwrap_or(0),
            pointer: self.over_switch,
            pressed: false,
            focused: false,
            disabled: false,
            under: panel,
        };
        strip.paint(canvas, (switch.x, 0), |_, _| {});
        if self.look == Look::Graph {
            let options = levels(self.depth);
            let wide = Strip::width(&options);
            let x = size.w - wide - 1;
            let strip = Strip {
                current: options.iter().position(|o| *o == level_name(self.depth)).unwrap_or(0),
                options: &options,
                pointer: self.over_switch,
                pressed: false,
                focused: false,
                disabled: false,
                under: panel,
            };
            strip.paint(canvas, (x, 1), |_, _| {});
            canvas.text_right(1, "levels", plain(dim), size.w - x + 1);
        }
        let right = size.w - switch.x + 2;
        canvas.text_right(0, &sum, plain(dim), right);

        let under = self.under();
        let pointed_top = under.as_ref().and_then(|p| p.first()).copied();
        let lit = self.lit();
        let about = self.about(&lit);
        let web = self.look == Look::Graph;
        if web {
            let inks = self.inks(canvas.theme());
            let lit = self.graph.dot_of(&lit);
            self.graph.paint(canvas, chart, &inks, lit);
            if !self.placed() {
                let word = match self.depth {
                    0 => format!("placing {}…", files_text(self.middle.files)),
                    _ => "placing…".to_owned(),
                };
                let x = chart.x + (chart.w - word.chars().count() as i32) / 2;
                canvas.text(x, chart.y + chart.h / 2, &word, plain(dim));
            }
        }
        match &self.rings {
            _ if web => {}
            Some(rings) if chart.w > 0 => {
                let dial = rings.dial();
                let cell = self.places.cell;
                let told = about.as_ref().filter(|_| under.is_some());
                let room = |row| middle::room(dial.open(), cell, row);
                // five lines where the lowest has room for a count, else two as at rest
                let all = told.filter(|_| room(middle::FILES + middle::SETTLE) >= COUNT);
                let large = self.large.as_ref().filter(|_| all.is_some());
                let mut lines = Vec::new();
                match all {
                    Some(a) => {
                        let name = fitted(&a.name, room(middle::NAME));
                        lines.push((middle::NAME, name, strong(title)));
                        if large.is_none() {
                            lines.push((middle::NAME + 1.0, size_text(a.size), strong(text)));
                        }
                        let share = share_text(a.size as f64 / total);
                        lines.push((middle::SHARE, share, plain(text)));
                        let row = middle::FILES + middle::SETTLE;
                        // a long count stays whole without its word, and is never cut
                        let files = [files_text(a.files), count_text(a.files)];
                        let files = files.into_iter().find(|f| columns(f) <= room(row));
                        lines.extend(files.map(|files| (row, files, plain(dim))));
                    }
                    None => {
                        let (name, bytes) =
                            told.map_or((&middle.name, middle.size), |a| (&a.name, a.size));
                        let bytes = size_text(bytes);
                        let fits = |row| {
                            let cells = middle::cells(chart, row, columns(&bytes));
                            middle::holds(dial.open(), cell, chart, cells)
                        };
                        if fits(middle::SETTLE) {
                            lines.push((-1.0, fitted(name, room(-1.0)), plain(dim)));
                            lines.push((middle::SETTLE, bytes, strong(text)));
                        } else if fits(middle::ALONE) {
                            lines.push((middle::ALONE, bytes, strong(text)));
                        }
                    }
                }
                // the picture is left out under each line, and under nothing more
                let mut holes: Vec<Rect> = lines
                    .iter()
                    .map(|(row, words, _)| middle::cells(chart, *row, columns(words)))
                    .collect();
                let figures = large.map(|large| {
                    let area = large.area;
                    Rect::new(chart.x + area.x, chart.y + area.y, area.w, area.h)
                });
                holes.extend(figures);
                for clip in around(chart, &holes) {
                    canvas.picture(chart, rings.video.id(), clip, panel);
                }
                if let (Some(large), Some(area)) = (large, figures) {
                    canvas.picture(area, large.picture.id(), area, panel);
                }
                for (row, words, style) in &lines {
                    label(canvas, chart, *row as f32, words, columns(words), *style);
                }
            }
            _ => {
                let white = Color::rgb(255, 255, 255);
                for (n, tile) in tiles(middle, chart) {
                    let piece = &middle.below[n];
                    let here = lit.first() == Some(&(n as u32));
                    let slot = self.slots.get(&piece.key).copied();
                    let hue = slot.map_or(dull, |slot| hue(&hues, slot, dull));
                    let fill = match () {
                        () if here && lit.len() == 1 => fuller(hue, 0.22),
                        () if !here && !lit.is_empty() => hue.mix(ground, 0.38),
                        () => hue,
                    };
                    canvas.fill_rect(tile, fill);
                    let ink = canvas.ink_on(fill);
                    let on = |bold| TextStyle { fg: ink, bg: fill, bold };
                    if tile.w >= 4 {
                        canvas.text_fit(tile.x + 1, tile.y, tile.w - 2, &piece.name, on(true));
                    }
                    if tile.h >= 2 && tile.w >= 8 {
                        canvas.text_fit(
                            tile.x + 1,
                            tile.y + 1,
                            tile.w - 2,
                            &size_text(piece.size),
                            on(false),
                        );
                    }
                    for (m, small) in inner(piece, tile) {
                        let pointed = here && lit.get(1) == Some(&(m as u32));
                        let shade = fill.mix(ground, if m % 2 == 0 { 0.35 } else { 0.55 });
                        let shade = match () {
                            () if pointed => fuller(hue, 0.22).mix(white, 0.1),
                            () => shade,
                        };
                        canvas.fill_rect(small, shade);
                        if small.w >= 6 {
                            let style =
                                TextStyle { fg: canvas.ink_on(shade), bg: shade, bold: false };
                            canvas.text_fit(
                                small.x + 1,
                                small.y,
                                small.w - 2,
                                &piece.below[m].name,
                                style,
                            );
                        }
                    }
                }
            }
        }

        // name, bar, size, share
        // the largest has the whole bar; the shares are written beside it
        let largest = middle.below.iter().map(|p| p.size).max().unwrap_or(1).max(1) as f64;
        let shown = || self.rows.iter().skip(first).take(list.h.max(0) as usize);
        let piece = |n: u32| middle.below.get(n as usize);
        // a name that would be cut takes the bar's room, and then the share's
        let longest = shown().filter_map(|&n| piece(n)).map(|p| columns(&p.name) + 1).max();
        let shares = longest.unwrap_or(0) <= list.w - 3 - 16;
        let tail = if shares { 9 + 7 } else { 9 };
        let bar_wide = (list.w - 3 - tail - longest.unwrap_or(0)).min(14);
        let bar_wide = if bar_wide < 4 { 0 } else { bar_wide };
        let name_wide = list.w - 2 - tail - bar_wide - 1;
        for (row, &n) in shown().enumerate() {
            let y = list.y + row as i32;
            let top = self.row().and_then(|row| self.rows.get(row));
            let here = top == Some(&n) || pointed_top == Some(n);
            let back = if here { ground.mix(Color::rgb(255, 255, 255), 0.12) } else { panel };
            let on = |fg, bold| TextStyle { fg, bg: back, bold };
            if here {
                canvas.fill_rect(Rect::new(list.x, y, list.w, 1), back);
            }
            let (name, size, hue) = match piece(n) {
                Some(p) => {
                    let slot = self.slots.get(&p.key).copied();
                    let hue = slot.map_or(dull, |slot| hue(&hues, slot, dull));
                    let name = if p.folder { format!("{}/", p.name) } else { p.name.clone() };
                    (name, p.size, hue)
                }
                None => {
                    let (count, size, _) = self.folded();
                    let more = format!("{} more", count_text(count as u64));
                    let said = format!("{more}, each under 0.1 %");
                    // whole or not at all, never cut
                    let fits = columns(&said) <= name_wide + bar_wide;
                    (if fits { said } else { more }, size, dull)
                }
            };
            canvas.text(list.x, y, "▌", on(hue, false));
            // the fold's row has no bar, so its words may have that room
            let wide = name_wide + if piece(n).is_none() { bar_wide } else { 0 };
            canvas.text_fit(list.x + 2, y, wide, &name, on(text, here));
            let mut x = list.x + 2 + name_wide + 1;
            if bar_wide > 0 && piece(n).is_some() {
                canvas.text(x, y, &bar(size as f64 / largest, bar_wide - 1), on(hue, false));
            }
            x += bar_wide;
            canvas.text(x, y, &format!("{:>8}", size_text(size)), on(text, false));
            if shares {
                let share = format!("{:>7}", share_text(size as f64 / total));
                canvas.text(x + 9, y, &share, on(dim, false));
            }
        }

        if middle.below.is_empty() {
            let why = match middle.note {
                Some(note) => note,
                None if self.left > 0 => "counting",
                None => "nothing here",
            };
            canvas.text_fit(list.x, list.y, list.w, why, plain(dim));
        }
        let mut used = 0;
        if let Some(a) = &about {
            let mut name = a.name.clone();
            if web && let Some(piece) = self.middle.get(&lit).filter(|p| p.smaller == 0) {
                if piece.folder {
                    name.push('/');
                } else {
                    let kind = Category::of(Entry::File, piece.name.as_ref()).word();
                    name = format!("{name}  ·  {kind}");
                }
            }
            let mut line = format!(
                "{}  ·  {}  ·  {}  ·  {}",
                name,
                size_text(a.size),
                share_text(a.size as f64 / total),
                files_text(a.files),
            );
            if let Some(note) = a.note {
                line.push_str("  ·  ");
                line.push_str(note);
            }
            used = columns(&line) + 2;
            canvas.text_fit(2, size.h - 1, size.w - 4, &line, plain(text));
        }
        // without pictures the details have a place of their own, off the blocks
        let under = list.y + (self.rows.len() as i32).min(list.h) + 1;
        let room = list.y + list.h - under;
        if self.rings.is_none()
            && room >= 4
            && let Some(a) = &about
        {
            let share = a.size as f64 / total;
            canvas.text_fit(list.x, under, list.w, &a.name, strong(title));
            let size = format!("{}  ·  {}", size_text(a.size), share_text(share));
            canvas.text_fit(list.x, under + 1, list.w, &size, plain(text));
            canvas.text_fit(list.x, under + 2, list.w, &holds_text(a), plain(text));
            canvas.text_fit(list.x, under + 3, list.w, &self.path_text(&lit), plain(dim));
        }
        let keys = if self.pictures {
            "Enter in · Backspace out · t rings, blocks or graph"
        } else {
            "Enter in · Backspace out · t blocks or graph"
        };
        // the keys give way to what is said about a piece
        if used + columns(keys) <= size.w - 4 {
            canvas.text_right(size.h - 1, keys, plain(dim), 2);
        }
    }

    fn key(&mut self, cx: &mut Cx<'_, A, UsageEvent>, key: &KeyEvent) -> bool {
        // whatever it is for, what the card was of is left
        self.let_go(cx);
        // those are the app's
        if key.ctrl || key.alt {
            return false;
        }
        let page = self.places.list.h.max(1) as isize;
        let done = match key.key {
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Home | Key::End => {
                self.step(match key.key {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::PageUp => -page,
                    Key::PageDown => page,
                    Key::Home => isize::MIN,
                    _ => isize::MAX,
                });
                None
            }
            // outwards ring by ring; past the last one, into the folder
            Key::Right if self.chosen.is_none() => {
                self.step(0);
                None
            }
            Key::Right if self.outwards() => None,
            Key::Right | Key::Enter => {
                let path = self.chosen.clone().unwrap_or_else(|| vec![0]);
                self.enter(&path)
            }
            Key::Left if self.chosen.as_ref().is_some_and(|p| p.len() > 1) => {
                self.chosen.as_mut().and_then(Vec::pop);
                None
            }
            // at the top the app has somewhere to go out to
            Key::Left | Key::Backspace if self.way.is_empty() => return false,
            Key::Left | Key::Backspace => self.leave(),
            Key::Char if key.ch == 't' => {
                self.switch();
                Some(UsageEvent::Chosen)
            }
            Key::Char if self.look == Look::Graph && matches!(key.ch, '[' | ']') => {
                let depth = stepped(self.depth, key.ch == ']');
                self.set_depth(depth);
                Some(UsageEvent::Chosen)
            }
            Key::Char if self.look == Look::Graph && matches!(key.ch, '+' | '=' | '-') => {
                let opened = self.graph.zoom_middle(cx, key.ch != '-');
                self.open_more(opened);
                return true;
            }
            Key::Char if self.look == Look::Graph && key.ch == '0' => {
                self.graph.see_all(cx);
                return true;
            }
            _ => return false,
        };
        if let Some(event) = done {
            cx.ui.emit(event);
        }
        (self.pointed, self.follow) = (None, true);
        self.rest.by = By::Keys;
        true
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, UsageEvent>, event: &MouseEvent) -> bool {
        if event.kind != MouseKind::Motion {
            self.let_go(cx);
        }
        if self.look == Look::Graph && self.graph_mouse(cx, event) {
            return true;
        }
        let pointed = self.pointer(cx, event);
        match event.kind {
            MouseKind::Motion => {
                let rect = cx.ui.rect();
                let on = self.on_switch(cx, event).is_some() || self.on_levels(cx, event).is_some();
                let over = on.then(|| (event.x - rect.x, event.y - rect.y));
                if over != self.over_switch {
                    self.over_switch = over;
                    cx.ui.repaint();
                }
                if pointed != self.pointed {
                    self.pointed = pointed;
                    cx.ui.repaint();
                }
            }
            MouseKind::WheelUp | MouseKind::WheelDown => {
                let rows = self.places.list.h.max(1) as usize;
                let last = self.rows.len().saturating_sub(rows);
                self.places.first = match event.kind {
                    MouseKind::WheelUp => self.places.first.saturating_sub(3),
                    _ => (self.places.first + 3).min(last),
                };
                // the pointer is over another row now
                self.pointed = self.pointer(cx, event);
                cx.ui.repaint();
            }
            MouseKind::Press if event.button == 0 && self.on_switch(cx, event).is_some() => {
                let offered = Look::offered(self.pictures);
                let taken = self.on_switch(cx, event).and_then(|n| offered.get(n));
                if let Some(&look) = taken.filter(|&&look| look != self.shown_look()) {
                    self.set_look(look);
                    cx.ui.emit(UsageEvent::Chosen);
                    cx.ui.repaint();
                }
            }
            MouseKind::Press if event.button == 0 && self.on_levels(cx, event).is_some() => {
                if let Some(depth) = self.on_levels(cx, event).filter(|&d| d != self.depth) {
                    self.set_depth(depth);
                    cx.ui.emit(UsageEvent::Chosen);
                    cx.ui.repaint();
                }
            }
            MouseKind::Press if event.button == 0 => {
                let done = match pointed {
                    Some(path) if path.is_empty() => self.leave(),
                    // the smaller ones are listed in the folder they are in
                    Some(mut path) if matches!(path.last(), Some(&(GATHERED | MORE))) => {
                        path.pop();
                        match path.is_empty() {
                            true if self.rows.last() == Some(&MORE) => self.unfold(),
                            true => {}
                            false => return self.clicked(cx, &path),
                        }
                        cx.ui.repaint();
                        None
                    }
                    // a click on a file chooses it; only Enter opens one
                    Some(path) if self.middle.get(&path).is_some_and(|p| !p.folder) => {
                        self.chosen = Some(path);
                        cx.ui.repaint();
                        None
                    }
                    Some(path) => return self.clicked(cx, &path),
                    None => return false,
                };
                if let Some(done) = done {
                    cx.ui.emit(done);
                }
            }
            MouseKind::Press if event.button == 2 => {
                let piece = |p: &Vec<u32>| self.middle.get(p).is_some_and(|x| x.smaller == 0);
                let Some(path) = pointed.as_ref().filter(|p| !p.is_empty() && piece(p)) else {
                    let rect = cx.ui.rect();
                    let chart = self.places.chart;
                    if self.look == Look::Graph
                        && chart.contains(event.x - rect.x, event.y - rect.y)
                    {
                        cx.ui.emit(UsageEvent::Levels(Point::new(event.x, event.y)));
                        return true;
                    }
                    return false;
                };
                let keys = self.keys(path);
                cx.ui.emit(UsageEvent::Menu(keys, Point::new(event.x, event.y)));
            }
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Cx<'_, A, UsageEvent>, key: u32, _cycle: i64) {
        if key == rest::DUE {
            self.rest_due(cx);
        }
    }

    fn animate(&mut self, cx: &mut Cx<'_, A, UsageEvent>, key: u32, value: f32) {
        if key == WAIT {
            if value >= 1.0 {
                self.waiting = false;
                cx.ui.repaint();
            }
            return;
        }
        self.graph.animate(key, value);
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, A, UsageEvent>, _to: qxtui::core::WidgetId) {
        if self.rest.by == By::Pointer {
            self.rest.by = By::Nothing;
            self.drop_rest(cx);
        }
        if self.pointed.take().is_some() | self.over_switch.take().is_some() {
            cx.ui.repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::testing::{Keeper, number, pictured};
    use qxtui::terminal::HeadlessTerminal;
    use std::sync::atomic::Ordering;

    struct Nothing;

    impl App for Nothing {
        type Msg = ();

        fn update(&mut self, _ui: &mut qxtui::core::Ui<Self>, _msg: ()) {}
    }

    struct Labels {
        chart: Rect,
        name: &'static str,
        cells: Rect,
    }

    impl Widget<Nothing> for Labels {
        type Event = ();

        fn paint(&mut self, _cx: &View<'_, Nothing>, canvas: &mut Canvas<'_>) {
            self.cells = label(canvas, self.chart, -1.0, self.name, 12, TextStyle::default());
        }
    }

    #[test]
    fn the_middles_name_is_never_more_than_half_a_cell_off_the_circle() {
        for chart in [Rect::new(2, 2, 40, 20), Rect::new(2, 2, 41, 21)] {
            for (name, columns) in [("home", 4), ("Games", 5), ("写真", 4), ("写真a", 5)] {
                let mut ui = qxtui::core::Ui::new(60, 30);
                let id = ui.root(Labels { chart, name, cells: Rect::default() });
                ui.frame(&mut Nothing, &mut Vec::new());
                let cells = ui.get(id).map_or(Rect::default(), |w| w.cells);
                assert_eq!(cells.w, columns, "{name}");
                let off = |at: i32, len: i32, of: i32, within: i32| {
                    (f64::from(at) + f64::from(len) / 2.0 - f64::from(of) - f64::from(within) / 2.0)
                        .abs()
                };
                assert!(off(cells.x, cells.w, chart.x, chart.w) <= 0.5, "{name} {chart:?}");
                // two lines, the upper one a row above the middle
                assert!(off(cells.y, 2, chart.y, chart.h) <= 0.5, "{name} {chart:?}");
            }
        }
    }

    /// The picture's cells are left out for the text, so a ring that reaches into one of those
    /// has a corner cut out of it.
    #[test]
    fn nothing_the_middle_tells_cuts_a_corner_out_of_the_rings() {
        let file = |name: &str, size, files| Piece { files, ..Piece::file(name, size) };
        let tree = Piece::folder(
            "写真 of the summer",
            vec![
                file("holiday", 1_023_000_000, 692),
                file("a rather long name", 196_000_000, 1_234_567),
                file("b", 17, 1),
            ],
        );
        let start = Size::new(100, 30);
        let terminal = HeadlessTerminal::new(start).unwrap();
        let (handle, mut keeper) = (terminal.handle(), Keeper::new(terminal.handle()));
        let mut ui = qxtui::core::Ui::new(start.w, start.h);
        ui.connect(terminal).unwrap();
        let id = ui.root(UsageView::of(tree));
        let mut told = HashSet::new();
        for (w, h) in [(12, 24), (8, 16), (9, 19), (11, 23), (10, 20)] {
            handle.input(format!("\x1b[6;{h};{w}t").as_bytes());
            let begun = std::time::Instant::now();
            while !ui.get(id).is_some_and(|v| v.pictures && v.places.cell == Size::new(w, h)) {
                assert!(begun.elapsed().as_secs() < 20, "it never said what it can");
                std::thread::sleep(std::time::Duration::from_millis(1));
                ui.get_mut(id);
                ui.turn(&mut Nothing);
                ui.drain();
                keeper.hear();
            }
            for (columns, rows) in (12..58).step_by(2).flat_map(|rows| [(100, rows), (163, rows)]) {
                ui.resize(columns, rows);
                for pointed in [None, Some(vec![]), Some(vec![0]), Some(vec![1]), Some(vec![2])] {
                    let which = format!("{w}x{h} px, {columns}x{rows} cells, {pointed:?}");
                    ui.get_mut(id).unwrap().pointed = pointed;
                    ui.turn(&mut Nothing);
                    let view = ui.get(id).unwrap();
                    let (chart, dial) = (view.places.chart, view.rings.as_ref().unwrap().dial());
                    let video = number(&view.rings.as_ref().unwrap().video);
                    let far = |at: i32, from: i32, length: i32, cell: i32| {
                        let off = f64::from(at - from) - f64::from(length) / 2.0;
                        off.abs().max((off + 1.0).abs()) * f64::from(cell)
                    };
                    for y in chart.y..chart.bottom() {
                        for x in chart.x..chart.right() {
                            let cell = ui.screen().get(x, y).unwrap();
                            if pictured(&cell) == Some(video) {
                                continue;
                            }
                            let off =
                                far(x, chart.x, chart.w, w).hypot(far(y, chart.y, chart.h, h));
                            assert!(off <= dial.open(), "{which}: {x} {y} is cut out of a ring");
                            told.insert(cell.ch());
                        }
                    }
                }
            }
        }
        // and it did tell something: names, figures, counts
        assert!("写真holiday692file1 234 567%MB".chars().all(|c| told.contains(&c)), "{told:?}");
    }

    #[test]
    fn going_in_and_out_asks_the_source_and_keeps_the_row_it_came_from() {
        let file = |n: &str, size| Piece::file(n, size);
        let inner = Piece::folder("in", vec![file("a", 5), file("b", 3)]);
        let tree = Piece::folder("r", vec![file("big", 17), inner]);
        let mut view = UsageView::of(tree);
        assert_eq!(view.enter(&[1]), Some(UsageEvent::Entered(vec![1])));
        assert_eq!(view.middle.name, "in");
        assert_eq!(view.enter(&[0]), Some(UsageEvent::Opened(vec![1, 0])));
        assert_eq!(view.leave(), Some(UsageEvent::Entered(vec![])));
        assert_eq!((view.middle.name.as_str(), view.row()), ("r", Some(1)));
        assert_eq!(view.leave(), None);
    }

    /// Pieces known by the same keys, as two sources know theirs.
    fn keyed(tree: Piece) -> (Source, Piece) {
        fn number(piece: &mut Piece, key: &mut u64) {
            for below in &mut piece.below {
                (below.key, *key) = (*key, *key + 1);
                number(below, key);
            }
        }
        let mut tree = tree;
        number(&mut tree, &mut 1);
        let held = tree.clone();
        let source = std::sync::Arc::new(move |keys: &[u64], _: Cut| {
            let mut piece = &held;
            for &key in keys {
                piece = piece.below.iter().find(|p| p.key == key)?;
            }
            Some(piece.clone())
        });
        (source, tree)
    }

    #[test]
    fn another_source_keeps_what_is_chosen_deep_down_or_chooses_nothing() {
        let file = |n: &str, size| Piece::file(n, size);
        let old = Piece::folder(
            "r",
            vec![file("big", 17), Piece::folder("in", vec![file("a", 5), file("b", 3)])],
        );
        for (inside, chosen) in [
            // the same, further down the list
            (vec![file("c", 30), file("b", 3)], Some(vec![0, 1])),
            (vec![file("c", 30)], None),
        ] {
            let new = vec![file("big", 17), Piece::folder("in", inside)];
            let mut view = UsageView::of(old.clone());
            (view.chosen, view.pointed) = (Some(vec![1, 1]), Some(vec![1, 1]));
            let (source, _) = keyed(Piece::folder("r", new));
            view.take_over(source, Vec::new(), 0, |_, _| true);
            assert_eq!((view.chosen.clone(), view.pointed.clone()), (chosen.clone(), chosen));
        }
        // names that read alike are told apart by what they stand for
        let mut view = UsageView::of(old.clone());
        view.chosen = Some(vec![0]);
        view.take_over(keyed(old).0, Vec::new(), 0, |_, _| false);
        assert_eq!(view.chosen, None);
    }

    #[test]
    fn a_graph_begun_on_the_old_source_is_not_taken_after_another_took_over() {
        let tree = Piece::folder("r", vec![Piece::file("a", 5), Piece::file("b", 3)]);
        let mut view = UsageView::of(tree.clone());
        // done, but not yet taken
        let done = Shared::new(Mutex::new(Some((tree.clone(), Graph::default()))));
        view.job = Some(Job { way: Vec::new(), depth: view.depth, done });
        view.take_over(keyed(tree).0, Vec::new(), 0, |_, _| true);
        view.work();
        assert_eq!(view.keys(&[0]), [1]);
    }

    #[test]
    fn a_folder_that_is_gone_gives_way_to_the_one_above_it() {
        let there = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let source = there.clone();
        let mut view = UsageView::new(std::sync::Arc::new(move |keys: &[u64], _: Cut| {
            let inner = Piece::folder("in", vec![Piece::file("a", 1)]);
            match keys.len() {
                0 => Some(Piece::folder("r", vec![inner])),
                _ => source.load(Ordering::Relaxed).then_some(inner),
            }
        }));
        view.enter(&[0]);
        there.store(false, Ordering::Relaxed);
        view.refresh(0);
        assert_eq!((view.middle.name.as_str(), view.way.len()), ("r", 0));
    }

    #[test]
    fn the_levels_go_up_to_all_and_back_and_the_one_taken_is_offered() {
        let up = std::iter::successors(Some(1), |&d| Some(stepped(d, true)).filter(|&d| d != 0));
        assert_eq!(up.collect::<Vec<_>>(), (1..=DEEPEST).collect::<Vec<_>>());
        assert_eq!((stepped(DEEPEST, true), stepped(0, true)), (0, 0));
        // back from everything lands on a number, and never below one level
        assert_eq!((stepped(0, false), stepped(2, false), stepped(1, false)), (4, 1, 1));
        assert_eq!(levels(2), ["1", "2", "3", "4", "all"]);
        assert_eq!(levels(4), ["1", "2", "3", "4", "5", "all"]);
        assert_eq!(levels(6), ["1", "2", "3", "4", "5", "6", "7", "all"]);
        assert_eq!(levels(12).last_chunk(), Some(&["9".into(), "12".into(), "all".into()]));
    }

    #[test]
    fn a_picture_is_more_than_so_many_dots_however_they_lie() {
        let files = |n: u64| (0..n).map(|n| Piece::file("f", n)).collect();
        let tree = Piece::folder("r", vec![Piece::folder("a", files(3)), Piece::file("b", 1)]);
        assert!(!more_than(&tree, 5));
        assert!(more_than(&tree, 4));
    }

    #[test]
    fn sizes_and_counts_read_well() {
        let sizes = [0, 999, 1000, 4_200_000, 213_400_000_000].map(size_text);
        assert_eq!(sizes, ["0 B", "999 B", "1.0 kB", "4.2 MB", "213 GB"]);
        assert_eq!(count_text(1_234_567), "1 234 567");
        assert_eq!(bar(0.5, 3), "█▌");
    }

    #[test]
    fn the_keys_walk_around_and_between_the_rings() {
        let file = |n: &str, size| Piece::file(n, size);
        let inner = Piece::folder("in", vec![file("a", 50), file("b", 30)]);
        let mut view = UsageView::of(Piece::folder("r", vec![inner, file("big", 20)]));
        view.step(1);
        assert_eq!(view.chosen, Some(vec![0]), "the first press only shows where the keys are");
        assert!(view.outwards());
        view.step(1);
        assert_eq!(view.chosen, Some(vec![0, 1]));
        assert!(!view.outwards(), "a file has nothing further out");
        view.step(isize::MIN);
        assert_eq!((view.chosen.clone(), view.row()), (Some(vec![0, 0]), Some(0)));
    }

    #[test]
    fn a_folder_with_no_pieces_here_is_gone_into_all_the_same() {
        let empty = Piece::folder("empty", Vec::new());
        let mut view = UsageView::of(Piece::folder("r", vec![empty, Piece::file("a", 1)]));
        let at = view.middle.below.iter().position(|p| p.folder).unwrap() as u32;
        assert_eq!(view.enter(&[at]), Some(UsageEvent::Entered(vec![u64::from(at)])));
    }

    #[test]
    fn the_smallest_share_a_row_that_opens() {
        let mut below = vec![Piece::file("big", 1_000_000)];
        below.extend((0..5).map(|n| Piece::file(format!("tiny-{n}"), 1)));
        let mut view = UsageView::of(Piece::folder("r", below));
        assert_eq!(view.rows, [0, MORE]);
        assert_eq!(view.folded(), (5, 5, 5));
        assert_eq!(view.enter(&[MORE]), None);
        assert_eq!((view.rows.len(), view.row()), (6, Some(1)));
        let shares = [0.0, 0.0005, 0.001, 0.5].map(share_text);
        assert_eq!(shares, ["0.0 %", "<0.1 %", "0.1 %", "50.0 %"]);
    }

    /// Ten pieces with a row and `tiny` smaller ones behind the fold.
    fn long(tiny: u32) -> UsageView {
        UsageView::new(std::sync::Arc::new(move |_: &[u64], _: Cut| {
            let file = |key: u32, size| {
                let piece = Piece::file(format!("f{key:03}"), size);
                Piece { key: u64::from(key), ..piece }
            };
            let large = (0..10).map(|n| file(n, 100_000));
            Some(Piece::folder("r", large.chain((10..10 + tiny).map(|n| file(n, 900))).collect()))
        }))
    }

    #[test]
    fn the_folds_row_tells_of_what_it_holds_and_not_of_the_rings_smaller_ones() {
        let view = long(400);
        let row = view.about(&[MORE]).unwrap();
        assert_eq!((row.name.as_str(), row.files), ("400 more", 400));
        let arc = view.about(&[GATHERED]).unwrap();
        assert!(arc.name.ends_with("smaller"), "{}", arc.name);
    }

    #[test]
    fn news_leaves_the_list_where_it_was_scrolled_to() {
        let mut view = long(400);
        view.places.list = Rect::new(0, 0, 40, 4);
        (view.chosen, view.follow, view.places.first) = (Some(vec![0]), false, 5);
        view.refresh(0);
        assert_eq!((view.places.first, view.follow), (5, false));
        // a chosen row in view is kept there
        view.chosen = Some(vec![6]);
        view.refresh(0);
        assert!(view.follow);
    }

    #[test]
    fn news_leaves_the_choice_on_the_folds_row() {
        let mut view = long(400);
        view.chosen = Some(vec![MORE]);
        view.refresh(0);
        assert_eq!((view.chosen.clone(), view.row()), (Some(vec![MORE]), Some(10)));
    }

    #[test]
    fn a_folder_has_its_hue_by_its_name_whatever_the_count_finds_first() {
        let named = |name: &str, size| Piece { name: name.into(), size, ..Piece::default() };
        let tree = |names: [&str; 4]| {
            let below: Vec<Piece> =
                names.iter().zip([40, 30, 20, 10]).map(|(n, size)| named(n, size)).collect();
            UsageView::of(Piece { below, ..named("root", 100) })
        };
        let hues = |view: &UsageView| {
            let below = view.middle.below.iter();
            let mut hues: Vec<(String, usize)> =
                below.map(|p| (p.name.clone(), view.slots[&p.key])).collect();
            hues.sort();
            hues
        };
        let one = hues(&tree(["Videos", "Music", "Pictures", "Downloads"]));
        assert_eq!(one, hues(&tree(["Downloads", "Pictures", "Music", "Videos"])));
        let mut slots: Vec<usize> = one.iter().map(|(_, slot)| *slot).collect();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), 4, "no two share one");
    }

    #[test]
    fn pieces_keep_their_places_until_the_count_is_done() {
        let second = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(10));
        let size = second.clone();
        let mut view = UsageView::new(std::sync::Arc::new(move |_: &[u64], _: Cut| {
            let file = |name: &str, key, size| Piece { key, ..Piece::file(name, size) };
            let below = vec![file("a", 1, 20), file("b", 2, size.load(Ordering::Relaxed))];
            Some(Piece::folder("r", below))
        }));
        let names =
            |view: &UsageView| view.middle.below.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let hues = view.slots.clone();
        second.store(90, Ordering::Relaxed);
        view.refresh(1);
        assert_eq!((names(&view), &view.slots), (vec!["a".into(), "b".into()], &hues));
        view.refresh(0);
        assert_eq!(names(&view), ["b", "a"]);
    }
}
