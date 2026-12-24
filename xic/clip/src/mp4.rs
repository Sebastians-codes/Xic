//! An MP4 file of one H.264 track. All that describes the pictures comes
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

/// The file up to its pictures, whose bytes follow in order.
pub fn head(track: &Track, samples: &[Sample]) -> Result<Vec<u8>, Refused> {
    let first = samples.first().ok_or(Refused::Empty)?;
    if !first.key {
        return Err(Refused::NoKeyFirst);
    }
    let shown = shown(track, samples);
    let length: u64 = shown.iter().map(|&t| u64::from(t)).sum();
    let length = u32::try_from(length).map_err(|_| Refused::TooLarge)?;
    let bytes: u64 = samples.iter().map(|s| s.length as u64).sum();
    let mut file = Vec::with_capacity(1024 + samples.len() * 8);
    put(&mut file, b"ftyp", |b| {
        b.extend_from_slice(b"isom");
        word(b, &[0x200]);
        b.extend_from_slice(b"isomiso2avc1mp41");
    });
    let from = file.len();
    let mut describe = |offset| {
        file.truncate(from);
        put(&mut file, b"moov", |b| {
            movie(b, track, samples, &shown, length, offset)
        });
        file.len()
    };
    // Where the pictures begin is said in what comes before them, whose
    // length does not hang on it.
    let begin = describe(0) as u64 + 8;
    let all = begin + bytes;
    if u32::try_from(all).is_err() {
        return Err(Refused::TooLarge);
    }
    describe(begin as u32);
    word(&mut file, &[bytes as u32 + 8]);
    file.extend_from_slice(b"mdat");
    Ok(file)
}

fn movie(
    b: &mut Vec<u8>,
    track: &Track,
    samples: &[Sample],
    shown: &[u32],
    length: u32,
    offset: u32,
) {
    put(b, b"mvhd", |b| {
        word(b, &[0, 0, 0, SCALE, length, 1 << 16, 1 << 24, 0, 0]);
        word(b, &UPRIGHT);
        word(b, &[0; 6]);
        word(b, &[2]);
    });
    put(b, b"trak", |b| {
        put(b, b"tkhd", |b| {
            // Version 0; on, and part of the movie.
            word(b, &[3, 0, 0, 1, 0, length, 0, 0, 0, 0]);
            word(b, &UPRIGHT);
            word(
                b,
                &[u32::from(track.width) << 16, u32::from(track.height) << 16],
            );
        });
        put(b, b"mdia", |b| {
            // No language.
            put(b, b"mdhd", |b| {
                word(b, &[0, 0, 0, SCALE, length, 0x55c4 << 16])
            });
            put(b, b"hdlr", |b| {
                word(b, &[0, 0]);
                b.extend_from_slice(b"vide");
                word(b, &[0; 3]);
                b.extend_from_slice(b"video\0");
            });
            put(b, b"minf", |b| {
                put(b, b"vmhd", |b| word(b, &[1, 0, 0]));
                put(b, b"dinf", |b| {
                    put(b, b"dref", |b| {
                        word(b, &[0, 1]);
                        // In this file.
                        put(b, b"url ", |b| word(b, &[1]));
                    });
                });
                put(b, b"stbl", |b| table(b, track, samples, shown, offset));
            });
        });
    });
}

fn table(b: &mut Vec<u8>, track: &Track, samples: &[Sample], shown: &[u32], offset: u32) {
    put(b, b"stsd", |b| {
        word(b, &[0, 1]);
        put(b, b"avc1", |b| entry(b, track));
    });
    put(b, b"stts", |b| {
        let runs = runs(shown.iter().copied());
        word(b, &[0, runs.len() as u32]);
        runs.iter().for_each(|run| word(b, run));
    });
    put(b, b"stss", |b| {
        let keys = samples.iter().zip(1u32..).filter(|(s, _)| s.key);
        let keys: Vec<u32> = keys.map(|(_, number)| number).collect();
        word(b, &[0, keys.len() as u32]);
        word(b, &keys);
    });
    let count = samples.len() as u32;
    // One chunk of them all.
    put(b, b"stsc", |b| word(b, &[0, 1, 1, count, 1]));
    put(b, b"stsz", |b| {
        word(b, &[0, 0, count]);
        samples.iter().for_each(|s| word(b, &[s.length as u32]));
    });
    put(b, b"stco", |b| word(b, &[0, 1, offset]));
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

#[cfg(test)]
mod tests;
