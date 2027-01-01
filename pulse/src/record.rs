//! The last day, as it was: every few seconds the machine's figures and those of its programs.
//!
//! One pulse at a time writes it, in a file for each hour that is only ever added to; any may
//! read it, also while it is written. What is older than a day goes with its file.

mod bytes;
mod tape;
mod write;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use crate::body::{Body, Cause, Moment, Pace, Traffic, UNKNOWN, Waiting, beats, rate};
use crate::game::Spell;
use crate::heart::Drive;
use crate::read::vitals::{Battery, Doing};
use crate::read::{Held, Memory};

pub use tape::Tape;
pub use write::Recorder;

/// Between two frames.
pub const EVERY: Duration = Duration::from_secs(5);
/// How long they are kept, in seconds.
pub const KEPT: f64 = 24.0 * 3600.0;
/// Frames further apart than this have a time between them that nobody recorded.
pub const GAP: f64 = 16.0;
/// What a file of it begins with, and how its name ends.
const MAGIC: &[u8] = b"pulse 1\n";
const ENDING: &str = "pulse";

/// The machine over the seconds before a moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// In seconds since 1970.
    pub at: f64,
    pub share: f32,
    pub threads: Vec<f32>,
    pub waiting: Waiting,
    pub memory: Memory,
    pub network: Pace,
    pub disk: Pace,
    /// Of the processor, in degrees.
    pub heat: Option<f32>,
    pub cards: Vec<(&'static str, Option<Doing>)>,
    pub battery: Option<Battery>,
    pub loads: Vec<Kept>,
    /// The games that were played.
    pub games: Vec<Spell>,
}

/// What is kept of a program.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub name: Arc<str>,
    pub share: f32,
    pub held: Held,
    /// How many processes it was, and the shares of the busiest.
    pub count: u32,
    pub parts: Vec<f32>,
    /// Nothing in frames from before pulse looked for it.
    pub traffic: Option<Traffic>,
}

impl Frame {
    pub fn of(body: &Body, at: f64) -> Self {
        let signs = &body.signs;
        // what did nothing and holds next to nothing would only fill the disk
        let told = body.loads.iter().filter(|l| l.share > 0.0002 || l.held.all() >= 1 << 20);
        let loads = told.map(|load| {
            let (name, count) = (load.name.clone(), load.count as u32);
            let (parts, traffic) = (load.busy.clone(), load.traffic);
            Kept { name, share: load.share, held: load.held, count, parts, traffic }
        });
        let played = body.games.iter().filter(|play| !play.away);
        Self {
            at,
            share: body.share,
            threads: body.threads.clone(),
            waiting: body.waiting,
            memory: body.memory,
            network: signs.network.now,
            disk: signs.disk.now,
            heat: signs.heat,
            cards: signs.cards.iter().map(|card| (card.maker, card.sign.now)).collect(),
            battery: signs.battery,
            loads: loads.collect(),
            games: played.map(|play| Spell::of(play, at, EVERY.as_secs_f64())).collect(),
        }
    }

    /// What the heart was driven by.
    pub fn drive(&self) -> Drive {
        let tall = self.threads.iter().copied().fold(0.0, f32::max);
        Drive { rate: rate(self.share), tall, uneven: self.waiting.worst().0.sqrt() }
    }

    /// What the graph of the past shows of it.
    pub fn moment(&self) -> Moment {
        let mut loads: Vec<&Kept> =
            self.loads.iter().filter(|l| beats(l.share) >= 1.0 && &*l.name != UNKNOWN).collect();
        loads.sort_by(|a, b| b.share.total_cmp(&a.share));
        let cause = |load: &&Kept| Cause { name: load.name.clone(), beats: beats(load.share) };
        Moment {
            at: self.at,
            rate: rate(self.share),
            uneven: self.waiting.worst().0,
            tall: self.threads.iter().copied().fold(0.0, f32::max),
            causes: loads.iter().take(3).map(cause).collect(),
            games: self.games.iter().map(|of| (of.name.clone(), of.stutter())).collect(),
        }
    }
}

/// The names in a file: each stands in it once, where it comes first.
#[derive(Default)]
struct Names {
    all: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, usize>,
}

struct Segment {
    bytes: Vec<u8>,
    names: Names,
}

/// All that is known of the last day, the oldest first.
#[derive(Default)]
pub struct Record {
    segments: Vec<Segment>,
    /// Where each frame is: its segment, and its place in there.
    places: Vec<(usize, usize)>,
    /// The same frames as the graph shows them.
    moments: Vec<Moment>,
    /// How many beats there had been by each.
    beats: Vec<f64>,
}

/// The one that is read while more comes in.
pub type Shared = Arc<RwLock<Record>>;

impl Record {
    pub fn moments(&self) -> &[Moment] {
        &self.moments
    }

    pub fn frame(&self, index: usize) -> Option<Frame> {
        let &(segment, offset) = self.places.get(index)?;
        let segment = self.segments.get(segment)?;
        bytes::frame(segment.bytes.get(offset..)?, &segment.names.all)
    }

    /// The frames after a time, `most` of them, the oldest first.
    pub fn after(&self, at: f64, most: usize) -> Vec<Frame> {
        let first = self.moments.partition_point(|moment| moment.at <= at);
        let end = (first + most).min(self.moments.len());
        (first..end).filter_map(|index| self.frame(index)).collect()
    }

    /// The first frame that ends at a time or later.
    pub fn index(&self, at: f64) -> usize {
        self.moments.partition_point(|moment| moment.at < at)
    }

    /// Takes in the bytes of a frame as they are in a file. One that is not later than those
    /// before it is left out: somebody set the clock back.
    fn add(&mut self, segment: usize, bytes: &[u8]) -> Option<Frame> {
        let own = &mut self.segments[segment];
        let frame = bytes::learn(bytes, &mut own.names)?;
        if self.moments.last().is_some_and(|last| last.at >= frame.at) {
            return None;
        }
        // for as long as nobody recorded there were none that one knows of
        let passed = self.moments.last().map_or(0.0, |last| frame.at - last.at);
        let passed = if passed > GAP { 0.0 } else { passed };
        let before = self.beats.last().copied().unwrap_or(0.0);
        self.beats.push(before + passed * f64::from(rate(frame.share)) / 60.0);
        self.places.push((segment, own.bytes.len()));
        own.bytes.extend_from_slice(bytes);
        self.moments.push(frame.moment());
        Some(frame)
    }

    fn begin(&mut self) -> usize {
        self.segments.push(Segment { bytes: Vec::new(), names: Names::default() });
        self.segments.len() - 1
    }

    /// Forgets the segments that are all older than a day before `now`. Answers how many.
    fn forget(&mut self, now: f64) -> usize {
        let mut gone = 0;
        while self.segments.len() > 1 {
            let frames = self.places.partition_point(|(segment, _)| *segment == 0);
            if self.moments[..frames].last().is_some_and(|last| last.at > now - KEPT) {
                break;
            }
            self.segments.remove(0);
            self.places.drain(..frames);
            self.moments.drain(..frames);
            self.beats.drain(..frames);
            self.places.iter_mut().for_each(|(segment, _)| *segment -= 1);
            gone += 1;
        }
        gone
    }
}

/// Where it is kept: `$XDG_STATE_HOME/pulse`, or what stands for it.
pub fn folder(variable: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |name| variable(name).filter(|path| path.starts_with('/')).map(PathBuf::from);
    let state = set("XDG_STATE_HOME").or_else(|| Some(set("HOME")?.join(".local/state")))?;
    Some(state.join("pulse"))
}

/// The files of it, the oldest first, with when each was begun, in seconds since 1970.
fn files(folder: &Path) -> Vec<(f64, PathBuf)> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let began = |path: &PathBuf| {
        let ours = path.extension()? == ENDING;
        let ms = path.file_stem()?.to_str()?.parse::<u64>().ok()?;
        ours.then_some(ms as f64 / 1000.0)
    };
    let mut files: Vec<_> = all.filter_map(|path| Some((began(&path)?, path))).collect();
    files.sort_by(|a, b| a.0.total_cmp(&b.0));
    files
}

/// Reads the files, and later what was added to them.
pub struct Reading {
    folder: PathBuf,
    record: Shared,
    /// Each file: when it was begun, its segment, and how far it has been read.
    known: Vec<(f64, usize, u64)>,
}

impl Reading {
    pub fn new(folder: PathBuf, record: Shared) -> Self {
        Self { folder, record, known: Vec::new() }
    }

    /// Takes in what is new, and hands each new frame to `each`, the oldest first.
    pub fn look(&mut self, now: f64, mut each: impl FnMut(&Frame)) -> io::Result<()> {
        for (began, path) in files(&self.folder) {
            if began < now - KEPT - 3600.0 {
                continue;
            }
            let known = self.known.iter().position(|(other, ..)| *other == began);
            let known = known.unwrap_or_else(|| {
                let segment = self.record.write().unwrap_or_else(PoisonError::into_inner).begin();
                self.known.push((began, segment, 0));
                self.known.len() - 1
            });
            let (_, segment, read) = self.known[known];
            let mut file = File::open(&path)?;
            if file.metadata()?.len() <= read {
                continue;
            }
            let mut fresh = Vec::new();
            file.seek(SeekFrom::Start(read))?;
            file.read_to_end(&mut fresh)?;
            let mut rest = &fresh[..];
            if read == 0 {
                match rest.strip_prefix(MAGIC) {
                    Some(frames) => rest = frames,
                    // written by a pulse that keeps it in another way
                    None => {
                        self.known[known].2 = u64::MAX;
                        continue;
                    }
                }
            }
            // the last one may be half written yet: it is read the next time
            while let Some((frame, after)) = bytes::cut(rest) {
                let mut record = self.record.write().unwrap_or_else(PoisonError::into_inner);
                let taken = record.add(segment, frame);
                drop(record);
                taken.iter().for_each(&mut each);
                rest = after;
            }
            self.known[known].2 = read + (fresh.len() - rest.len()) as u64;
        }
        let gone = self.record.write().unwrap_or_else(PoisonError::into_inner).forget(now);
        self.known.retain(|(_, segment, _)| *segment >= gone);
        self.known.iter_mut().for_each(|(_, segment, _)| *segment -= gone);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
