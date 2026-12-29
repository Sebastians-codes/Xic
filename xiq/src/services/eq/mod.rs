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

/// Bands of (Hz, dB, Q).
const fn each(of: [(f32, f32, f32); BANDS]) -> Bands {
    let mut all = FLAT;
    let mut i = 0;
    while i < BANDS {
        (all[i].hz, all[i].db, all[i].q) = of[i];
        i += 1;
    }
    all
}

/// Those that come with xiq, each by published numbers. The user's choice is
/// remembered by the number of the curve: it stays the same, and none is used
/// again (1 to 8 were).
///
/// "Harman" is what most listeners in Harman's tests of headphones had added to
/// a neutral one: 6.4 dB below 105 Hz, and 1.4 dB less above 2.5 kHz. "Low
/// volume" gives back what the ear loses at 60 phon of what was mixed at 80, by
/// the equal loudness contours of ISO 226. The others are the presets of
/// iTunes ("Vocals" its Vocal Booster, "Speech" its Spoken Word). Eight bands
/// were fitted to its ten sliders, and are within 0.01 dB of each: that is what
/// the crooked numbers are for.
const BUILT_IN: [(u32, &str, Bands); 16] = [
    (11, "Harman", each([(105.0, 6.4, 0.7), (160.0, 0.0, 1.0), (320.0, 0.0, 1.0), (640.0, 0.0, 1.0), (1300.0, 0.0, 1.0), (1900.0, 0.0, 1.0), (5000.0, 0.0, 1.0), (2500.0, -1.4, 0.7)])),
    (12, "Low volume", each([(62.666, 11.791, 0.418), (107.4, 1.807, 0.367), (243.17, 0.84, 0.549), (769.27, -0.252, 1.399), (1388.6, -0.298, 2.941), (1971.1, -0.441, 1.15), (5140.6, -0.85, 0.73), (11937.0, 6.03, 0.67)])),
    (13, "Bass boost", each([(51.101, 5.026, 0.713), (95.512, 3.139, 0.51), (261.01, 0.976, 0.713), (529.29, 0.552, 0.823), (861.01, -0.532, 1.107), (2126.3, -0.021, 0.985), (5142.3, -0.001, 0.794), (9997.5, 0.0, 0.805)])),
    (14, "Less bass", each([(51.101, -5.026, 0.713), (95.512, -3.139, 0.51), (261.01, -0.976, 0.713), (529.29, -0.552, 0.823), (861.01, 0.532, 1.107), (2126.3, 0.021, 0.985), (5142.3, 0.001, 0.794), (9997.5, 0.0, 0.805)])),
    (15, "Treble boost", each([(80.065, 0.0, 0.806), (153.82, -0.005, 0.723), (322.66, -0.059, 0.864), (574.44, -0.524, 1.228), (1132.2, 0.717, 0.627), (2420.4, 1.182, 0.618), (5623.7, 2.636, 0.535), (9606.4, 5.437, 0.626)])),
    (16, "Less treble", each([(80.067, 0.0, 0.806), (153.82, 0.005, 0.723), (322.66, 0.059, 0.864), (574.44, 0.524, 1.228), (1132.2, -0.717, 0.627), (2420.4, -1.182, 0.618), (5623.7, -2.636, 0.535), (9606.4, -5.437, 0.626)])),
    (17, "Vocals", each([(76.139, -0.728, 1.642), (128.25, -4.296, 0.6), (222.41, 1.645, 1.427), (407.84, 3.203, 0.746), (1117.9, 2.682, 0.583), (2456.1, 1.085, 0.81), (4353.4, 0.282, 1.065), (9935.0, -1.566, 0.745)])),
    (18, "Speech", each([(47.705, -3.293, 1.01), (87.901, -0.542, 1.059), (439.32, 1.537, 1.818), (648.53, 1.656, 1.369), (1008.8, 1.888, 0.997), (1854.2, 2.394, 0.665), (4474.7, 3.116, 0.479), (10752.0, -0.35, 1.584)])),
    (19, "Rock", each([(54.864, 4.751, 0.675), (99.606, 2.776, 0.538), (257.85, 0.772, 0.88), (481.92, -0.99, 0.731), (1094.1, -1.011, 1.033), (3556.9, 0.843, 0.891), (6013.8, 1.985, 0.607), (9265.1, 4.468, 0.626)])),
    (20, "Pop", each([(87.72, -1.73, 0.505), (216.27, 0.512, 1.32), (412.42, 2.059, 0.924), (649.22, 1.738, 0.685), (1172.4, 2.393, 0.894), (2277.9, 0.55, 1.09), (5623.0, -0.561, 0.623), (8510.4, -1.519, 0.622)])),
    (21, "Hip-Hop", each([(88.505, 4.921, 0.794), (183.94, 1.087, 1.879), (267.89, 3.126, 1.356), (468.27, -1.547, 1.333), (1085.3, -1.662, 1.004), (2012.9, 3.096, 0.922), (4845.4, -1.736, 0.487), (5448.7, 3.173, 0.906)])),
    (22, "Electronic", each([(96.055, 4.191, 0.79), (201.44, 0.72, 0.882), (400.18, -1.095, 1.318), (547.27, -2.459, 1.412), (971.03, 2.885, 1.119), (3060.8, 0.364, 1.714), (6822.5, 1.709, 1.097), (7918.8, 4.795, 0.668)])),
    (23, "Dance", each([(77.275, 2.024, 1.507), (103.9, 6.644, 0.712), (238.35, -2.767, 1.146), (688.34, 1.516, 0.636), (1774.1, 3.261, 0.673), (3943.2, 2.569, 0.59), (8475.2, 2.687, 1.172), (6952.2, -0.47, 1.765)])),
    (24, "R&B", each([(70.18, 0.814, 2.608), (86.169, 6.774, 0.811), (173.51, 1.94, 0.876), (481.66, -2.788, 0.759), (1113.5, -1.828, 1.188), (1796.4, 2.082, 0.996), (4802.0, 2.152, 0.475), (9449.4, 3.739, 0.6)])),
    (25, "Jazz", each([(82.439, 4.225, 0.627), (181.68, 0.705, 1.578), (271.65, 2.472, 1.299), (458.01, -1.744, 1.271), (1074.4, -1.638, 0.743), (2084.1, 0.394, 0.746), (6306.1, 1.689, 0.597), (9021.2, 3.742, 0.594)])),
    (26, "Classical", each([(53.547, 4.506, 0.67), (98.681, 2.527, 0.504), (276.18, 2.368, 1.005), (442.33, -2.42, 1.138), (1059.7, -1.515, 0.768), (3573.3, 0.867, 1.072), (5916.4, 1.717, 0.691), (8294.0, 3.742, 0.606)])),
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

/// How much each of [`LOUD`] tones across the graph adds to how loud music is:
/// as much as there is of it in recordings (each octave has 2 dB less than the
/// one below it, and little is under 60 Hz), as the ear weighs it by ITU-R
/// BS.1770, which streams and broadcasts are evened out by.
fn weights() -> &'static [f32] {
    static WEIGHTS: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    WEIGHTS.get_or_init(|| {
        let head = Filter { over: [1.53512485958697, -2.69169618940638, 1.19839281085285], under: [1.0, -1.69065929318241, 0.73248077421585] };
        let low = Filter { over: [1.0, -2.0, 1.0], under: [1.0, -1.99004745483398, 0.99007225036621] };
        let there = |hz: f64| -2.0 * (hz / 60.0).log2().abs() * if hz < 60.0 { 3.0 } else { 1.0 };
        across(LOUD, |hz| 10f64.powf((there(hz) + head.db(hz) + low.db(hz)) / 10.0))
    })
}
const LOUD: usize = 128;

/// How much quieter all of it is played, in dB, for music to be as loud as it
/// is without the curve. (One that only takes away is not made up for: there may
/// be no room, and whoever pulls all of it down wants it quieter.)
pub fn quieter(bands: &Bands) -> f32 {
    let (weights, curve) = (weights(), curve(bands, LOUD));
    let played: f32 = weights.iter().zip(curve).map(|(w, db)| w * 10f32.powf(db / 10.0)).sum();
    (10.0 * (played / weights.iter().sum::<f32>()).log10()).max(0.0)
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
