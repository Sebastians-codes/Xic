//! A file that is written while it is recorded. As it grows it is a
//! fragmented MP4, which players can read up to where it stops, so that a
//! recording cut short is not lost. At its end the fragments are declared one
//! block of data ([`Long::seal`]) and all that is in them is listed after it:
//! an ordinary MP4, which every program can move about in.
//!
//! Sound that is silent takes no room: it is all the one second of silence
//! at the beginning.

use std::time::Duration;

use super::{
    ALONE, BUILT_ON, Chunk, FRAME, Kind, Part, Refused, Sample, Sound, Track, movie, put, ticks,
    word,
};
use crate::sound::{Frame, silent};

/// Where the block of all data begins once it is one: until then a box that
/// says nothing stands there.
const SEAL: u64 = 24;

/// What the file is to say of a track of sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named<'a> {
    pub track: usize,
    pub name: &'a str,
    /// Heard unless others are asked for.
    pub on: bool,
}

/// How far everything was after a fragment.
#[derive(Clone, Debug)]
struct Mark {
    at: u64,
    pictures: usize,
    picture_chunks: usize,
    sound_chunks: usize,
    frames: u64,
}

pub struct Long {
    rate: u32,
    /// The file's length so far.
    at: u64,
    samples: Vec<Sample>,
    shown: Vec<u32>,
    /// All the ticks in `shown`.
    ticks: u64,
    pictures: Vec<Chunk>,
    /// For each track of sound, as many as there were fragments with any.
    sounds: Vec<Vec<Chunk>>,
    frames: u64,
    /// Where the second of silence is, once it is.
    silence: Option<u64>,
    marks: Vec<Mark>,
}

/// A part of a recording.
pub struct Fragment<'a> {
    pub pictures: &'a [Sample],
    /// The pictures, one after the other.
    pub bytes: &'a [u8],
    /// When the last of them stops being shown.
    pub until: Duration,
    /// Of each track, all of one length and a second at most.
    pub sounds: &'a [Vec<Frame>],
}

/// One track's in a fragment, `data` telling where from the fragment's start
/// its bytes are.
struct Run<'a> {
    track: u32,
    /// Ticks since the beginning.
    since: u64,
    data: u64,
    kind: RunOf<'a>,
}

#[derive(Clone, Copy)]
enum RunOf<'a> {
    Pictures(&'a [Sample], &'a [u32]),
    Sound(u32),
}

fn run(b: &mut Vec<u8>, run: &Run) {
    // Counted from this fragment's own start.
    put(b, b"tfhd", |b| word(b, &[0x02_0000, run.track]));
    put(b, b"tfdt", |b| {
        word(b, &[1 << 24]);
        b.extend(run.since.to_be_bytes());
    });
    put(b, b"trun", |b| match run.kind {
        RunOf::Pictures(samples, shown) => {
            word(b, &[0x0701, samples.len() as u32, run.data as u32]);
            for (sample, &shown) in samples.iter().zip(shown) {
                let kind = if sample.key { ALONE } else { BUILT_ON };
                word(b, &[shown, sample.length as u32, kind]);
            }
        }
        RunOf::Sound(frames) => word(b, &[1, frames, run.data as u32]),
    });
}

/// What is before a fragment's data, `data` bytes of it, with room for that.
fn head(number: u32, runs: &[Run], data: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(data as usize + 4096);
    // Its own length is part of where the data is.
    for _ in 0..2 {
        let head = out.len() as u64;
        out.clear();
        put(&mut out, b"moof", |b| {
            put(b, b"mfhd", |b| word(b, &[0, number]));
            for one in runs {
                let data = head + one.data;
                put(b, b"traf", |b| run(b, &Run { data, ..*one }));
            }
        });
        word(&mut out, &[data as u32 + 8]);
        out.extend_from_slice(b"mdat");
    }
    out
}

impl Long {
    /// Of pictures and `sounds` tracks of `rate` samples a second. Gives what
    /// the file begins with.
    pub fn begin(track: &Track, sounds: usize, rate: u32) -> (Self, Vec<u8>) {
        let mut file = Vec::with_capacity(8192);
        put(&mut file, b"ftyp", |b| {
            b.extend_from_slice(b"isom");
            word(b, &[0x200]);
            b.extend_from_slice(b"iso6mp41");
        });
        debug_assert_eq!(file.len() as u64, SEAL);
        put(&mut file, b"free", |b| word(b, &[0, 0]));
        let numbers: Vec<_> = (1..=sounds).map(|n| format!("Sound {n}")).collect();
        let empty = { numbers.iter() }.map(|name| Sound {
            name,
            rate,
            frames: 0,
        });
        let empty: Vec<_> = empty.collect();
        let pictures = Kind::Pictures {
            track,
            samples: &[],
            shown: &[],
        };
        let kinds = [pictures].into_iter();
        let kinds = kinds.chain(empty.iter().map(|sound| Kind::Sound { sound, on: true }));
        let parts = kinds.map(|kind| Part {
            kind,
            chunks: Vec::new(),
        });
        let parts: Vec<_> = parts.collect();
        put(&mut file, b"moov", |b| movie(b, &parts, true));
        let long = Long {
            rate,
            at: file.len() as u64,
            samples: Vec::new(),
            shown: Vec::new(),
            ticks: 0,
            pictures: Vec::new(),
            sounds: vec![Vec::new(); sounds],
            frames: 0,
            silence: None,
            marks: Vec::new(),
        };
        (long, file)
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The pictures' lengths in ticks, counted from the first ever so that
    /// what is rounded off never adds up.
    fn lengths(&self, new: &Fragment) -> Vec<u32> {
        let Some(first) = self.samples.first().or(new.pictures.first()) else {
            return Vec::new();
        };
        let since = |at: Duration| ticks(at.saturating_sub(first.at));
        let ends = new.pictures.iter().skip(1).map(|s| s.at);
        let mut last = self.ticks;
        let length = |end: Duration| {
            let end = since(end).max(last);
            let length = u32::try_from(end - last).unwrap_or(u32::MAX);
            last += u64::from(length);
            length
        };
        ends.chain([new.until])
            .take(new.pictures.len())
            .map(length)
            .collect()
    }

    /// Adds `new`: the bytes that follow in the file.
    pub fn add(&mut self, new: &Fragment) -> Vec<u8> {
        let shown = self.lengths(new);
        let frames = new.sounds.first().map_or(0, Vec::len);
        // What lies in the data, in this order: pictures, silence if it is
        // needed first, sounds that are to be heard.
        let quiet: Vec<bool> = new.sounds.iter().map(|s| silent(s)).collect();
        let hush = match self.silence {
            None if quiet.contains(&true) => self.rate as usize * FRAME as usize,
            _ => 0,
        };
        let loud = || new.sounds.iter().zip(&quiet).filter(|(_, quiet)| !**quiet);
        let each = (frames * FRAME as usize) as u64;
        let from_sounds = (new.bytes.len() + hush) as u64;
        let mut runs = Vec::new();
        if !new.pictures.is_empty() {
            runs.push(Run {
                track: 1,
                since: self.ticks,
                data: 0,
                kind: RunOf::Pictures(new.pictures, &shown),
            });
        }
        let heard = (0..).zip(&quiet).filter(|(_, quiet)| !**quiet);
        runs.extend(heard.zip(0..).map(|((track, _), nth)| Run {
            track: track + 2,
            since: self.frames,
            data: from_sounds + nth * each,
            kind: RunOf::Sound(frames as u32),
        }));
        let data = from_sounds + loud().count() as u64 * each;
        let mut out = head(self.marks.len() as u32 + 1, &runs, data);
        let begin = self.at + out.len() as u64;
        out.extend_from_slice(new.bytes);
        if hush > 0 {
            self.silence = Some(begin + new.bytes.len() as u64);
            out.resize(out.len() + hush, 0);
        }
        for (sound, _) in loud() {
            let samples = sound.iter().flatten();
            out.extend(samples.flat_map(|s| s.to_le_bytes()));
        }
        self.list(new, &shown, &quiet, (begin, begin + from_sounds));
        self.at += out.len() as u64;
        self.marks.push(Mark {
            at: self.at,
            pictures: self.samples.len(),
            picture_chunks: self.pictures.len(),
            sound_chunks: self.sounds.first().map_or(0, Vec::len),
            frames: self.frames,
        });
        out
    }

    /// Notes where all of `new` is: its pictures and its sounds from there on.
    fn list(&mut self, new: &Fragment, shown: &[u32], quiet: &[bool], from: (u64, u64)) {
        if !new.pictures.is_empty() {
            self.pictures.push(Chunk {
                offset: from.0,
                samples: new.pictures.len() as u32,
            });
            self.samples.extend_from_slice(new.pictures);
            self.shown.extend_from_slice(shown);
            self.ticks += shown.iter().map(|&t| u64::from(t)).sum::<u64>();
        }
        let samples = new.sounds.first().map_or(0, Vec::len) as u32;
        if samples == 0 {
            return;
        }
        let mut loud = from.1;
        for (chunks, &quiet) in self.sounds.iter_mut().zip(quiet) {
            let offset = match (quiet, self.silence) {
                (true, Some(silence)) => silence,
                _ => {
                    loud += u64::from(samples) * u64::from(FRAME);
                    loud - u64::from(samples) * u64::from(FRAME)
                }
            };
            chunks.push(Chunk { offset, samples });
        }
        self.frames += u64::from(samples);
    }

    /// Whether anything but silence is on `track`.
    pub fn heard(&self, track: usize) -> bool {
        let mut chunks = self.sounds.get(track).into_iter().flatten();
        chunks.any(|c| Some(c.offset) != self.silence)
    }

    pub fn fragments(&self) -> usize {
        self.marks.len()
    }

    /// How long the file is up to the end of that many fragments.
    pub fn length(&self, fragments: usize) -> Option<u64> {
        Some(self.marks.get(fragments.checked_sub(1)?)?.at)
    }

    /// Forgets what came after the first `fragments`: it could not be
    /// written.
    pub fn cut(&mut self, fragments: usize) {
        self.marks.truncate(fragments);
        let Some(mark) = self.marks.last().cloned() else {
            return;
        };
        self.at = mark.at;
        self.samples.truncate(mark.pictures);
        self.shown.truncate(mark.pictures);
        self.pictures.truncate(mark.picture_chunks);
        let chunks = self.sounds.iter_mut();
        chunks.for_each(|c| c.truncate(mark.sound_chunks));
        self.frames = mark.frames;
    }

    /// The end of the file: the list of all there is in it, `sounds` being
    /// the tracks to keep.
    pub fn end(&self, track: &Track, sounds: &[Named]) -> Result<Vec<u8>, Refused> {
        let first = self.samples.first().ok_or(Refused::Empty)?;
        if self.marks.is_empty() {
            return Err(Refused::Empty);
        }
        if !first.key {
            return Err(Refused::NoKeyFirst);
        }
        let frames = u32::try_from(self.frames).map_err(|_| Refused::TooLarge)?;
        let named = sounds.iter().filter(|n| n.track < self.sounds.len());
        let named: Vec<_> = named
            .map(|n| {
                let sound = Sound {
                    name: n.name,
                    rate: self.rate,
                    frames,
                };
                (sound, n)
            })
            .collect();
        let mut parts = vec![Part {
            kind: Kind::Pictures {
                track,
                samples: &self.samples,
                shown: &self.shown,
            },
            chunks: self.pictures.clone(),
        }];
        parts.extend(named.iter().map(|(sound, n)| Part {
            kind: Kind::Sound { sound, on: n.on },
            chunks: self.sounds[n.track].clone(),
        }));
        let longest = parts.iter().map(Part::length).max().unwrap_or(0);
        u32::try_from(longest).map_err(|_| Refused::TooLarge)?;
        let mut file = Vec::with_capacity(4096 + self.samples.len() * 8);
        put(&mut file, b"moov", |b| movie(b, &parts, false));
        Ok(file)
    }

    /// What is written over the file's beginning, and where, once its end is
    /// there: from then on it is an ordinary file. All 16 bytes at once.
    pub fn seal(&self) -> (u64, [u8; 16]) {
        let mut seal = [0; 16];
        seal[..4].copy_from_slice(&1u32.to_be_bytes());
        seal[4..8].copy_from_slice(b"mdat");
        seal[8..].copy_from_slice(&(self.at - SEAL).to_be_bytes());
        (SEAL, seal)
    }
}

#[cfg(test)]
mod tests;
