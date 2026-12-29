//! The equalizer: how loud an output plays each part of what is heard, as
//! curves of eight bands. Some curves come with xiq, others the user drew; each
//! output has its own choice of them, and plays it whichever output is the
//! default. What a curve does to sound is worked out here as PipeWire works
//! it out, so what is drawn is what is heard; `device` has PipeWire do it, and
//! `store` remembers.

use std::collections::BTreeMap;
use std::path::PathBuf;

use device::Worker;

mod device;
mod store;

pub const BANDS: usize = 8;
/// What a band can be: where it is, how far up or down, and how narrow.
pub const HZ: (f32, f32) = (20.0, 20_000.0);
pub const DB: f32 = 12.0;
pub const Q: (f32, f32) = (0.3, 6.0);
/// As long as a curve's name gets.
pub const LETTERS: usize = 18;
/// As many as the user can draw.
const MOST: usize = 64;
/// The user's curves are numbered from here on.
const OWN: u32 = 100;
/// The rate the curves are worked out for; at others they only differ at the
/// very top.
const RATE: f64 = 48_000.0;

/// One part of a curve. The first and the last raise or lower all below and
/// all above them, those between what is around them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub hz: f32,
    pub db: f32,
    pub q: f32,
}

pub type Bands = [Band; BANDS];

const PLACES: [f32; BANDS] = [80.0, 160.0, 320.0, 640.0, 1300.0, 2500.0, 5000.0, 10_000.0];

/// The bands where they are to begin with, that far up or down: those between
/// `q` narrow, the first and the last `ends`.
const fn bands(db: [f32; BANDS], q: f32, ends: f32) -> Bands {
    let mut all = [Band { hz: 0.0, db: 0.0, q: ends }; BANDS];
    let mut i = 0;
    while i < BANDS {
        (all[i].hz, all[i].db) = (PLACES[i], db[i]);
        if i > 0 && i < BANDS - 1 {
            all[i].q = q;
        }
        i += 1;
    }
    all
}

/// Changes nothing.
pub const FLAT: Bands = bands([0.0; BANDS], 1.0, 0.7);

/// (Wide bands make one smooth line.)
const fn smooth(db: [f32; BANDS]) -> Bands {
    bands(db, 0.6, 0.6)
}

/// Those that come with xiq. The user's choice is remembered by the number: it
/// stays the same.
const BUILT_IN: [(u32, &str, Bands); 8] = [
    (1, "Bass", smooth([6.5, 4.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0])),
    (2, "Warm", smooth([3.5, 2.0, 0.0, 0.0, -0.5, -0.5, -2.0, -3.5])),
    (3, "Smile", smooth([5.5, 2.0, -0.5, -1.0, -1.5, -1.0, 2.5, 5.0])),
    (4, "Bright", smooth([-1.0, -0.5, 0.0, 0.0, 0.0, 0.0, 2.5, 5.5])),
    (5, "Voice", smooth([-7.0, -2.0, 0.0, 0.0, 1.5, 2.5, 1.0, -1.0])),
    (6, "Footsteps", smooth([-6.5, -3.0, 0.0, 0.0, 0.5, 3.5, 3.0, 0.0])),
    (7, "Soft", smooth([1.0, 0.5, 0.0, 0.0, 0.0, -1.5, -2.5, -2.5])),
    (8, "Laptop", smooth([-9.0, 2.0, 2.0, -1.0, -0.5, 1.0, 0.5, -0.5])),
];

/// What a band does to sound: over what came in, what comes out.
struct Filter {
    over: [f64; 3],
    under: [f64; 3],
}

impl Filter {
    /// As PipeWire works out the band at `i` (the cookbook all equalizers go
    /// by).
    fn of(i: usize, band: Band) -> Self {
        let a = 10f64.powf(f64::from(band.db) / 40.0);
        let w = std::f64::consts::TAU * f64::from(band.hz) / RATE;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * f64::from(band.q));
        // A shelf above is one below with the sign of the cosine turned.
        let shelf = |cos: f64, turn: f64| {
            let s = 2.0 * a.sqrt() * alpha;
            let (more, less) = (a + 1.0, a - 1.0);
            Filter {
                over: [a * (more - less * cos + s), turn * 2.0 * a * (less - more * cos), a * (more - less * cos - s)],
                under: [more + less * cos + s, turn * -2.0 * (less + more * cos), more + less * cos - s],
            }
        };
        match i {
            0 => shelf(cos, 1.0),
            i if i == BANDS - 1 => shelf(-cos, -1.0),
            _ => Filter { over: [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], under: [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a] },
        }
    }

    /// How far up or down it brings a tone.
    fn db(&self, hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / RATE;
        let power = |c: &[f64; 3]| {
            let (re, im) = (c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos(), c[1] * w.sin() + c[2] * (2.0 * w).sin());
            re * re + im * im
        };
        10.0 * (power(&self.over) / power(&self.under)).log10()
    }
}

/// Where `hz` is on a graph, 0..=1: each octave has the same room.
pub fn place(hz: f32) -> f32 {
    ((hz / HZ.0).ln() / (HZ.1 / HZ.0).ln()).clamp(0.0, 1.0)
}

/// And what is at `place`.
pub fn hz_at(place: f32) -> f32 {
    HZ.0 * (HZ.1 / HZ.0).powf(place.clamp(0.0, 1.0))
}

/// How far up or down `count` tones across the graph are brought.
pub fn curve(bands: &Bands, count: usize) -> Vec<f32> {
    let filters: Vec<Filter> = bands.iter().enumerate().filter(|(_, b)| b.db != 0.0).map(|(i, b)| Filter::of(i, *b)).collect();
    across(count, |hz| filters.iter().map(|f| f.db(hz)).sum())
}

/// The same of the band at `i` alone.
pub fn band_curve(i: usize, band: Band, count: usize) -> Vec<f32> {
    let filter = Filter::of(i, band);
    across(count, |hz| filter.db(hz))
}

fn across(count: usize, db: impl Fn(f64) -> f64) -> Vec<f32> {
    let last = count.saturating_sub(1).max(1) as f32;
    (0..count).map(|i| db(f64::from(hz_at(i as f32 / last))) as f32).collect()
}

/// How much quieter all of it is played, in dB: as much as the curve's highest
/// point is up, or the loudest sounds would be cut off there.
pub fn quieter(bands: &Bands) -> f32 {
    curve(bands, 128).into_iter().fold(0.0, f32::max)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub id: u32,
    pub name: String,
    pub bands: Bands,
}

impl Curve {
    /// Whether the user drew it, and can change it.
    pub fn own(&self) -> bool {
        self.id >= OWN
    }
}

/// What an output plays.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Choice {
    on: bool,
    curve: u32,
}

/// The curves there are and what each output plays, as it is remembered.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    own: Vec<Curve>,
    /// By the names PipeWire has for them.
    outputs: BTreeMap<String, Choice>,
}

#[derive(Default)]
pub struct Equalizer {
    kept: Kept,
    /// Where that is. Without it (in tests) nothing is played either.
    path: Option<PathBuf>,
    unsaved: bool,
    worker: Option<Worker>,
}

impl Equalizer {
    /// As it was remembered; what was on is played again.
    pub fn load() -> Self {
        let path = crate::services::state::file("eq.json");
        let kept = path.as_deref().map(store::load).unwrap_or_default();
        let wishes = kept.wishes();
        let worker = (!wishes.is_empty()).then(|| Worker::start(wishes)).flatten();
        Self { kept, path, unsaved: false, worker }
    }

    /// The user's own, then those that come with xiq.
    pub fn curves(&self) -> impl Iterator<Item = Curve> + '_ {
        let built_in = BUILT_IN.iter().map(|&(id, name, bands)| Curve { id, name: name.into(), bands });
        self.kept.own.iter().cloned().chain(built_in)
    }

    pub fn curve(&self, id: u32) -> Option<Curve> {
        self.curves().find(|c| c.id == id)
    }

    /// Whether `output` is played through its curve, and which that is.
    pub fn of(&self, output: &str) -> (bool, Curve) {
        let choice = self.kept.outputs.get(output);
        let chosen = choice.and_then(|c| self.curve(c.curve));
        (choice.is_some_and(|c| c.on) && chosen.is_some(), chosen.unwrap_or_else(|| self.first()))
    }

    /// What is shown for an output none was chosen for yet.
    fn first(&self) -> Curve {
        let (id, name, bands) = BUILT_IN[0];
        Curve { id, name: name.into(), bands }
    }

    pub fn turn(&mut self, output: &str, on: bool) {
        let curve = self.of(output).1.id;
        self.choose(output, Choice { on, curve });
    }

    /// `output` plays that curve from now on.
    pub fn pick(&mut self, output: &str, curve: u32) {
        if self.curve(curve).is_some() {
            self.choose(output, Choice { on: true, curve });
        }
    }

    fn choose(&mut self, output: &str, choice: Choice) {
        // (No output has no name: there is nothing to play it.)
        if !output.is_empty() && self.kept.outputs.insert(output.into(), choice) != Some(choice) {
            self.changed();
            self.save();
        }
    }

    /// A curve of the user's own that starts as `from` is, or flat; none once
    /// there are too many.
    pub fn add(&mut self, from: Option<&Curve>) -> Option<u32> {
        if self.kept.own.len() >= MOST {
            return None;
        }
        let id = self.kept.own.iter().map(|c| c.id + 1).max().unwrap_or(OWN);
        let wanted = from.map_or("My curve", |c| c.name.as_str());
        let (name, bands) = (self.free_name(wanted), from.map_or(FLAT, |c| c.bands));
        self.kept.own.insert(0, Curve { id, name, bands });
        self.changed();
        self.save();
        Some(id)
    }

    /// `wanted`, with a number behind it if another has that name.
    fn free_name(&self, wanted: &str) -> String {
        let taken = |name: &str| self.curves().any(|c| c.name == name);
        let base = wanted.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
        let base = if base.is_empty() { wanted } else { base };
        if !taken(wanted) {
            return wanted.into();
        }
        let numbered = |n: usize| {
            let n = format!(" {n}");
            let kept: String = base.chars().take(LETTERS - n.len()).collect();
            format!("{}{n}", kept.trim_end())
        };
        (2..).map(numbered).find(|name| !taken(name)).unwrap_or_default()
    }

    /// Changes one of the user's, which is heard at once and saved later
    /// ([`Self::save`]): it may be one of many changes.
    pub fn change(&mut self, id: u32, how: impl FnOnce(&mut Bands)) {
        let Some(curve) = self.kept.own.iter_mut().find(|c| c.id == id) else { return };
        let was = curve.bands;
        how(&mut curve.bands);
        curve.bands = curve.bands.map(Band::within);
        if curve.bands != was {
            self.changed();
        }
    }

    pub fn rename(&mut self, id: u32, name: &str) {
        let name: String = name.trim().chars().take(LETTERS).collect();
        let Some(curve) = self.kept.own.iter_mut().find(|c| c.id == id && !name.is_empty()) else { return };
        curve.name = name;
        self.unsaved = true;
        self.save();
    }

    /// An output that played it plays none.
    pub fn delete(&mut self, id: u32) {
        let count = self.kept.own.len();
        self.kept.own.retain(|c| c.id != id);
        if self.kept.own.len() != count {
            self.kept.outputs.retain(|_, choice| choice.curve != id);
            self.changed();
            self.save();
        }
    }

    /// What is played follows what is chosen.
    fn changed(&mut self) {
        self.unsaved = true;
        let wishes = self.kept.wishes();
        if self.worker.is_none() && !wishes.is_empty() && self.path.is_some() {
            // (From nothing, for it to fade in.)
            self.worker = Worker::start(BTreeMap::new());
        }
        if let Some(worker) = &self.worker {
            worker.wish(wishes);
        }
    }

    /// Writes down what has changed since it last was, if anything.
    pub fn save(&mut self) {
        if !std::mem::take(&mut self.unsaved) {
            return;
        }
        let Some(path) = &self.path else { return };
        if let Err(e) = store::save(path, &self.kept) {
            eprintln!("xiq: {}: {e}", path.display());
        }
    }
}

impl Kept {
    /// What each output that is on is to play.
    fn wishes(&self) -> device::Wishes {
        let bands = |id: u32| {
            let own = self.own.iter().find(|c| c.id == id).map(|c| c.bands);
            own.or_else(|| BUILT_IN.iter().find(|b| b.0 == id).map(|b| b.2))
        };
        let on = self.outputs.iter().filter(|(_, c)| c.on);
        on.filter_map(|(name, c)| Some((name.clone(), bands(c.curve)?))).collect()
    }
}

impl Band {
    /// As it is, or as near to it as a band can be.
    fn within(self) -> Self {
        let near = |v: f32, (least, most): (f32, f32), other: f32| if v.is_finite() { v.clamp(least, most) } else { other };
        Self { hz: near(self.hz, HZ, 1000.0), db: near(self.db, (-DB, DB), 0.0), q: near(self.q, Q, 1.0) }
    }
}

#[cfg(test)]
mod tests;
