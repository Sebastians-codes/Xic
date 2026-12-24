//! An MP4 file of one H.264 track and any of plain sound. All that describes the pictures comes
//! before them, so that a program can show the clip while it is loading.

use std::time::Duration;

use crate::h264::Parameters;

/// Ticks a second in the file's times.
const SCALE: u32 = 90_000;
/// The picture's size as fixed point, and no turning: 1 in 16.16 and 2.30.
const UPRIGHT: [u32; 9] = [1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30];

#[derive(Clone, Debug)]
pub struct Track<'a> {
    pub width: u16,
    pub height: u16,
    pub parameters: &'a Parameters,
    /// How long the last picture is shown.
    pub refresh: Duration,
}

/// A program's sound: 16 bits each for left and right, the lower byte first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound<'a> {
    pub name: &'a str,
    pub rate: u32,
    /// Pairs of left and right.
    pub frames: u32,
}

/// Of a sample in a fragment: it needs no other, or it does.
const ALONE: u32 = 0x0200_0000;
const BUILT_ON: u32 = 0x0101_0000;

/// The bytes of one pair.
pub const FRAME: u32 = 4;

/// What the file says of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub length: usize,
    pub key: bool,
    pub at: Duration,
}

/// Why pictures make no file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Empty,
    /// Players begin at the first picture, so it has to need no other.
    NoKeyFirst,
    /// Over what 32 bits count.
    TooLarge,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refused::Empty => "there are no pictures",
            Refused::NoKeyFirst => "the first picture needs one before it",
            Refused::TooLarge => "the clip is too large for its file",
        })
    }
}

impl std::error::Error for Refused {}

fn word(into: &mut Vec<u8>, words: &[u32]) {
    into.extend(words.iter().flat_map(|w| w.to_be_bytes()));
}

fn half(into: &mut Vec<u8>, halves: &[u16]) {
    into.extend(halves.iter().flat_map(|h| h.to_be_bytes()));
}

/// A box: its length, its name and what `fill` puts in it.
fn put(into: &mut Vec<u8>, name: &[u8; 4], fill: impl FnOnce(&mut Vec<u8>)) {
    let start = into.len();
    word(into, &[0]);
    into.extend_from_slice(name);
    fill(into);
    let length = (into.len() - start) as u32;
    into[start..start + 4].copy_from_slice(&length.to_be_bytes());
}

/// Runs of the same number, and how many each is.
fn runs(numbers: impl Iterator<Item = u32>) -> Vec<[u32; 2]> {
    let mut runs: Vec<[u32; 2]> = Vec::new();
    for number in numbers {
        match runs.last_mut() {
            Some([count, same]) if *same == number => *count += 1,
            _ => runs.push([1, number]),
        }
    }
    runs
}

fn ticks(time: Duration) -> u64 {
    (time.as_nanos() * u128::from(SCALE) / 1_000_000_000) as u64
}

/// How long each picture is shown, in ticks. Counted from the first, so that
/// what is rounded off never adds up.
fn shown(track: &Track, samples: &[Sample]) -> Vec<u32> {
    let first = samples.first().map_or(Duration::ZERO, |s| s.at);
    let since = |s: &Sample| ticks(s.at.saturating_sub(first));
    let each = samples
        .windows(2)
        .map(|w| since(&w[1]).saturating_sub(since(&w[0])));
    let last = ticks(track.refresh);
    each.chain([last])
        .map(|t| u32::try_from(t).unwrap_or(u32::MAX))
        .collect()
}

/// Bytes of one track that lie together: where they begin, and of how many
/// samples they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Chunk {
    offset: u64,
    samples: u32,
}

/// A track in the making: what it is of, and where its bytes are.
struct Part<'a> {
    kind: Kind<'a>,
    chunks: Vec<Chunk>,
}

enum Kind<'a> {
    Pictures {
        track: &'a Track<'a>,
        samples: &'a [Sample],
        shown: &'a [u32],
    },
    Sound {
        sound: &'a Sound<'a>,
        /// Heard unless others are asked for.
        on: bool,
    },
}

impl<'a> Part<'a> {
    /// All of it in one place, not known yet.
    fn whole(kind: Kind<'a>) -> Self {
        let samples = match &kind {
            Kind::Pictures { samples, .. } => samples.len() as u32,
            Kind::Sound { sound, .. } => sound.frames,
        };
        let chunk = Chunk { offset: 0, samples };
        Part {
            kind,
            chunks: vec![chunk],
        }
    }

    /// What the samples of track `number` are like in fragments that say
    /// nothing else: a sound's all need no other, and are of one size.
    fn usual(&self, number: u32) -> [u32; 6] {
        match self.kind {
            Kind::Pictures { .. } => [0, number, 1, 0, 0, 0],
            Kind::Sound { .. } => [0, number, 1, 1, FRAME, ALONE],
        }
    }

    fn bytes(&self) -> u64 {
        match self.kind {
            Kind::Pictures { samples, .. } => samples.iter().map(|s| s.length as u64).sum(),
            Kind::Sound { sound, .. } => u64::from(sound.frames) * u64::from(FRAME),
        }
    }

    /// Ticks a second, and how many it lasts.
    fn time(&self) -> (u32, u64) {
        match self.kind {
            Kind::Pictures { shown, .. } => (SCALE, shown.iter().map(|&t| u64::from(t)).sum()),
            Kind::Sound { sound, .. } => (sound.rate.max(1), sound.frames.into()),
        }
    }

    /// How long it lasts by the movie's clock.
    fn length(&self) -> u64 {
        let (rate, ticks) = self.time();
        ticks * u64::from(SCALE) / u64::from(rate)
    }
}

/// The file up to its pictures, whose bytes follow in order; then those of
/// each of the sounds.
pub fn head(track: &Track, samples: &[Sample], sounds: &[Sound]) -> Result<Vec<u8>, Refused> {
    let first = samples.first().ok_or(Refused::Empty)?;
    if !first.key {
        return Err(Refused::NoKeyFirst);
    }
    let shown = shown(track, samples);
    let pictures = Kind::Pictures {
        track,
        samples,
        shown: &shown,
    };
    let heard = sounds.iter().enumerate().map(|(index, sound)| Kind::Sound {
        sound,
        on: index == 0,
    });
    let kinds = [pictures].into_iter().chain(heard);
    let mut parts: Vec<Part> = kinds.map(Part::whole).collect();
    let bytes: u64 = parts.iter().map(Part::bytes).sum();
    let longest = parts.iter().map(Part::length).max().unwrap_or(0);
    u32::try_from(longest).map_err(|_| Refused::TooLarge)?;
    let mut file = Vec::with_capacity(2048 + samples.len() * 8);
    put(&mut file, b"ftyp", |b| {
        b.extend_from_slice(b"isom");
        word(b, &[0x200]);
        b.extend_from_slice(b"isomiso2avc1mp41");
    });
    let from = file.len();
    put(&mut file, b"moov", |b| movie(b, &parts, false));
    // Where the pictures begin is said in what comes before them, whose
    // length does not hang on it.
    let begin = file.len() as u64 + 8;
    if u32::try_from(begin + bytes).is_err() {
        return Err(Refused::TooLarge);
    }
    let mut at = begin;
    for part in &mut parts {
        part.chunks[0].offset = at;
        at += part.bytes();
    }
    file.truncate(from);
    put(&mut file, b"moov", |b| movie(b, &parts, false));
    word(&mut file, &[bytes as u32 + 8]);
    file.extend_from_slice(b"mdat");
    Ok(file)
}

/// All that is said of the tracks; more follows in fragments if it `grows`.
fn movie(b: &mut Vec<u8>, parts: &[Part], grows: bool) {
    let length = parts.iter().map(Part::length).max().unwrap_or(0) as u32;
    put(b, b"mvhd", |b| {
        word(b, &[0, 0, 0, SCALE, length, 1 << 16, 1 << 24, 0, 0]);
        word(b, &UPRIGHT);
        word(b, &[0; 6]);
        word(b, &[parts.len() as u32 + 1]);
    });
    for (part, number) in parts.iter().zip(1..) {
        put(b, b"trak", |b| trak(b, part, number));
    }
    if grows {
        put(b, b"mvex", |b| {
            for (part, number) in parts.iter().zip(1..) {
                put(b, b"trex", |b| word(b, &part.usual(number)));
            }
        });
    }
}

fn trak(b: &mut Vec<u8>, part: &Part, number: u32) {
    let (scale, ticks) = part.time();
    // On, or only there to be chosen; one of the sounds at a time, at full
    // volume.
    let (on, group, (w, h)) = match part.kind {
        Kind::Pictures { track, .. } => (true, [0, 0], (track.width, track.height)),
        Kind::Sound { on, .. } => (on, [1, 0x0100 << 16], (0, 0)),
    };
    put(b, b"tkhd", |b| {
        let flags = if on { 3 } else { 2 };
        word(b, &[flags, 0, 0, number, 0, part.length() as u32, 0, 0]);
        word(b, &group);
        word(b, &UPRIGHT);
        word(b, &[u32::from(w) << 16, u32::from(h) << 16]);
    });
    put(b, b"mdia", |b| {
        // No language.
        put(b, b"mdhd", |b| {
            word(b, &[0, 0, 0, scale, ticks as u32, 0x55c4 << 16])
        });
        let (what, name) = match &part.kind {
            Kind::Pictures { .. } => (b"vide", "video"),
            Kind::Sound { sound, .. } => (b"soun", sound.name),
        };
        put(b, b"hdlr", |b| {
            word(b, &[0, 0]);
            b.extend_from_slice(what);
            word(b, &[0; 3]);
            b.extend(name.bytes().filter(|&c| c != 0));
            b.push(0);
        });
        put(b, b"minf", |b| {
            match part.kind {
                Kind::Pictures { .. } => put(b, b"vmhd", |b| word(b, &[1, 0, 0])),
                Kind::Sound { .. } => put(b, b"smhd", |b| word(b, &[0, 0])),
            }
            put(b, b"dinf", |b| {
                put(b, b"dref", |b| {
                    word(b, &[0, 1]);
                    // In this file.
                    put(b, b"url ", |b| word(b, &[1]));
                });
            });
            put(b, b"stbl", |b| table(b, part));
        });
    });
}

fn table(b: &mut Vec<u8>, part: &Part) {
    match part.kind {
        Kind::Pictures {
            track,
            samples,
            shown,
        } => {
            put(b, b"stsd", |b| {
                word(b, &[0, 1]);
                put(b, b"avc1", |b| entry(b, track));
            });
            put(b, b"stts", |b| {
                let runs = runs(shown.iter().copied());
                word(b, &[0, runs.len() as u32]);
                runs.iter().for_each(|run| word(b, run));
            });
            // An empty one would say that none is a key.
            let keyed = !samples.is_empty();
            let list = |b: &mut Vec<u8>| {
                let keys = samples.iter().zip(1u32..).filter(|(s, _)| s.key);
                let keys: Vec<u32> = keys.map(|(_, number)| number).collect();
                word(b, &[0, keys.len() as u32]);
                word(b, &keys);
            };
            if keyed {
                put(b, b"stss", list);
            }
            put(b, b"stsz", |b| {
                word(b, &[0, 0, samples.len() as u32]);
                samples.iter().for_each(|s| word(b, &[s.length as u32]));
            });
        }
        Kind::Sound { sound, .. } => {
            put(b, b"stsd", |b| {
                word(b, &[0, 1]);
                put(b, b"ipcm", |b| heard(b, sound));
            });
            put(b, b"stts", |b| word(b, &[0, 1, sound.frames, 1]));
            put(b, b"stsz", |b| word(b, &[0, FRAME, sound.frames]));
        }
    }
    places(b, &part.chunks);
}

/// Where the samples are.
fn places(b: &mut Vec<u8>, chunks: &[Chunk]) {
    let mut first = 1;
    let each = runs(chunks.iter().map(|c| c.samples));
    put(b, b"stsc", |b| {
        word(b, &[0, each.len() as u32]);
        for [chunks, samples] in &each {
            word(b, &[first, *samples, 1]);
            first += chunks;
        }
    });
    let count = chunks.len() as u32;
    let near = chunks.iter().all(|c| u32::try_from(c.offset).is_ok());
    match near {
        true => put(b, b"stco", |b| {
            word(b, &[0, count]);
            chunks.iter().for_each(|c| word(b, &[c.offset as u32]));
        }),
        false => put(b, b"co64", |b| {
            word(b, &[0, count]);
            { chunks.iter() }.for_each(|c| b.extend(c.offset.to_be_bytes()));
        }),
    }
}

/// Plain samples, and which side each is.
fn heard(b: &mut Vec<u8>, sound: &Sound) {
    half(b, &[0, 0, 0, 1]);
    word(b, &[0, 0]);
    half(b, &[2, 16, 0, 0]);
    let rate = u16::try_from(sound.rate).unwrap_or(0);
    word(b, &[u32::from(rate) << 16]);
    put(b, b"pcmC", |b| {
        word(b, &[0]);
        // The lower byte first.
        b.extend_from_slice(&[1, 16]);
    });
    put(b, b"chnl", |b| {
        word(b, &[0]);
        // Known channels, as stereo has them, none left out.
        b.extend_from_slice(&[1, 2]);
        word(b, &[0, 0]);
    });
}

fn entry(b: &mut Vec<u8>, track: &Track) {
    half(b, &[0, 0, 0, 1]);
    word(b, &[0; 4]);
    half(b, &[track.width, track.height]);
    // 72 dots an inch, one picture a sample, no name, 24 bits, no palette.
    word(b, &[72 << 16, 72 << 16, 0]);
    half(b, &[1]);
    b.extend_from_slice(&[0; 32]);
    half(b, &[24, 0xffff]);
    let Parameters { sequence, picture } = track.parameters;
    put(b, b"avcC", |b| {
        b.push(1);
        b.extend(sequence.get(1..4).unwrap_or(&[0; 3]));
        // Lengths of four bytes, one set of each.
        b.extend_from_slice(&[0xff, 0xe1]);
        half(b, &[sequence.len() as u16]);
        b.extend_from_slice(sequence);
        b.push(1);
        half(b, &[picture.len() as u16]);
        b.extend_from_slice(picture);
        // For the high profiles: colour at half size, 8 bits, no more sets.
        if sequence.get(1).is_some_and(|&profile| profile >= 100) {
            b.extend_from_slice(&[0xfd, 0xf8, 0xf8, 0]);
        }
    });
    put(b, b"colr", |b| {
        b.extend_from_slice(b"nclx");
        // BT.709, in the limited range.
        half(b, &[1, 1, 1]);
        b.push(0);
    });
}

pub mod long;
#[cfg(test)]
mod tests;
