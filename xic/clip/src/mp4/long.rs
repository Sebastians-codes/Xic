//! A file that is written while it is recorded. As it grows it is a
//! fragmented MP4, which players can read up to where it stops, so that a
//! recording cut short is not lost. At its end the fragments are declared one
//! block of data ([`Long::seal`]) and all that is in them is listed after it:
//! an ordinary MP4, which every program can move about in.
//!
//! Sound that is silent takes no room: it is all the one second of silence
//! at the beginning. Tracks that are the same for a while have that in common
//! too.
//!
//! It can be of sound alone.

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

impl<'a> Named<'a> {
    fn sound(&self, rate: u32, frames: u32) -> Sound<'a> {
        Sound {
            name: self.name,
            rate,
            frames,
        }
    }
}

/// Where a sound is among those that are in a fragment's data; none if it is
/// silent.
type Place = Option<usize>;

/// What of `sounds` is to be heard, the same only once, and where each is.
fn told_apart(sounds: &[Vec<Frame>]) -> (Vec<&[Frame]>, Vec<Place>) {
    let mut loud: Vec<&[Frame]> = Vec::new();
    let mut places = Vec::with_capacity(sounds.len());
    for sound in sounds {
        if silent(sound) {
            places.push(None);
            continue;
        }
        let there = loud.iter().position(|l| l == sound);
        places.push(there.or(Some(loud.len())));
        if there.is_none() {
            loud.push(sound);
        }
    }
    (loud, places)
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
    /// The number of the first track of sound: the pictures' is before it.
    first: u32,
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
/// its bytes are, or `from` another place in the file.
struct Run<'a> {
    track: u32,
    /// Ticks since the beginning.
    since: u64,
    from: Option<u64>,
    data: u64,
    kind: RunOf<'a>,
}

#[derive(Clone, Copy)]
enum RunOf<'a> {
    Pictures(&'a [Sample], &'a [u32]),
    Sound(u32),
}

fn run(b: &mut Vec<u8>, run: &Run) {
    put(b, b"tfhd", |b| match run.from {
        // Counted from this fragment's own start.
        None => word(b, &[0x02_0000, run.track]),
        Some(place) => {
            word(b, &[1, run.track]);
            b.extend(place.to_be_bytes());
        }
    });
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
                let data = one.data + if one.from.is_none() { head } else { 0 };
                put(b, b"traf", |b| run(b, &Run { data, ..*one }));
            }
        });
        word(&mut out, &[data as u32 + 8]);
        out.extend_from_slice(b"mdat");
    }
    out
}

impl Long {
    /// Of pictures, if there are any, and `sounds` of `rate` samples a second,
    /// with what is to be said of them while the file grows. Gives what it
    /// begins with.
    pub fn begin(track: Option<&Track>, sounds: &[Named], rate: u32) -> (Self, Vec<u8>) {
        let mut file = Vec::with_capacity(8192);
        put(&mut file, b"ftyp", |b| {
            b.extend_from_slice(if track.is_some() { b"isom" } else { b"M4A " });
            word(b, &[0x200]);
            b.extend_from_slice(b"iso6mp41");
        });
        debug_assert_eq!(file.len() as u64, SEAL);
        put(&mut file, b"free", |b| word(b, &[0, 0]));
        let empty = sounds.iter().map(|n| (n.sound(rate, 0), n.on));
        let empty: Vec<_> = empty.collect();
        let pictures = track.map(|track| Kind::Pictures {
            track,
            samples: &[],
            shown: &[],
        });
        let kinds = pictures.into_iter();
        let kinds = kinds.chain(
            empty
                .iter()
                .map(|&(ref sound, on)| Kind::Sound { sound, on }),
        );
        let parts = kinds.map(|kind| Part {
            kind,
            chunks: Vec::new(),
        });
        let parts: Vec<_> = parts.collect();
        put(&mut file, b"moov", |b| movie(b, &parts, true));
        let long = Long {
            rate,
            first: 1 + u32::from(track.is_some()),
            at: file.len() as u64,
            samples: Vec::new(),
            shown: Vec::new(),
            ticks: 0,
            pictures: Vec::new(),
            sounds: vec![Vec::new(); sounds.len()],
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
        let (loud, places) = told_apart(new.sounds);
        let hush = match self.silence {
            None if places.contains(&None) => self.rate as usize * FRAME as usize,
            _ => 0,
        };
        let each = (frames * FRAME as usize) as u64;
        let from_sounds = (new.bytes.len() + hush) as u64;
        let mut runs = Vec::new();
        if !new.pictures.is_empty() {
            runs.push(Run {
                track: 1,
                since: self.ticks,
                from: None,
                data: 0,
                kind: RunOf::Pictures(new.pictures, &shown),
            });
        }
        // Silence is said to be there too, so that a file cut short has all
        // its tracks of one length and without a gap.
        let there = (self.first..).zip(&places).filter(|_| frames > 0);
        runs.extend(there.map(|(track, place)| Run {
            track,
            since: self.frames,
            from: self.silence.filter(|_| place.is_none()),
            data: match (place, self.silence) {
                (Some(nth), _) => from_sounds + *nth as u64 * each,
                (None, Some(_)) => 0,
                (None, None) => new.bytes.len() as u64,
            },
            kind: RunOf::Sound(frames as u32),
        }));
        let data = from_sounds + loud.len() as u64 * each;
        let mut out = head(self.marks.len() as u32 + 1, &runs, data);
        let begin = self.at + out.len() as u64;
        out.extend_from_slice(new.bytes);
        if hush > 0 {
            self.silence = Some(begin + new.bytes.len() as u64);
            out.resize(out.len() + hush, 0);
        }
        for sound in loud {
            let samples = sound.iter().flatten();
            out.extend(samples.flat_map(|s| s.to_le_bytes()));
        }
        self.list(new, &shown, &places, (begin, begin + from_sounds));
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

    /// Notes where all of `new` is: its pictures and its sounds from there on,
    /// each at its place among them.
    fn list(&mut self, new: &Fragment, shown: &[u32], places: &[Place], from: (u64, u64)) {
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
        let each = u64::from(samples) * u64::from(FRAME);
        let silence = self.silence.unwrap_or(from.1);
        for (chunks, place) in self.sounds.iter_mut().zip(places) {
            let offset = place.map_or(silence, |nth| from.1 + nth as u64 * each);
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
    /// the tracks to keep. `track` is of its pictures, if it has any.
    pub fn end(&self, track: Option<&Track>, sounds: &[Named]) -> Result<Vec<u8>, Refused> {
        let empty = match track {
            Some(_) => self.samples.is_empty(),
            None => self.frames == 0,
        };
        if empty || self.marks.is_empty() {
            return Err(Refused::Empty);
        }
        if self.samples.first().is_some_and(|first| !first.key) {
            return Err(Refused::NoKeyFirst);
        }
        let frames = u32::try_from(self.frames).map_err(|_| Refused::TooLarge)?;
        let named = sounds.iter().filter(|n| n.track < self.sounds.len());
        let named: Vec<_> = named.map(|n| (n.sound(self.rate, frames), n)).collect();
        let pictures = track.map(|track| Part {
            kind: Kind::Pictures {
                track,
                samples: &self.samples,
                shown: &self.shown,
            },
            chunks: self.pictures.clone(),
        });
        let mut parts: Vec<_> = pictures.into_iter().collect();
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
