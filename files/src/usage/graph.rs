//! The folder as a web of dots, each as large in area as what it stands for: a folder a ring
//! with a filled middle, a file a plain disc, the smaller ones of a folder together a ring of
//! three dots. A line leads from each folder to what it holds.

use std::collections::{BinaryHeap, HashMap};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use qxtui::anim::{AnimId, Easing, Transition};
use qxtui::core::canvas::Canvas;
use qxtui::core::{App, Cx, Tree};
use qxtui::render::drawing::{Camera, Mark, Marks, Measure, Points, Units};
use qxtui::render::shapes::{Kind, Shape as Drawn};
use qxtui::render::{TextStyle, width};
use qxtui::{Color, Point, Rect};

use super::arcs::{GATHERED, Piece};
use super::web::{Node, Packed, pack};

/// What a drawing of so fine or so coarse dots can show.
struct Grain {
    /// The most dots, but for what is opened, the fewest, and the cells of the chart one takes.
    most: usize,
    fewest: usize,
    cells: usize,
    /// The most of one folder's pieces drawn by themselves: the middle's, and another's.
    of_middle: usize,
    of_folder: usize,
    /// The most folders of the middle drawn by themselves.
    top: usize,
    /// How far a dot reaches on the screen at least, in units, by [`Shape`]: a folder's ring
    /// needs room for the hole inside it.
    least: [f32; 3],
    /// What is left between dots on the screen at least, in units.
    gap: f32,
    /// How far a dot reaches that stands for all there is, in units, with all of it in view.
    radius: f32,
    /// What is left of a dot while another is pointed at.
    rest: f32,
}

/// No limit, with room to be shifted left by what a gathered dot adds.
const ALL: usize = usize::MAX >> 20;
/// The dots one drawing takes, with a line each, and the drawings a screen shows.
const CHUNK: usize = 8_000;
const DRAWINGS: usize = 8;
/// More dots than this are placed beside the window only.
const MANY: usize = 40_000;
/// About the screen's pixels in a unit: smaller dots that share one are drawn as one.
const PIXELS: f32 = 6.0;
/// Where the terminal draws at its pixels.
const FINE: Grain = Grain {
    most: ALL,
    fewest: ALL,
    cells: 1,
    of_middle: ALL,
    of_folder: ALL,
    top: ALL,
    least: [1.2, 0.45, 1.5],
    gap: 1.6,
    radius: 9.0,
    rest: 0.4,
};
/// In braille, where dots near each other run into one cloud.
const COARSE: Grain = Grain {
    most: 48,
    fewest: 20,
    cells: 60,
    of_middle: 10,
    of_folder: 3,
    top: TOP,
    least: [3.6, 1.2, 2.0],
    gap: 2.5,
    radius: 14.0,
    rest: 0.6,
};
/// How many of the largest are named in braille, where zooming in shows little more.
const NAMED: usize = 8;
/// Names that found no place, after which only those that stand and those that must are still
/// looked for: each costs a long search, and thousands of folders would cost one each.
const MISSES: usize = 12;
/// The most folders of the middle drawn by themselves in braille.
const TOP: usize = 16;
/// All of it is never shown nearer than this, however little there is.
const NEAREST_WHOLE: f32 = 2.5;
const MOST_ZOOM: f32 = 12.0;
const WHEEL: f32 = 1.2;
/// A gathered dot seen this large is opened as the wheel comes nearer.
const OPENS: f32 = 10.0;

/// The keys of the view's timer and transitions.
pub(super) const MOVE: u32 = 0;
pub(super) const GLIDE: u32 = 1;
pub(super) const FADE: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Folder,
    File,
    /// The smaller ones of a folder together.
    Rest,
}

#[derive(Clone, Debug)]
pub(super) struct Dot {
    /// The way to it from the middle; a gathered one's ends in [`GATHERED`].
    pub path: Vec<u32>,
    /// The same for the same piece, whatever is in the middle.
    id: u64,
    parent: u32,
    pub shape: Shape,
    pub size: u64,
    pub files: u64,
    /// How many a gathered one stands for.
    pub smaller: u32,
    name: String,
    /// A folder at the last level shown, with more in it.
    pub more: bool,
}

fn joined(id: u64, key: u64) -> u64 {
    let mut hash = DefaultHasher::new();
    (id, key).hash(&mut hash);
    hash.finish()
}

/// The dots of `middle`, reached by the keys of `way`: the largest first, each folder's own
/// largest and the rest of it in one, until there are enough. `opened` says how often a
/// folder was asked for more.
fn cut(
    middle: &Piece,
    way: &[u64],
    opened: &HashMap<u64, u32>,
    (grain, mut most): (&Grain, usize),
    depth: u32,
) -> Vec<Dot> {
    let shows = |level: usize| depth == 0 || level < depth as usize;
    let dot = |piece: &Piece, path, id, parent, shape| Dot {
        path,
        id,
        parent,
        shape,
        size: piece.size,
        files: piece.files,
        smaller: piece.smaller,
        name: match shape {
            Shape::Folder if !piece.name.ends_with('/') => format!("{}/", piece.name),
            _ => piece.name.clone(),
        },
        more: false,
    };
    let root = way.iter().fold(0, |id, &key| joined(id, key));
    let mut dots = vec![dot(middle, Vec::new(), root, 0, Shape::Folder)];
    // a folder that was opened is cut open however small it is
    let mut open = BinaryHeap::from([(true, middle.size, 0u32, middle)].map(Sized));
    while let Some(Sized((asked, _, at, piece))) = open.pop() {
        if !asked && dots.len() >= most {
            // what there is no room to open says that it holds more, as at the last level
            for Sized((.., left, _)) in open.into_iter().chain([Sized((asked, 0, at, piece))]) {
                dots[left as usize].more = true;
            }
            break;
        }
        let (id, path) = (dots[at as usize].id, dots[at as usize].path.clone());
        let more = opened.get(&id).copied().unwrap_or(0).min(8);
        let cap = if at == 0 { grain.of_middle } else { grain.of_folder } << (2 * more);
        most += (cap - cap.min(grain.of_folder)) * usize::from(more > 0);
        let own: Vec<(u32, &Piece)> =
            (0..).zip(&piece.below).filter(|(_, p)| p.smaller == 0).collect();
        let mut rest = Piece::default();
        for gathered in piece.below.iter().filter(|p| p.smaller > 0) {
            rest.size += gathered.size;
            rest.files += gathered.files;
            rest.smaller += gathered.smaller;
        }
        // the middle's folders are counted by themselves, whatever the grain shows of files
        let (mut folders, mut files) = match at {
            0 => own.into_iter().partition(|(_, p)| p.folder),
            _ => (Vec::new(), own),
        };
        for (kind, cap) in [(&mut folders, grain.top << (2 * more)), (&mut files, cap)] {
            // one left over alone is drawn as itself, not as "1 smaller"
            if kind.len() > cap + usize::from(rest.smaller == 0) {
                kind.select_nth_unstable_by(cap, |a, b| b.1.size.cmp(&a.1.size));
                for (_, p) in kind.drain(cap..) {
                    rest.size += p.size;
                    rest.files += p.files;
                    rest.smaller += 1;
                }
            }
        }
        let mut own = folders;
        own.append(&mut files);
        own.sort_by_key(|&(n, _)| n);
        for (n, below) in own {
            let Ok(number) = u32::try_from(dots.len()) else { return dots };
            let mut path = path.clone();
            path.push(n);
            let shape = if below.folder { Shape::Folder } else { Shape::File };
            let id = joined(id, below.key);
            let inside = shows(path.len());
            let holds = below.files > 0 || below.folders > 0 || !below.below.is_empty();
            let more = shape == Shape::Folder && holds && (!inside || below.below.is_empty());
            dots.push(Dot { more, ..dot(below, path, id, at, shape) });
            if inside && !below.below.is_empty() {
                open.push(Sized((opened.contains_key(&id), below.size, number, below)));
            }
        }
        if rest.smaller > 0 {
            rest.name = format!("{} smaller", super::view::count_text(rest.smaller.into()));
            let mut path = path.clone();
            path.push(GATHERED);
            dots.push(dot(&rest, path, joined(id, u64::MAX), at, Shape::Rest));
        }
    }
    dots
}

/// A folder waiting to be cut open, ordered by whether it was asked for and by its size.
struct Sized<'a>((bool, u64, u32, &'a Piece));

impl PartialEq for Sized<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Sized<'_> {}

impl PartialOrd for Sized<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Sized<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let key = |s: &Self| (s.0.0, s.0.1, std::cmp::Reverse(s.0.2));
        key(self).cmp(&key(other))
    }
}

/// The colours the graph is drawn in; `of` is each dot's own.
pub(super) struct Inks {
    /// What text stands on, which may be see-through, and the colour to paint it over with.
    pub panel: Color,
    pub ground: Color,
    pub text: Color,
    pub dim: Color,
    pub title: Color,
    pub accent: Color,
    pub faint: Color,
    pub of: Vec<Color>,
}

/// What a press took hold of, and where.
#[derive(Clone, Copy)]
struct Press {
    dot: Option<u32>,
    at: [f32; 2],
    camera: Camera,
    /// It went far enough to be a drag and no click.
    moved: bool,
}

/// A name in its frame, and the line from the frame to its dot.
struct Label {
    dot: u32,
    /// The cells of the name itself, of the chart.
    text: Rect,
    /// Where the frame's edges run, in units: close round the text.
    edges: ([f32; 2], [f32; 2]),
    border: Color,
    style: TextStyle,
    /// From the dot's rim to the frame's edge, in units.
    leader: [[f32; 2]; 2],
}

/// What a frame reaches beyond its text, in units: half a column and a quarter of a row, or
/// for dots of braille the whole column a coloured ground takes.
fn pad(coarse: bool, units: Units) -> [f32; 2] {
    if coarse { [2.0, 0.0] } else { [1.0, units.row / 4.0] }
}

/// How many cells beside and above or below a dot its name's frame may stand.
const BESIDE: i32 = 10;
const ABOVE: i32 = 5;
/// How far a frame stands off its dot at least and at most, in units.
const NEAREST: f32 = 2.0;
const FURTHEST: f32 = 28.0;

/// The part of the line from `a` to `b` that lies in the box from `low` to `high`, as shares of
/// the way.
fn crosses(a: [f32; 2], b: [f32; 2], low: [f32; 2], high: [f32; 2]) -> Option<(f32, f32)> {
    let (mut enters, mut leaves) = (0.0f32, 1.0f32);
    for axis in 0..2 {
        let way = b[axis] - a[axis];
        if way == 0.0 {
            if a[axis] < low[axis] || a[axis] > high[axis] {
                return None;
            }
            continue;
        }
        let [one, two] = [low[axis], high[axis]].map(|side| (side - a[axis]) / way);
        (enters, leaves) = (enters.max(one.min(two)), leaves.min(one.max(two)));
    }
    (enters < leaves).then_some((enters, leaves))
}

/// A dot on the screen: how far it reaches in the drawing, and where it is.
#[derive(Clone, Copy)]
struct Body {
    /// The square root of its part of the whole: as far across as its area asks.
    share: f32,
    radius: f32,
    at: [f32; 2],
    /// Whether the line from its folder reaches it without crossing another.
    lined: bool,
    crowded: bool,
}

/// A line, or what names have left of it.
#[derive(Clone, Copy)]
struct Line {
    /// The place in what is in view of the dot it leads to.
    of: u32,
    ends: [[f32; 2]; 2],
    /// It crosses others.
    faint: bool,
}

/// How wide the lines are.
fn line() -> Measure {
    Measure::zoomed(0.18, 0.9, 3.0)
}

/// Dots on their way to new places, and the camera with them.
struct Shift {
    id: AnimId,
    from: Vec<[f32; 2]>,
    to: Vec<[f32; 2]>,
    camera: Option<[Camera; 2]>,
}

#[derive(Default)]
pub(super) struct Graph {
    pub dots: Vec<Dot>,
    bodies: Vec<Body>,
    /// What is in view, and the lines from each to what holds it.
    seen: Vec<u32>,
    lines: Vec<Line>,
    /// Which dots had a name at the last look: they keep it while they can.
    named: Vec<Option<(i32, i32)>>,
    /// The names a place was looked for, over all paints.
    #[cfg(test)]
    searched: usize,
    /// The frames as last painted, in units, by which they are pointed at.
    frames: Vec<(u32, [f32; 2], [f32; 2])>,
    leaders: (Points, Marks),
    /// Kept for cutting the lines at the names.
    cut: Vec<Line>,
    /// The pixels that have a dot.
    pixels: Vec<bool>,
    layers: Vec<(Points, Marks)>,
    camera: Option<Camera>,
    /// The chart's size in units, and how high a row is.
    room: [f32; 2],
    row: f32,
    /// How wide a column is, in units.
    column: f32,
    /// The camera moved by the user; until then all of it is to be seen.
    moved: bool,
    /// The count of the middle the dots were cut from.
    version: Option<u64>,
    /// The folders asked for more, and how often.
    opened: HashMap<u64, u32>,
    /// The dots are new and have no places of their own yet.
    loose: bool,
    /// The camera that shows all of it.
    all: Option<Camera>,
    shift: Option<Shift>,
    press: Option<Press>,
    glide: Option<(AnimId, [Camera; 2])>,
    /// The dot all but its own fade for: the pointed one, and the last one while the others
    /// are on their way back.
    near: Option<u32>,
    pointed: Option<u32>,
    fade: f32,
    fading: Option<AnimId>,
    /// Drawn in braille, as the last paint found, and what the dots were cut for.
    coarse: bool,
    cut_coarse: bool,
    /// The levels shown below the middle, 0 for all there are.
    depth: u32,
}

impl Graph {
    /// Cuts the dots anew where the middle changed. What was there keeps its place until the
    /// new ones are found.
    pub(super) fn sync(&mut self, middle: &Piece, way: &[u64], version: u64, cells: usize) {
        if self.version == Some(version) && self.cut_coarse == self.coarse {
            return;
        }
        // another grain is another web
        if self.cut_coarse != self.coarse {
            self.cut_coarse = self.coarse;
            self.dots.clear();
        }
        self.version = Some(version);
        let mut was: HashMap<u64, [f32; 2]> =
            self.dots.iter().zip(&self.bodies).map(|(d, b)| (d.id, b.at)).collect();
        let grain = self.grain();
        let most = (cells / grain.cells).clamp(grain.fewest, grain.most);
        self.dots = cut(middle, way, &self.opened, (grain, most), self.depth);
        (self.press, self.near, self.pointed, self.fade) = (None, None, None, 0.0);
        self.named.clear();
        // these go by the old dots' numbers, and by the old web's size; nothing lays them anew
        // while the chart isn't painted
        self.seen.clear();
        self.lines.clear();
        self.frames.clear();
        self.all = None;
        // what goes to the middle takes the others along, and the camera keeps them in place
        let [x, y] = was.get(&self.dots[0].id).copied().unwrap_or_default();
        was.values_mut().for_each(|at| *at = [at[0] - x, at[1] - y]);
        let held = was.contains_key(&self.dots[0].id);
        if let Some(camera) = &mut self.camera {
            (camera.x, camera.y) = (camera.x + x * camera.zoom, camera.y + y * camera.zoom);
        }
        if !held {
            was.clear();
            (self.camera, self.moved) = (None, false);
        }
        let total = middle.size.max(1) as f64;
        let mut bodies: Vec<Body> = Vec::with_capacity(self.dots.len());
        for dot in &self.dots {
            let mut share = (dot.size as f64 / total).sqrt() as f32;
            // the smaller ones together are three dots, which need no more room than this
            if dot.shape == Shape::Rest {
                share = share.min(0.12);
            }
            let radius = share * grain.radius / self.camera.map_or(1.0, |c| c.zoom);
            // a new one comes out of the folder that holds it
            let by = bodies.get(dot.parent as usize).map(|b: &Body| b.at);
            let at = was.get(&dot.id).copied().or(by).unwrap_or_default();
            bodies.push(Body { share, radius, at, lined: true, crowded: false });
        }
        self.bodies = bodies;
        (self.loose, self.shift) = (true, None);
        self.glide = None;
    }

    /// Which way each folder of the middle stands, the largest at the top and the others on
    /// clockwise, each with room by its size. It goes by the folders and their sizes alone, so
    /// that one is on the same side in braille, in pixels and at any depth.
    fn ways(&self) -> Vec<(usize, f32)> {
        let mut folders: Vec<usize> = (1..self.dots.len())
            .filter(|&n| self.dots[n].parent == 0 && self.dots[n].shape == Shape::Folder)
            .collect();
        folders.sort_by_key(|&n| (std::cmp::Reverse(self.dots[n].size), self.dots[n].id));
        let room = |n: usize| 0.15 + self.bodies[n].share;
        let all: f32 = folders.iter().map(|&n| room(n)).sum();
        let first = folders.first().map_or(0.0, |&n| room(n));
        let mut at = -FRAC_PI_2 - first / all.max(f32::MIN_POSITIVE) * PI;
        folders
            .into_iter()
            .map(|n| {
                let wide = room(n) / all * TAU;
                at += wide;
                (n, at - wide / 2.0)
            })
            .collect()
    }

    /// The places the dots belong at in a chart of this size, and the camera that shows them
    /// all. Dots are sized for the screen, but the room names take does not shrink with them,
    /// so how small the dots must be for all to fit is found by trying.
    fn places(&self) -> (Packed, Vec<f32>, Camera) {
        let grain = self.grain();
        let [w, h] = self.room.map(|side| (side - 6.0).max(1.0));
        let mut scale = 1.0f32;
        let mut found = None;
        let ways = self.ways();
        let pad = |shape| if shape == Shape::Folder { grain.gap * 0.8 } else { 0.0 };
        for _ in 0..if self.dots.len() > 100_000 { 4 } else { 10 } {
            let nodes: Vec<Node> = self
                .dots
                .iter()
                .zip(&self.bodies)
                .map(|(dot, body)| {
                    let least = grain.least[dot.shape as usize] * scale.max(0.6);
                    let radius = (body.share * grain.radius * scale).max(least) + pad(dot.shape);
                    Node { parent: dot.parent, radius, toward: None }
                })
                .collect();
            let mut nodes = nodes;
            for &(n, angle) in &ways {
                nodes[n].toward = Some(angle);
            }
            let packed = pack(&nodes, grain.gap * scale, w / h);
            let drawn: Vec<f32> =
                self.dots.iter().zip(&nodes).map(|(d, n)| n.radius - pad(d.shape)).collect();
            let reach = |axis: usize, sign: f32| {
                let all = packed.at.iter().zip(&drawn).map(|(at, r)| sign * at[axis] + r);
                all.fold(0.1, f32::max)
            };
            let [left, right, top, bottom] =
                [reach(0, -1.0), reach(0, 1.0), reach(1, -1.0), reach(1, 1.0)];
            let fits = (w / (left + right)).min(h / (top + bottom));
            // never nearer than fits, so that nothing of it is cut off
            let radii = drawn;
            let middle = [(right - left) / 2.0, (bottom - top) / 2.0];
            found = Some((packed, radii, middle, fits.min(1.0)));
            scale = (scale * fits.sqrt()).clamp(0.3, NEAREST_WHOLE);
        }
        let (packed, radii, middle, zoom) = found.expect("tried more than once");
        (packed, radii, Camera::with(middle, self.room.map(|side| side / 2.0), zoom))
    }

    /// Puts every dot where it belongs at once.
    pub(super) fn settle(&mut self) {
        let (to, radii, camera) = self.places();
        let found = to.at.into_iter().zip(to.lined).zip(to.crowded).zip(radii);
        for (body, (((at, lined), crowded), radius)) in self.bodies.iter_mut().zip(found) {
            (body.at, body.radius) = (at, radius);
            (body.lined, body.crowded) = (lined, crowded);
        }
        self.all = Some(camera);
        if !self.moved {
            self.camera = Some(camera);
        }
        (self.loose, self.shift) = (false, None);
        self.lay(None);
    }

    /// Learns the chart's size, for a graph made beside the window.
    pub(super) fn measure(&mut self, canvas: &Canvas<'_>, area: Rect) {
        let units = canvas.units();
        if self.dots.is_empty() && area.w > 0 && area.h > 0 {
            self.room = units.of(area.w, area.h);
            (self.row, self.column) = (units.row, units.of(1, 0)[0]);
        }
    }

    /// An empty graph for the same chart, once its size is known.
    pub(super) fn afresh(&self) -> Option<Self> {
        let (room, row, column) = (self.room, self.row, self.column);
        let (coarse, opened, depth) = (self.coarse, self.opened.clone(), self.depth);
        (room[0] > 0.0).then(|| Self {
            room,
            row,
            column,
            coarse,
            opened,
            depth,
            ..Self::default()
        })
    }

    /// Keeps the user's look at `old` where they moved it.
    pub(super) fn take_look(&mut self, old: &Self) {
        if old.moved && !old.dots.is_empty() {
            (self.camera, self.moved) = (old.camera, true);
        }
    }

    /// Says which count of the view's middle these dots are.
    pub(super) fn of(&mut self, version: u64) {
        self.version = Some(version);
    }

    /// Lets the dots go, the chart's size staying.
    pub(super) fn clear(&mut self) {
        if !self.dots.is_empty() {
            let opened = std::mem::take(&mut self.opened);
            let fresh = self.afresh().unwrap_or(Self { depth: self.depth, ..Self::default() });
            *self = Self { opened, ..fresh };
        }
    }

    pub(super) fn set_depth(&mut self, depth: u32) {
        self.depth = depth;
    }

    /// Whether it is drawn in braille, which the next cut takes into account.
    pub(super) fn set_coarse(&mut self, coarse: bool) {
        self.coarse = coarse;
    }

    fn grain(&self) -> &'static Grain {
        if self.cut_coarse { &COARSE } else { &FINE }
    }

    /// Picks the dots that are in view, one to a pixel where they are smaller than that, and
    /// lays the line of each, and of those whose line alone is in view: from the outer edge of
    /// what each dot takes up to the other's, so that no line shows inside a circle.
    fn lay(&mut self, lit: Option<u32>) {
        let camera = self.camera.unwrap_or(Camera::with([0.0; 2], [0.0; 2], 1.0));
        let zoom = camera.zoom;
        let [w, h] = self.room;
        let mut seen = std::mem::take(&mut self.seen);
        let mut pixels = std::mem::take(&mut self.pixels);
        seen.clear();
        pixels.clear();
        let columns = (w * PIXELS) as usize + 1;
        pixels.resize(columns * ((h * PIXELS) as usize + 1), false);
        // the folders first, so that a pixel they share with files is theirs
        for folders in [true, false] {
            for (n, (dot, body)) in self.dots.iter().zip(&self.bodies).enumerate() {
                if (dot.shape == Shape::Folder) != folders {
                    continue;
                }
                let [x, y] = camera.units_of(body.at);
                let radius = self.size(n as u32).at(zoom);
                let inside =
                    x + radius >= 0.0 && x - radius <= w && y + radius >= 0.0 && y - radius <= h;
                let held = || {
                    let by = camera.units_of(self.bodies[dot.parent as usize].at);
                    crosses(by, [x, y], [0.0; 2], [w, h]).is_some()
                };
                if n != 0 && lit != Some(n as u32) {
                    if !inside && !held() {
                        continue;
                    }
                    if inside && radius * PIXELS < 1.0 {
                        let pixel = (y.clamp(0.0, h) * PIXELS) as usize * columns
                            + (x.clamp(0.0, w) * PIXELS) as usize;
                        if std::mem::replace(&mut pixels[pixel], true) {
                            continue;
                        }
                    }
                }
                seen.push(n as u32);
            }
        }
        let most = CHUNK * DRAWINGS;
        if seen.len() > most {
            // more than a screen takes: the folders and the largest
            let key = |&n: &u32| {
                let dot = &self.dots[n as usize];
                (n != 0, dot.shape != Shape::Folder, std::cmp::Reverse(dot.size))
            };
            seen.select_nth_unstable_by_key(most, key);
            seen.truncate(most);
        }
        let mut lines = std::mem::take(&mut self.lines);
        let wide = line().at(zoom) / 2.0;
        // braille's dots are coarse
        let spare = if self.cut_coarse { 0.8 } else { 0.1 };
        let rim = |n: u32| {
            let ring = if lit == Some(n) { 1.8 } else { 0.0 };
            (self.size(n).at(zoom) + ring + wide + spare) / zoom
        };
        lines.clear();
        lines.extend((0..).zip(&seen).filter_map(|(of, &n)| {
            let (dot, body) = (&self.dots[n as usize], &self.bodies[n as usize]);
            if n == 0 {
                return None;
            }
            let by = &self.bodies[dot.parent as usize];
            let [dx, dy] = [body.at[0] - by.at[0], body.at[1] - by.at[1]];
            let far = dx.hypot(dy).max(0.01);
            let from = (rim(dot.parent) / far).min(1.0);
            let to = 1.0 - rim(n) / far;
            // where the two all but touch there is no line to draw: its round ends would show
            let ends = [from, to].map(|t| [by.at[0] + dx * t, by.at[1] + dy * t]);
            (from < to).then_some(Line { of, ends, faint: !body.lined })
        }));
        (self.seen, self.lines, self.pixels) = (seen, lines, pixels);
    }

    /// The dot of the piece `path` leads to, or the gathered one it lies in.
    pub(super) fn dot_of(&self, path: &[u32]) -> Option<u32> {
        let find = |path: &[u32]| self.dots.iter().position(|d| d.path == path);
        let found = find(path).or_else(|| {
            let mut gathered = path.to_vec();
            *gathered.last_mut()? = GATHERED;
            find(&gathered)
        });
        found.filter(|&n| n > 0).map(|n| n as u32)
    }

    fn size(&self, dot: u32) -> Measure {
        let body = &self.bodies[dot as usize];
        let shape = self.dots[dot as usize].shape;
        let radius = body.radius.max(0.1);
        // among many there is no least size: they would run into one lump
        if body.crowded && !self.cut_coarse {
            let part = if shape == Shape::File { 0.5 } else { 0.75 };
            let drawn = radius * part;
            return Measure::zoomed(drawn, (0.14 / drawn).min(200.0), f32::INFINITY);
        }
        let least = self.grain().least[shape as usize];
        Measure::zoomed(radius, (least / radius).min(200.0), f32::INFINITY)
    }

    /// Whether a dot stays while the others fade: the pointed one, what holds it and what lies
    /// in it.
    fn stays(&self, mut dot: u32) -> bool {
        let Some(near) = self.near else { return true };
        let (path, other) = (&self.dots[near as usize].path, &self.dots[dot as usize].path);
        if other.starts_with(path) {
            return true;
        }
        dot = near;
        while dot != 0 {
            dot = self.dots[dot as usize].parent;
            if self.dots[dot as usize].path == *other {
                return true;
            }
        }
        false
    }

    /// The drawings of what is in view, as many as it takes.
    fn mark(&mut self, inks: &Inks, lit: Option<u32>) {
        let zoom = self.camera.map_or(1.0, |c| c.zoom);
        let mut layers = std::mem::take(&mut self.layers);
        layers.resize_with(self.seen.len().div_ceil(CHUNK), Default::default);
        let coarse = self.cut_coarse;
        let left = self.grain().rest;
        let apart = if coarse { 1.0 } else { 0.6 };
        let fade = self.fade;
        let faded = |alpha: f32, stays: bool| {
            // braille leaves out what is fainter than a quarter
            let to = if stays { alpha } else { (alpha * left).max(alpha.min(70.0)) };
            (alpha + (to - alpha) * fade) as u8
        };
        let mut rest = &self.lines[..];
        for (chunk, ((points, marks), seen)) in
            layers.iter_mut().zip(self.seen.chunks(CHUNK)).enumerate()
        {
            let below = ((chunk + 1) * CHUNK) as u32;
            let (lines, after) = rest.split_at(rest.partition_point(|line| line.of < below));
            rest = after;
            let (points, list) = (points.edit(), marks.edit());
            points.clear();
            list.clear();
            points.extend(seen.iter().map(|&n| self.bodies[n as usize].at));
            let stays: Vec<bool> = seen.iter().map(|&n| self.stays(n)).collect();
            // those that cross others first, so that they lie underneath
            for faint in [true, false] {
                for found in lines.iter().filter(|line| line.faint == faint) {
                    let k = found.of as usize % CHUNK;
                    let n = seen[k];
                    let color = inks.of[n as usize].mix(inks.ground, 0.2);
                    // braille has no fainter: what is under a quarter is left out
                    let alpha = match (coarse, faint) {
                        (true, _) => 220.0,
                        (false, false) => 120.0,
                        // a crowd's are so many that they add up
                        (false, true) if self.bodies[n as usize].crowded => 30.0,
                        (false, true) => 60.0,
                    };
                    let alpha = faded(alpha, stays[k]);
                    let end = points.len() as u32;
                    points.extend(found.ends);
                    list.push(Mark { alpha, ..Mark::line(end, end + 1, line(), color) });
                }
            }
            for (k, &n) in seen.iter().enumerate() {
                let at = k as u32;
                let size = self.size(n);
                let seen = size.at(zoom);
                let mut color = inks.of[n as usize];
                if lit == Some(n) {
                    color = color.mix(inks.text, 0.35);
                }
                let alpha = faded(255.0, stays[k]);
                match self.dots[n as usize].shape {
                    Shape::File => list.push(Mark { alpha, ..Mark::disc(at, size, color) }),
                    Shape::Folder => {
                        // thin, with no more than a breath of its colour inside
                        let wide = (seen * 0.14).clamp(0.3, 1.0);
                        let ring = Mark::ring(at, size.plus(-wide / 2.0), wide, color);
                        if !coarse && seen > 1.5 {
                            let alpha = (u16::from(alpha) / 6) as u8;
                            list.push(Mark { alpha, ..Mark::disc(at, size.plus(-wide), color) });
                        }
                        list.push(Mark { alpha, ..ring });
                        // a centre says there is more in it
                        if self.dots[n as usize].more {
                            let core = Measure::fixed(seen * 0.35);
                            list.push(Mark { alpha, ..Mark::disc(at, core, color) });
                        }
                    }
                    Shape::Rest => {
                        // three loose dots in a row: a ring around them would be a folder's
                        let small = if coarse { 0.8 } else { (seen * 0.24).max(0.3) };
                        let small = Measure::fixed(small);
                        let body = &self.bodies[n as usize];
                        let ([x, y], by) = (body.at, body.radius * apart);
                        let beside = points.len() as u32;
                        points.extend([[x - by, y], [x + by, y]]);
                        for at in [at, beside, beside + 1] {
                            list.push(Mark { alpha, ..Mark::disc(at, small, color) });
                        }
                    }
                }
                if lit == Some(n) {
                    list.push(Mark::ring(at, size.plus(1.5), 0.6, inks.accent));
                }
            }
        }
        self.layers = layers;
    }

    /// The camera that shows all of it.
    fn whole(&self) -> Camera {
        // kept from the placing: a great many take seconds to place
        self.all.unwrap_or_else(|| self.places().2)
    }

    /// Takes the chart's size, placing the dots for it where that is quick or not done yet.
    fn shape_to(&mut self, room: [f32; 2]) {
        let first = self.camera.is_none();
        if first || room != self.room {
            let was = std::mem::replace(&mut self.room, room);
            // another shape of chart is another shape of web, but placing a great many again
            // would hold the window: they are only looked at from nearer or further
            if first || self.dots.len() <= MANY || was.iter().any(|&side| side <= 0.0) {
                self.settle();
            } else {
                for camera in self.camera.iter_mut().chain(self.all.iter_mut()) {
                    let by = (room[0] / was[0]).min(room[1] / was[1]);
                    let [x, y] = [0, 1].map(|axis| room[axis] / 2.0);
                    camera.x = x + (camera.x - was[0] / 2.0) * by;
                    camera.y = y + (camera.y - was[1] / 2.0) * by;
                    camera.zoom *= by;
                }
            }
        }
    }

    pub(super) fn paint(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        inks: &Inks,
        lit: Option<u32>,
    ) {
        if self.dots.is_empty() || area.w <= 0 || area.h <= 0 {
            return;
        }
        let units = canvas.units();
        (self.row, self.column) = (units.row, units.of(1, 0)[0]);
        self.shape_to(units.of(area.w, area.h));
        let Some(camera) = self.camera else { return };
        self.lay(lit);
        let labels = self.names(canvas, area, inks, camera, lit);
        self.frames.clear();
        self.frames.extend(labels.iter().map(|label| (label.dot, label.edges.0, label.edges.1)));
        let under: Vec<_> = labels.iter().map(|label| label.edges).collect();
        self.cut_lines(camera, &under);
        self.mark(inks, lit);
        for (points, marks) in &self.layers {
            canvas.drawing(area, (points, marks), camera, inks.panel);
        }
        let (points, marks) = (self.leaders.0.edit(), self.leaders.1.edit());
        points.clear();
        marks.clear();
        for label in &labels {
            let end = points.len() as u32;
            points.extend(label.leader.map(|at| camera.point_at(at)));
            let width = Measure::fixed(0.2);
            marks.push(Mark::line(end, end + 1, width, label.border));
        }
        canvas.drawing(area, (&self.leaders.0, &self.leaders.1), camera, inks.panel);
        for label in labels {
            let Rect { x, y, w, .. } = label.text;
            let (x, y) = (area.x + x, area.y + y);
            let name = &self.dots[label.dot as usize].name;
            if self.cut_coarse {
                canvas.text(x - 1, y, &format!(" {name} "), label.style);
                continue;
            }
            // the box of three rows, drawn in as far as `pad` says
            canvas.shape(Drawn {
                kind: Kind::Box,
                area: Rect::new(x - 1, y - 1, w + 2, 3),
                inset: [8, 12, 8, 12],
                radius: 20,
                line_width: 4,
                fill: label.style.bg,
                fill_alpha: 255,
                line: label.border,
                line_alpha: 255,
                stands: Some(label.style.bg),
                ..Drawn::default()
            });
            canvas.text(x, y, name, label.style);
        }
    }

    /// Leaves a gap in each line where a name lies on it.
    fn cut_lines(&mut self, camera: Camera, under: &[([f32; 2], [f32; 2])]) {
        let mut cut = std::mem::take(&mut self.cut);
        cut.clear();
        for &line in &self.lines {
            let first = cut.len();
            cut.push(line);
            for &(low, high) in under {
                for piece in first..cut.len() {
                    let [p, q] = cut[piece].ends;
                    let [a, b] = [camera.units_of(p), camera.units_of(q)];
                    let Some((enters, leaves)) = crosses(a, b, low, high) else { continue };
                    let at = |t: f32| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                    match (enters > 0.0, leaves < 1.0) {
                        (true, true) => {
                            cut[piece].ends = [p, at(enters)];
                            cut.push(Line { ends: [at(leaves), q], ..line });
                        }
                        (true, false) => cut[piece].ends = [p, at(enters)],
                        (false, true) => cut[piece].ends = [at(leaves), q],
                        // all of it lies under the name
                        (false, false) => cut[piece].ends = [p, p],
                    }
                }
            }
        }
        cut.retain(|line| line.ends[0] != line.ends[1]);
        self.cut = std::mem::replace(&mut self.lines, cut);
    }

    /// The names there is room for, each under its dot: the middle's and the pointed one's
    /// always, the others as one comes nearer, the largest first.
    fn names(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        inks: &Inks,
        camera: Camera,
        lit: Option<u32>,
    ) -> Vec<Label> {
        let mut labels = Vec::new();
        let units = canvas.units();
        let mut taken = Taken::new(area.w, area.h, units);
        let mut had = std::mem::take(&mut self.named);
        had.resize(self.dots.len(), None);
        let place = |n: u32| {
            let at = camera.units_of(self.bodies[n as usize].at);
            (at, self.size(n).at(camera.zoom))
        };
        for &n in &self.seen {
            let (centre, radius) = place(n);
            taken.dot(n, centre, radius);
        }
        // nor over a line, where that can be helped
        // the faint ones lie everywhere, and a name may well lie on those
        for line in self.lines.iter().filter(|line| !line.faint) {
            taken.line(line.ends.map(|end| camera.units_of(end)));
        }
        // most of a great many are far too small for a name
        let named = |&n: &u32| {
            let dot = &self.dots[n as usize];
            Some(n) == lit
                || n == 0
                || self.near == Some(dot.parent)
                || self.cut_coarse
                || dot.path.len() == 1 && dot.shape == Shape::Folder
                || place(n).1 >= 3.0
        };
        let mut order: Vec<u32> = self.seen.iter().copied().filter(named).collect();
        order.sort_by_key(|&n| {
            let dot = &self.dots[n as usize];
            let large = dot.path.len() == 1 && dot.shape == Shape::Folder;
            (n != 0, had[n as usize].is_none(), Some(n) != lit, !large, std::cmp::Reverse(dot.size))
        });
        // the frames that still stand where they stood are taken before any is looked for, so
        // that none takes the place of another
        let mut kept: Vec<Option<(Point, [[f32; 2]; 2])>> = vec![None; order.len()];
        for (kept, &n) in kept.iter_mut().zip(&order) {
            let Some((dx, dy)) = had[n as usize] else { continue };
            let aim = self.aim(n, place, units);
            let at = units.cell(aim.centre);
            let corner = Point::new(at.x + dx, at.y + dy);
            if let Some((_, leader)) = self.fits(&taken, &aim, corner) {
                taken.frame(aim.edges(units, corner));
                taken.leader(&leader, n);
                *kept = Some((corner, leader));
            }
        }
        let (mut looked, mut missed) = (0, 0);
        for (rank, n) in order.into_iter().enumerate() {
            // no more names than the chart could hold
            if labels.len() >= area.h as usize * 3 {
                break;
            }
            let (_, radius) = place(n);
            let must = Some(n) == lit || n == 0;
            let mut shown = ((radius - 3.0) / 1.4).clamp(0.0, 1.0);
            // what the middle holds itself is named where there is room
            let dot = &self.dots[n as usize];
            let top = if self.cut_coarse {
                rank <= NAMED
            } else {
                dot.path.len() == 1 && (dot.shape == Shape::Folder || radius >= 1.5)
            };
            let top = top && dot.shape != Shape::Rest;
            if top {
                shown = 1.0;
            }
            if must {
                shown = 1.0;
            } else if self.near.is_some_and(|near| self.dots[n as usize].parent == near) {
                shown = shown.max(self.fade);
            }
            // at rest a name can be read or is left out
            if shown < 0.5 {
                continue;
            }
            shown = shown.max(0.85);
            if !must && !self.stays(n) {
                shown *= 1.0 - 0.6 * self.fade;
            }
            let aim = self.aim(n, place, units);
            // what was named stays so, coming nearer only adds, and the large folders belong to
            // the first look: for those it is looked further
            let large = top && dot.shape == Shape::Folder;
            let stays = must || large || had[n as usize].is_some();
            let found = kept[rank].or_else(|| {
                if missed >= MISSES && !must {
                    return None;
                }
                looked += 1;
                let found = self
                    .room_for(&taken, &aim, 1, true)
                    .or_else(|| stays.then(|| self.room_for(&taken, &aim, 2, true))?)
                    // the line to it may then cross a dot, the frame itself never
                    .or_else(|| stays.then(|| self.room_for(&taken, &aim, 3, false))?)
                    // seen so near that its ring fills the chart: the frame stands in it
                    .or_else(|| stays.then(|| taken.within(&aim))?);
                if let Some((corner, leader)) = found {
                    taken.frame(aim.edges(units, corner));
                    taken.leader(&leader, n);
                } else {
                    missed += 1;
                }
                found
            });
            let Some((corner, leader)) = found else { continue };
            let text = Rect::new(corner.x, corner.y, aim.size, 1);
            let ink = if Some(n) == lit {
                inks.title
            } else if must || top {
                inks.text
            } else {
                inks.dim
            };
            let fg = inks.faint.faded(ink, shown);
            let hue = inks.of[n as usize];
            let border = match Some(n) == lit {
                true => hue.mix(inks.text.to_rgb(), 0.35),
                false => hue.mix(inks.ground, 0.35 + 0.5 * (1.0 - shown)),
            };
            // braille has no frame's line, so its ground says whose the name is
            let tint = if self.cut_coarse { 0.22 } else { 0.08 };
            // a grey folder's own hue would leave no ground at all
            let bg = inks.ground.mix(hue.mix(inks.text.to_rgb(), 0.25).to_rgb(), tint);
            let style = TextStyle { fg, bg, bold: must };
            let edges = aim.edges(units, corner);
            labels.push(Label { dot: n, text, edges, border, style, leader });
        }
        // places found while the web is still on its way would be odd ones to hold on to
        let resting = self.shift.is_none() && !self.loose;
        if resting {
            had.fill(None);
        }
        for label in labels.iter().filter(|_| resting) {
            let n = label.dot;
            let at = units.cell(place(n).0);
            had[n as usize] = Some((label.text.x - at.x, label.text.y - at.y));
        }
        self.named = had;
        #[cfg(test)]
        {
            self.searched += looked;
        }
        labels
    }

    /// What the frame of the name of `n` is looked for by; `place` has where a dot shows.
    fn aim(&self, n: u32, place: impl Fn(u32) -> ([f32; 2], f32), units: Units) -> Aim {
        let dot = &self.dots[n as usize];
        let (centre @ [x, y], radius) = place(n);
        let out = match n {
            0 => [0.0, -1.0],
            _ => {
                let from = place(dot.parent).0;
                [x - from[0], y - from[1]]
            }
        };
        let pad = pad(self.cut_coarse, units);
        Aim { dot: n, centre, radius, out, size: width::of_text(&dot.name), pad }
    }

    /// Whether a name may stand with its first cell at `corner`: how good a place that is, the
    /// less the better, and the line from the dot to its frame.
    fn fits(&self, taken: &Taken, aim: &Aim, corner: Point) -> Option<(f32, [[f32; 2]; 2])> {
        let (cost, leader) = taken.cost(aim, corner, FURTHEST * 2.0)?;
        taken.clear_way(&leader, aim, &self.dots, true).then_some((cost, leader))
    }

    /// The best place for a name, looking `far` times the usual way round. With `clear` its
    /// line runs through no other dot, if it can between those of what its own dot holds.
    fn room_for(
        &self,
        taken: &Taken,
        aim: &Aim,
        far: i32,
        clear: bool,
    ) -> Option<(Point, [[f32; 2]; 2])> {
        let [x, y] = taken.units.cells(aim.centre);
        let [rx, ry] = taken.units.cells([aim.radius, aim.radius]);
        let xs = (x - rx) as i32 - aim.size - BESIDE * far..=(x + rx) as i32 + BESIDE * far;
        let ys = (y - ry) as i32 - 1 - ABOVE * far..=(y + ry) as i32 + 1 + ABOVE * far;
        let mut places = Vec::new();
        for row in ys {
            for column in xs.clone() {
                let corner = Point::new(column, row);
                if let Some((cost, leader)) = taken.cost(aim, corner, FURTHEST * far as f32) {
                    places.push((cost, corner, leader));
                }
            }
        }
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        let first = |through_own: bool| {
            places.iter().find(|(_, _, leader)| {
                !clear || taken.clear_way(leader, aim, &self.dots, through_own)
            })
        };
        first(false).or_else(|| first(true)).map(|&(_, corner, leader)| (corner, leader))
    }

    /// The dot under a place of the chart, in units.
    pub(super) fn at(&self, units: [f32; 2]) -> Option<u32> {
        let camera = self.camera?;
        let within = |&&(_, low, high): &&(u32, [f32; 2], [f32; 2])| {
            (0..2).all(|axis| (low[axis]..high[axis]).contains(&units[axis]))
        };
        if let Some(&(n, ..)) = self.frames.iter().find(within) {
            return Some(n);
        }
        let far = |n: u32| {
            let [x, y] = camera.units_of(self.bodies[n as usize].at);
            (x - units[0]).hypot(y - units[1]) - self.size(n).at(camera.zoom)
        };
        let near = self.seen.iter().map(|&n| (n, far(n)));
        let near = near.filter(|&(_, far)| far <= 0.8);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(n, _)| n)
    }

    /// Looks to see whether anything moves or fades, and starts what has to.
    pub(super) fn prepare<A: App, E: 'static>(
        &mut self,
        cx: &mut Tree<'_, A, E>,
        pointed: Option<u32>,
    ) {
        if self.loose && self.camera.is_some() {
            self.loose = false;
            let (Packed { at: to, lined, crowded }, radii, camera) = self.places();
            let found = radii.into_iter().zip(lined).zip(crowded);
            for (body, ((radius, lined), crowded)) in self.bodies.iter_mut().zip(found) {
                (body.radius, body.lined, body.crowded) = (radius, lined, crowded);
            }
            let from = self.bodies.iter().map(|b| b.at).collect();
            self.all = Some(camera);
            let camera = self.camera.filter(|_| !self.moved).map(|now| [now, camera]);
            let duration = Duration::from_millis(350);
            let along = Transition { duration, easing: Easing::OutCubic, ..Transition::default() };
            let id = cx.animate(MOVE, 0.0, 1.0, along);
            self.shift = Some(Shift { id, from, to, camera });
        }
        if pointed != self.pointed {
            self.pointed = pointed;
            self.near = pointed.or(self.near);
            if let Some(id) = self.fading.take() {
                cx.cancel(id);
            }
            let duration = Duration::from_millis(140);
            let to = if pointed.is_some() { 1.0 } else { 0.0 };
            let along = Transition { duration, ..Transition::default() };
            self.fading = Some(cx.animate(FADE, self.fade, to, along));
        }
    }

    pub(super) fn animate(&mut self, key: u32, value: f32) {
        let between = |a: f32, b: f32| a + (b - a) * value;
        let camera = |from: Camera, to: Camera| Camera {
            x: between(from.x, to.x),
            y: between(from.y, to.y),
            zoom: between(from.zoom, to.zoom),
        };
        if key == FADE {
            self.fade = value;
            if value == 0.0 && self.pointed.is_none() {
                self.near = None;
            }
        } else if key == MOVE {
            let Some(shift) = &self.shift else { return };
            for ((body, from), to) in self.bodies.iter_mut().zip(&shift.from).zip(&shift.to) {
                body.at = [between(from[0], to[0]), between(from[1], to[1])];
            }
            if let Some([from, to]) = shift.camera.filter(|_| !self.moved) {
                self.camera = Some(camera(from, to));
            }
            if value >= 1.0 {
                self.shift = None;
            }
        } else if let Some((_, [from, to])) = self.glide {
            self.camera = Some(camera(from, to));
            if value >= 1.0 {
                self.glide = None;
            }
        }
    }

    fn look<A: App, E: 'static>(&mut self, cx: &mut Cx<'_, A, E>, to: Camera, over: u64) {
        let Some(from) = self.camera else { return };
        if let Some((id, _)) = self.glide.take() {
            cx.ui.cancel(id);
        }
        let duration = Duration::from_millis(over);
        let along = Transition { duration, easing: Easing::OutCubic, ..Transition::default() };
        let id = cx.ui.animate(GLIDE, 0.0, 1.0, along);
        self.glide = Some((id, [from, to]));
    }

    /// Nearer or further, what is at `at` staying there. True where that opened a gathered
    /// dot, and the dots are to be cut anew.
    pub(super) fn zoom<A: App, E: 'static>(
        &mut self,
        cx: &mut Cx<'_, A, E>,
        nearer: bool,
        at: [f32; 2],
    ) -> bool {
        let Some(camera) = self.camera else { return false };
        self.moved = true;
        let goal = self.glide.map_or(camera, |(_, [_, to])| to);
        let by = if nearer { WHEEL } else { 1.0 / WHEEL };
        let zoom = (goal.zoom * by).clamp(self.whole().zoom.min(0.05), MOST_ZOOM);
        self.look(cx, camera.zoomed(zoom, at), 160);
        let gathered = self.at(at).filter(|&n| self.size(n).at(zoom) >= OPENS);
        nearer && gathered.is_some_and(|n| self.open(n))
    }

    pub(super) fn zoom_middle<A: App, E: 'static>(
        &mut self,
        cx: &mut Cx<'_, A, E>,
        nearer: bool,
    ) -> bool {
        let middle = self.room.map(|side| side / 2.0);
        self.zoom(cx, nearer, middle)
    }

    pub(super) fn see_all<A: App, E: 'static>(&mut self, cx: &mut Cx<'_, A, E>) {
        let whole = self.whole();
        self.look(cx, whole, 350);
        self.moved = false;
    }

    /// Asks for more of the folder a gathered dot stands in. False where it has none to give:
    /// what is left was never listed.
    pub(super) fn open(&mut self, dot: u32) -> bool {
        let of = &self.dots[dot as usize];
        if of.shape != Shape::Rest {
            return false;
        }
        let parent = &self.dots[of.parent as usize];
        let (id, at) = (parent.id, of.parent);
        let drawn = self.dots.iter().filter(|d| d.parent == at && d.shape != Shape::Rest).count();
        let more = self.opened.get(&id).copied().unwrap_or(0);
        // what was cut off by the cap can be had; less than it was drawn
        let grain = self.grain();
        let cap = if at == 0 { grain.of_middle } else { grain.of_folder };
        if drawn < cap << (2 * more.min(8)) {
            return false;
        }
        self.opened.insert(id, more + 1);
        self.version = None;
        true
    }

    pub(super) fn press(&mut self, at: [f32; 2]) {
        let Some(camera) = self.camera else { return };
        self.press = Some(Press { dot: self.at(at), at, camera, moved: false });
    }

    /// Takes the page or the dot along. False where no press is being held.
    pub(super) fn drag<A: App, E: 'static>(&mut self, cx: &mut Cx<'_, A, E>, at: [f32; 2]) -> bool {
        let Some(press) = &mut self.press else { return false };
        let by = [at[0] - press.at[0], at[1] - press.at[1]];
        press.moved |= by[0].hypot(by[1]) > 1.5;
        let press = *press;
        if !press.moved {
            return true;
        }
        if let Some((id, _)) = self.glide.take() {
            cx.ui.cancel(id);
        }
        self.moved = true;
        // the middle stays where it is: taking it takes the page
        match press.dot.filter(|&n| n > 0) {
            None => {
                let from = press.camera;
                self.camera = Some(Camera { x: from.x + by[0], y: from.y + by[1], ..from });
            }
            Some(dot) => {
                if let Some(camera) = self.camera {
                    // what lies in it goes along
                    if let Some(shift) = self.shift.take() {
                        cx.ui.cancel(shift.id);
                    }
                    let to = camera.point_at(at);
                    let was = self.bodies[dot as usize].at;
                    let mut along = vec![false; self.dots.len()];
                    for n in dot as usize..self.dots.len() {
                        along[n] = n == dot as usize || along[self.dots[n].parent as usize];
                        if along[n] {
                            let at = &mut self.bodies[n].at;
                            *at = [at[0] + to[0] - was[0], at[1] + to[1] - was[1]];
                        }
                    }
                }
            }
        }
        cx.ui.repaint();
        true
    }

    /// The dot a press and release took, if that was a click and no drag.
    pub(super) fn release(&mut self) -> Option<u32> {
        let press = self.press.take()?;
        press.dot.filter(|_| !press.moved)
    }

    /// The cells of the chart that a dot covers, its lit ring with it.
    pub(super) fn cells(&self, dot: u32) -> Option<Rect> {
        let camera = self.camera?;
        let [x, y] = camera.units_of(self.bodies.get(dot as usize)?.at);
        let reach = self.size(dot).at(camera.zoom) + 1.5;
        if self.column <= 0.0 || self.row <= 0.0 {
            return None;
        }
        let [left, right] = [x - reach, x + reach].map(|x| x / self.column);
        let [top, bottom] = [y - reach, y + reach].map(|y| y / self.row);
        let (left, top) = (left.floor() as i32, top.floor() as i32);
        Some(Rect::new(left, top, right.ceil() as i32 - left, bottom.ceil() as i32 - top))
    }

    /// The cells of the chart that the frame of the name of `dot` touches, where one is painted.
    pub(super) fn frame_cells(&self, dot: u32) -> Option<Rect> {
        let &(_, low, high) = self.frames.iter().find(|&&(framed, ..)| framed == dot)?;
        let (left, top) = (low[0] / self.column, low[1] / self.row);
        let (left, top) = (left.floor() as i32, top.floor() as i32);
        let right = (high[0] / self.column).ceil() as i32;
        let bottom = (high[1] / self.row).ceil() as i32;
        Some(Rect::new(left, top, right - left, bottom - top))
    }

    /// How high a row of the chart was when last painted, in units.
    pub(super) fn row(&self) -> f32 {
        self.row
    }

    pub(super) fn is_pressed(&self) -> bool {
        self.press.is_some()
    }
}

// what a grain of the chart has: nothing, a line, a dot, or a name
const FREE: u8 = 0;
const LINE: u8 = 1;
const DOT: u8 = 2;
const NAME: u8 = 3;

/// The dot a name's frame is looked for, and how large the frame is.
struct Aim {
    dot: u32,
    /// In units, as `radius` and `pad`.
    centre: [f32; 2],
    radius: f32,
    /// The way that leads off from the dot's folder.
    out: [f32; 2],
    /// The name's width in cells, and what the frame reaches beyond it.
    size: i32,
    pad: [f32; 2],
}

impl Aim {
    /// Where the frame's edges run, with the name's first cell at `corner`.
    fn edges(&self, units: Units, corner: Point) -> ([f32; 2], [f32; 2]) {
        let [x, y] = units.of(corner.x, corner.y);
        let [w, h] = units.of(self.size, 1);
        let [px, py] = self.pad;
        ([x - px, y - py], [x + w + px, y + h + py])
    }
}

/// What the chart has where, in grains a unit wide and a quarter of a row high, which are
/// braille's dots: a line, a dot and whose, or a name.
struct Taken {
    cells: Vec<u8>,
    owner: Vec<u32>,
    width: i32,
    units: Units,
}

impl Taken {
    fn new(columns: i32, rows: i32, units: Units) -> Self {
        let width = columns.max(0) * 2;
        let cells = (width * rows.max(0) * 4) as usize;
        Self { cells: vec![FREE; cells], owner: vec![0; cells], width, units }
    }

    fn height(&self) -> i32 {
        self.cells.len() as i32 / self.width.max(1)
    }

    /// The grain that `units` lie in.
    fn grain(&self, [x, y]: [f32; 2]) -> Point {
        Point::new(x.floor() as i32, (y * 4.0 / self.units.row).floor() as i32)
    }

    /// The grains of a row from `x` on, as many as lie inside: any numbers will do.
    fn row(&self, x: i32, y: i32, columns: i32) -> std::ops::Range<usize> {
        if !(0..self.height()).contains(&y) {
            return 0..0;
        }
        let from = x.clamp(0, self.width);
        let to = x.saturating_add(columns).clamp(from, self.width);
        (y * self.width + from) as usize..(y * self.width + to) as usize
    }

    /// Takes the grains a dot reaches into.
    fn dot(&mut self, owner: u32, [x, y]: [f32; 2], radius: f32) {
        let high = self.units.row / 4.0;
        let first = self.grain([x, y - radius]).y.max(0);
        let last = self.grain([x, y + radius]).y.min(self.height() - 1);
        for row in first..=last {
            let top = row as f32 * high;
            let off = (top - y).max(y - top - high).max(0.0);
            let half = (radius * radius - off * off).max(0.0).sqrt();
            let from = (x - half).floor() as i32;
            let columns = ((x + half).floor() as i32).saturating_sub(from).saturating_add(1);
            for at in self.row(from, row, columns) {
                if self.cells[at] < DOT {
                    (self.cells[at], self.owner[at]) = (DOT, owner);
                }
            }
        }
    }

    fn line(&mut self, [a, b]: [[f32; 2]; 2]) {
        let steps = (a[0] - b[0]).hypot(a[1] - b[1]).ceil().clamp(1.0, 1024.0) as u32;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let grain = self.grain([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            for at in self.row(grain.x, grain.y, 1) {
                self.cells[at] = self.cells[at].max(LINE);
            }
        }
    }

    /// The grains between these edges, and `more` around them: from and to, across and down.
    fn between(&self, (low, high): ([f32; 2], [f32; 2]), more: i32) -> (Point, Point) {
        // the edges lie between grains, but for what floats add
        let down = 4.0 / self.units.row;
        let from = Point::new(low[0].round() as i32 - more, (low[1] * down).round() as i32 - more);
        let to = Point::new(high[0].round() as i32 + more, (high[1] * down).round() as i32 + more);
        (from, to)
    }

    fn has_name(&self, (from, to): (Point, Point)) -> bool {
        (from.y..to.y).any(|y| self.cells[self.row(from.x, y, to.x - from.x)].contains(&NAME))
    }

    fn frame(&mut self, edges: ([f32; 2], [f32; 2])) {
        let (from, to) = self.between(edges, 0);
        for y in from.y..to.y {
            let grains = self.row(from.x, y, to.x - from.x);
            self.cells[grains].fill(NAME);
        }
    }

    /// The place in the middle of the dot itself, where it is large enough to hold the frame.
    fn within(&self, aim: &Aim) -> Option<(Point, [[f32; 2]; 2])> {
        let (low, high) = aim.edges(self.units, Point::new(0, 0));
        if (high[0] - low[0]).hypot(high[1] - low[1]) > 2.0 * aim.radius {
            return None;
        }
        let at = self.units.cell(aim.centre);
        let [columns, rows] = [self.width / 2, self.height() / 4];
        let corner = Point::new(
            (at.x - aim.size / 2).clamp(1, (columns - aim.size - 1).max(1)),
            at.y.clamp(1, (rows - 2).max(1)),
        );
        let free = !self.has_name(self.between(aim.edges(self.units, corner), 1));
        free.then_some((corner, [aim.centre; 2]))
    }

    fn leader(&mut self, leader: &[[f32; 2]; 2], owner: u32) {
        for grain in self.along(leader) {
            for at in self.row(grain.x, grain.y, 1) {
                if self.cells[at] < DOT {
                    (self.cells[at], self.owner[at]) = (DOT, owner);
                }
            }
        }
    }

    /// The grains a line runs through, short of the one it ends in, which is a frame's edge.
    fn along(&self, leader: &[[f32; 2]; 2]) -> impl Iterator<Item = Point> + use<> {
        let [a, b] = *leader;
        let steps = (a[0] - b[0]).hypot(a[1] - b[1]).ceil().clamp(1.0, 96.0) as u32;
        let down = 4.0 / self.units.row;
        let grain = move |[x, y]: [f32; 2]| Point::new(x.floor() as i32, (y * down).floor() as i32);
        let end = grain(b);
        (1..steps)
            .map(move |step| {
                let t = step as f32 / steps as f32;
                grain([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
            })
            .filter(move |&at| at != end)
    }

    /// How good a place for a name the one with its first cell at `corner` is, the less the
    /// better, and the line to its frame: none where that would lie on a dot or a name, or off
    /// the chart.
    fn cost(&self, aim: &Aim, corner: Point, furthest: f32) -> Option<(f32, [[f32; 2]; 2])> {
        let edges @ (low, high) = aim.edges(self.units, corner);
        let (from, to) = self.between(edges, 0);
        if from.x < 0 || from.y < 0 || to.x > self.width || to.y > self.height() {
            return None;
        }
        let [x, y] = aim.centre;
        let end = [x.clamp(low[0], high[0]), y.clamp(low[1], high[1])];
        let long = (end[0] - x).hypot(end[1] - y);
        let gap = long - aim.radius;
        if !(NEAREST..=furthest).contains(&gap) {
            return None;
        }
        let mut lines = 0;
        for row in from.y..to.y {
            for &has in &self.cells[self.row(from.x, row, to.x - from.x)] {
                match has {
                    FREE => {}
                    LINE => lines += 1,
                    _ => return None,
                }
            }
        }
        // and a grain between it and the next name
        if self.has_name(self.between(edges, 1)) {
            return None;
        }
        let start = [x + (end[0] - x) / long * aim.radius, y + (end[1] - y) / long * aim.radius];
        let middle = [(low[0] + high[0]) / 2.0 - x, (low[1] + high[1]) / 2.0 - y];
        let far = middle[0].hypot(middle[1]).max(f32::MIN_POSITIVE);
        let outward = aim.out[0].hypot(aim.out[1]).max(f32::MIN_POSITIVE);
        let toward = (middle[0] * aim.out[0] + middle[1] * aim.out[1]) / (far * outward);
        // short, off from its folder, the line from a side's middle, and on no line
        let over = (lines as f32 / 4.0).min(6.0);
        let cost = gap + 4.0 * (1.0 - toward) + 0.15 * (far - long) + 1.5 * over;
        Some((cost, [start, end]))
    }

    /// Whether the line to a frame runs through no name and no dot but its own, and with
    /// `through_own` those of what its own holds.
    fn clear_way(
        &self,
        leader: &[[f32; 2]; 2],
        aim: &Aim,
        dots: &[Dot],
        through_own: bool,
    ) -> bool {
        self.along(leader).all(|grain| {
            self.row(grain.x, grain.y, 1).all(|at| {
                let owner = self.owner[at];
                match self.cells[at] {
                    NAME => false,
                    DOT => {
                        owner == aim.dot || through_own && dots[owner as usize].parent == aim.dot
                    }
                    _ => true,
                }
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qxtui::core::{App, View, Widget};

    fn folder(name: &str, files: u32) -> Piece {
        let mut below: Vec<Piece> =
            (0..files).map(|n| Piece::file(format!("{name}{n}"), u64::from(files - n))).collect();
        for (key, piece) in (0..).zip(&mut below) {
            piece.key = key;
        }
        Piece::folder(name, below)
    }

    #[test]
    fn a_folder_draws_its_largest_and_the_rest_in_one_and_opens_more() {
        let middle = Piece::folder("r", vec![folder("f", 500)]);
        let mut opened = HashMap::new();
        let dots = cut(&middle, &[], &opened, (&COARSE, COARSE.most), 0);
        assert_eq!(dots.len(), 1 + 1 + COARSE.of_folder + 1);
        let rest = dots.last().unwrap();
        assert_eq!((rest.shape, rest.smaller as usize), (Shape::Rest, 500 - COARSE.of_folder));
        assert_eq!(rest.path, [0, GATHERED]);
        assert_eq!(
            rest.size + dots[2..dots.len() - 1].iter().map(|d| d.size).sum::<u64>(),
            middle.size
        );
        opened.insert(dots[1].id, 1);
        assert_eq!(
            cut(&middle, &[], &opened, (&COARSE, COARSE.most), 0).len(),
            1 + 1 + COARSE.of_folder * 4 + 1
        );
    }

    #[test]
    fn where_there_are_pixels_every_file_is_a_dot() {
        let middle = Piece::folder("r", vec![folder("f", 3000), folder("g", 40)]);
        let dots = cut(&middle, &[], &HashMap::new(), (&FINE, FINE.most), 0);
        assert_eq!(dots.len(), 1 + 2 + 3040);
        assert!(dots.iter().all(|d| d.shape != Shape::Rest));
    }

    #[test]
    fn only_so_many_levels_are_shown_and_a_folder_at_the_edge_says_it_holds_more() {
        let deep = Piece::folder("b", vec![folder("c", 2)]);
        let empty = Piece::folder("e", Vec::new());
        let middle = Piece::folder("r", vec![Piece::folder("a", vec![deep, empty])]);
        let at = |depth| cut(&middle, &[], &HashMap::new(), (&FINE, FINE.most), depth);
        let seen: Vec<(String, bool)> = at(2).into_iter().map(|dot| (dot.name, dot.more)).collect();
        let want = [("r/", false), ("a/", false), ("b/", true), ("e/", false)];
        assert_eq!(seen, want.map(|(name, more)| (name.to_owned(), more)));
        assert_eq!(at(1).len(), 2);
        assert!(at(1)[1].more);
        let all = at(0);
        assert_eq!(all.len(), 7);
        assert!(all.iter().all(|dot| !dot.more));
        // the same dot whatever the depth, so that it keeps its place
        assert_eq!(at(2)[2].id, all[2].id);
    }

    #[test]
    fn a_great_many_keep_the_charts_size_while_placed_beside_the_window_and_after() {
        let folders = (0..25).map(|n| folder(&format!("f{n}"), 2_000));
        let middle = Piece::folder("r", folders.collect());
        let seen = Graph { room: [92.0, 104.0], row: 4.0, column: 2.0, ..Graph::default() };
        // as the thread beside the window makes it
        let mut graph = seen.afresh().expect("the size is known");
        graph.sync(&middle, &[], 0, 46 * 26);
        graph.settle();
        assert!(graph.dots.len() > MANY);
        assert_eq!(graph.room, seen.room);
        for room in [[92.0, 104.0], [240.0, 224.0], [20.0, 16.0], [92.0, 104.0]] {
            graph.shape_to(room);
            let c = graph.camera.expect("placed");
            assert!([c.x, c.y].iter().all(|v| v.abs() < 1e6), "{room:?} {c:?}");
            assert!((0.001..=MOST_ZOOM).contains(&c.zoom), "{room:?} {c:?}");
            assert_eq!(graph.room, room);
        }
    }

    #[test]
    fn the_whole_disk_is_named_with_one_stroke() {
        let mut graph = Graph { room: [92.0, 104.0], row: 4.0, column: 2.0, ..Graph::default() };
        graph.sync(&Piece::folder("/", vec![folder("home", 3)]), &[], 0, 46 * 26);
        let names: Vec<&str> = graph.dots.iter().map(|dot| dot.name.as_str()).collect();
        assert!(names.contains(&"/") && names.contains(&"home/"), "{names:?}");
    }

    #[test]
    fn a_frame_lies_on_no_dot_and_no_other_frame() {
        let units = Units { row: 4.0 };
        let mut taken = Taken::new(46, 12, units);
        for x in [f32::MIN, -5.0, 92.0, f32::MAX] {
            for y in [f32::MIN, 0.0, 8.0, f32::MAX] {
                taken.dot(1, [x, y], 7.0);
                taken.line([[x, y], [y, x]]);
            }
        }
        let aim = Aim {
            dot: 0,
            centre: [40.0, 24.0],
            radius: 3.0,
            out: [1.0, 0.0],
            size: 7,
            pad: pad(false, units),
        };
        let at = |taken: &Taken, x, y| taken.cost(&aim, Point::new(x, y), FURTHEST);
        assert!(at(&taken, 26, 5).is_some());
        // off the chart, on the dot and too far off
        assert!(at(&taken, 40, 5).is_none() && at(&taken, 17, 5).is_none());
        assert!(at(&taken, 1, 1).is_none());
        // a dot a quarter of a row above the text is under the frame, half a row above not
        taken.dot(1, [54.0, 18.4], 0.3);
        assert!(at(&taken, 26, 5).is_some());
        taken.dot(1, [54.0, 19.5], 0.3);
        assert!(at(&taken, 26, 5).is_none());
        taken.frame(aim.edges(units, Point::new(14, 2)));
        assert!(at(&taken, 16, 3).is_none() && at(&taken, 22, 2).is_none());
    }

    #[test]
    fn a_dot_keeps_its_name_when_its_folder_goes_to_the_middle() {
        let mut inner = folder("in", 3);
        inner.key = 7;
        let middle = Piece::folder("r", vec![inner.clone()]);
        let outer = cut(&middle, &[], &HashMap::new(), (&FINE, FINE.most), 0);
        let entered = cut(&inner, &[7], &HashMap::new(), (&FINE, FINE.most), 0);
        let ids = |dots: &[Dot]| dots.iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!(ids(&outer)[1..], ids(&entered));
    }

    /// Paints nothing but looks at a graph from nearer and nearer, holding what each look shows
    /// against the one before.
    struct Nearer {
        graph: Graph,
        faint: usize,
        wrong: Vec<String>,
    }

    struct Nothing;

    impl App for Nothing {
        type Msg = ();

        fn update(&mut self, _ui: &mut qxtui::core::Ui<Self>, _msg: ()) {}
    }

    impl Widget<Nothing> for Nearer {
        type Event = ();

        fn paint(&mut self, _cx: &View<'_, Nothing>, canvas: &mut Canvas<'_>) {
            let area = Rect::new(0, 0, 100, 40);
            let ink = Color::rgb(200, 200, 200);
            let of = vec![ink; self.graph.dots.len()];
            let [panel, ground, text, dim, title, accent, faint] = [ink; 7];
            let inks = Inks { panel, ground, text, dim, title, accent, faint, of };
            self.graph.measure(canvas, area);
            let units = canvas.units();
            self.graph.room = units.of(area.w, area.h);
            self.graph.settle();
            let whole = self.graph.camera.expect("placed");
            let [w, h] = self.graph.room;
            // toward the middle, toward a corner and toward a branch
            let branch = whole.units_of(self.graph.bodies[1].at);
            for toward in [[w / 2.0, h / 2.0], [w * 0.1, h * 0.2], branch] {
                let held = whole.point_at(toward);
                let mut before: (Vec<u32>, Vec<u32>) = Default::default();
                for step in 0..24 {
                    let zoom = whole.zoom * 1.15f32.powi(step);
                    let camera = Camera::with(held, toward, zoom);
                    self.graph.camera = Some(camera);
                    self.graph.lay(None);
                    let shown: Vec<bool> = (self.graph.bodies.iter())
                        .map(|body| {
                            let [x, y] = camera.units_of(body.at);
                            (0.0..=w).contains(&x) && (0.0..=h).contains(&y)
                        })
                        .collect();
                    let inside = |n: u32| shown[n as usize];
                    let mut lined: Vec<u32> =
                        self.graph.lines.iter().map(|l| self.graph.seen[l.of as usize]).collect();
                    lined.sort_unstable();
                    self.faint += self.graph.lines.iter().filter(|l| l.faint).count();
                    for n in 1..self.graph.dots.len() as u32 {
                        // a dot lies clear of its folder, so it has a line to show
                        if self.graph.seen.contains(&n) && inside(n) && !lined.contains(&n) {
                            self.wrong.push(format!("zoom {step}: {n} has no line"));
                        }
                    }
                    let mut named: Vec<u32> = self
                        .graph
                        .names(canvas, area, &inks, camera, None)
                        .iter()
                        .map(|label| label.dot)
                        .collect();
                    named.sort_unstable();
                    for (what, was, is) in
                        [("line", &before.0, &lined), ("name", &before.1, &named)]
                    {
                        for &n in was.iter().filter(|&&n| inside(n)) {
                            if !is.contains(&n) {
                                let name = &self.graph.dots[n as usize].name;
                                self.wrong.push(format!("zoom {step}: the {what} of {name} left"));
                            }
                        }
                    }
                    before = (lined, named);
                }
            }
        }
    }

    #[test]
    fn coming_nearer_only_adds_and_every_dot_in_view_has_its_line() {
        // more folders in the middle than stand around it on their own, and folders in them
        let many = (0..40).map(|n| {
            let below = (0..n % 7).map(|m| folder(&format!("s{n}-{m}"), 1 + m * 5)).collect();
            Piece::folder(format!("folder {n}"), below)
        });
        let mut below: Vec<Piece> = many.chain([folder("files", 200)]).collect();
        for (key, piece) in (0..).zip(&mut below) {
            piece.key = key;
        }
        let tree = Piece::folder("r", below);
        for coarse in [false, true] {
            let mut graph = Graph { coarse, cut_coarse: coarse, ..Graph::default() };
            graph.sync(&tree, &[], 0, 100 * 40);
            let mut ui = qxtui::core::Ui::new(100, 40);
            let id = ui.root(Nearer { graph, faint: 0, wrong: Vec::new() });
            ui.frame(&mut Nothing, &mut Vec::new());
            let found = ui.get(id).expect("the root");
            assert!(coarse || found.faint > 0, "nothing crosses");
            let few = &found.wrong[..found.wrong.len().min(20)];
            assert!(few.is_empty(), "{} {few:#?}", found.wrong.len());
        }
    }

    #[test]
    fn a_new_cut_keeps_no_dot_numbers_and_no_whole_view_of_the_old() {
        let mut graph = Graph { room: [92.0, 104.0], row: 4.0, column: 2.0, ..Graph::default() };
        let folders = (0..30).map(|n| folder(&format!("f{n}"), 9)).collect();
        graph.sync(&Piece::folder("r", folders), &[], 0, 46 * 26);
        graph.settle();
        let camera = graph.camera.expect("placed");
        let places: Vec<[f32; 2]> = graph.bodies.iter().map(|b| camera.units_of(b.at)).collect();
        graph.sync(&Piece::folder("r", vec![folder("one", 1)]), &[], 1, 46 * 26);
        for at in places {
            assert_eq!(graph.at(at), None);
        }
        assert_eq!(graph.whole(), graph.places().2);
    }

    /// Looks for the names once, as a paint in pixels does.
    struct Named {
        graph: Graph,
        names: usize,
    }

    impl Widget<Nothing> for Named {
        type Event = ();

        fn paint(&mut self, _cx: &View<'_, Nothing>, canvas: &mut Canvas<'_>) {
            let area = Rect::new(0, 0, 120, 40);
            let ink = Color::rgb(200, 200, 200);
            let of = vec![ink; self.graph.dots.len()];
            let [panel, ground, text, dim, title, accent, faint] = [ink; 7];
            let inks = Inks { panel, ground, text, dim, title, accent, faint, of };
            let units = canvas.units();
            self.graph.room = units.of(area.w, area.h);
            (self.graph.row, self.graph.column) = (units.row, units.of(1, 0)[0]);
            self.graph.settle();
            let camera = self.graph.camera.expect("placed");
            self.names = self.graph.names(canvas, area, &inks, camera, None).len();
        }
    }

    #[test]
    fn thousands_of_folders_without_room_for_a_name_are_not_each_looked_for() {
        let folders = (0..3000).map(|n| folder(&format!("package-{n}"), 2)).collect();
        let mut graph = Graph { depth: 1, ..Graph::default() };
        graph.sync(&Piece::folder("r", folders), &[], 0, 120 * 40);
        let mut ui = qxtui::core::Ui::new(120, 40);
        let id = ui.root(Named { graph, names: 0 });
        ui.frame(&mut Nothing, &mut Vec::new());
        let found = ui.get(id).expect("the root");
        assert!(found.graph.dots.len() > 1000, "{}", found.graph.dots.len());
        // the middle's own is looked for whatever has been missed
        let most = found.names + MISSES + 1;
        assert!(found.graph.searched <= most, "{} searched, {most}", found.graph.searched);
    }

    #[test]
    fn a_name_on_a_line_makes_a_gap_and_both_sides_stay() {
        let line = Line { of: 0, ends: [[0.0, 0.0], [10.0, 0.0]], faint: false };
        let mut graph = Graph { lines: vec![line], ..Graph::default() };
        let camera = Camera::with([0.0; 2], [0.0; 2], 1.0);
        let under = [([2.0, -1.0], [3.0, 1.0]), ([6.0, -1.0], [8.0, 1.0])];
        graph.cut_lines(camera, &under);
        let mut ends: Vec<[f32; 2]> =
            graph.lines.iter().map(|line| [line.ends[0][0], line.ends[1][0]]).collect();
        ends.sort_by(|a, b| a[0].total_cmp(&b[0]));
        assert_eq!(ends, [[0.0, 2.0], [3.0, 6.0], [8.0, 10.0]]);
    }
}
