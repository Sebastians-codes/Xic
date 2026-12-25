//! Taking a sound for the board: out of any file with sound in it, or of a clip
//! as it was edited, as a plain one that is played without a wait. It is made as loud as the others, and
//! begins with what is heard.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::services::xlip::edit::{Edit, Source};
use crate::services::xlip::sound::shown;
use crate::services::xlip::{self, level, song};

pub const RATE: u32 = 48_000;
/// Two channels of two bytes.
pub const FRAME: u64 = 4;
/// Read at a time, in bytes: a sound may be long, and is never held whole.
const PART: usize = 64 * 1024;
/// No more is taken of a file, in seconds.
pub const MOST: u32 = 600;
/// What each is brought to: about as loud as someone who speaks up.
const LEVEL: f32 = -18.0;
/// ffmpeg cannot tell of what is shorter than it listens at a time.
const SILENT: f32 = -60.0;
/// Its loudest part stays under what can be played.
const HIGHEST: f32 = 0.89;
/// What is quieter than this at its beginning and its end is left out.
const QUIET: u16 = 200;
/// So much is left of that, in seconds.
const EDGE: f64 = 0.02;
/// Bars of what one looks like.
pub const BARS: usize = 400;

#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    /// In seconds.
    pub length: f64,
    /// What there is to be heard of it.
    pub from: f64,
    pub to: f64,
    /// What makes it as loud as the others, in dB.
    pub level: f32,
}

/// What a sound is taken out of.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    File(PathBuf),
    Clip(Box<Clip>),
}

/// A clip of xlip's, and what was done to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub path: PathBuf,
    pub of: Source,
    pub edit: Edit,
}

impl Of {
    /// It with all found out that takes a while: which tracks a recording is
    /// to be heard with, and how loud the files of an edit are.
    fn looked_at(self) -> Self {
        match self {
            Of::File(path) => match xlip::probe(&path).filter(|of| of.all) {
                Some(of) => Of::Clip(Box::new(Clip { edit: Edit::none(&of), path, of })),
                None => Of::File(path),
            },
            Of::Clip(mut clip) => {
                clip.edit.listen();
                Of::Clip(clip)
            }
        }
    }

    /// What ffmpeg is told to read, and what of that is to be heard, as it
    /// comes out of `filter`.
    fn arguments(&self, filter: &str) -> Vec<String> {
        match self {
            Of::File(path) => ["-t", &MOST.to_string(), "-i", &path.to_string_lossy(), "-map", "0:a:0", "-af", filter].map(String::from).into(),
            Of::Clip(clip) => {
                let (mut args, graph) = clip.edit.sound_alone(&clip.of, &clip.path);
                args.extend(["-filter_complex", &format!("{graph};[a]{filter}[b]"), "-map", "[b]", "-t", &MOST.to_string()].map(String::from));
                args
            }
        }
    }
}

/// Where the user has music, what was downloaded and videos.
pub fn folders() -> Vec<PathBuf> {
    let videos = crate::services::xlip::folder().and_then(|f| Some(f.parent()?.to_path_buf()));
    song::folders().into_iter().chain(videos).collect()
}

/// What such files end with.
pub fn kinds() -> Vec<&'static str> {
    song::KINDS.into_iter().chain(["mp4", "mkv", "webm", "mov"]).collect()
}

/// What reads the sound of `of` as it is played: at its own loudness, from its
/// beginning.
pub fn reader(of: &Of) -> Command {
    let mut read = Command::new("ffmpeg");
    read.args(["-nostdin", "-v", "error"]).args(of.arguments("anull"));
    read.args(["-ac", "2", "-ar", &RATE.to_string(), "-f", "s16le", "pipe:1"]);
    read.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped());
    read
}

/// Makes `to` of what is heard in `of`.
pub fn take(of: Of, to: &Path) -> Result<Taken, String> {
    let dir = to.parent().ok_or("It has no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Not saved: {e}"))?;
    let new = to.with_extension("part");
    let mut make = Command::new("ffmpeg");
    make.args(["-nostdin", "-hide_banner", "-nostats", "-y"]).args(of.looked_at().arguments("ebur128=framelog=quiet"));
    make.args(["-ac", "2", "-ar", &RATE.to_string(), "-c:a", "pcm_s16le", "-f", "wav"]).arg(&new);
    let made = make.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("ffmpeg: {e}"))?;
    let mut heard = Heard::default();
    let read = each(&new, |part| heard.add(part));
    let there = made.status.success() && read.is_ok() && heard.count > 0;
    let taken = if there { heard.taken(level::told(&String::from_utf8_lossy(&made.stderr))) } else { None };
    let Some(taken) = taken else {
        let _ = std::fs::remove_file(&new);
        return Err(if there { "There is nothing to be heard in that" } else { "There is no sound in that" }.into());
    };
    std::fs::rename(&new, to).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("Not saved: {e}")
    })?;
    Ok(taken)
}

/// What is found out about a sound as it is read.
#[derive(Default)]
struct Heard {
    /// Samples so far, and the first and the last that is heard.
    count: usize,
    heard: Option<(usize, usize)>,
    highest: u16,
    strength: f64,
}

impl Heard {
    fn add(&mut self, part: &[i16]) {
        for (n, s) in part.iter().enumerate() {
            let high = s.unsigned_abs();
            self.highest = self.highest.max(high);
            self.strength += (*s as f64 / 32768.0).powi(2);
            if high > QUIET {
                let at = self.count + n;
                self.heard = Some((self.heard.map_or(at, |h| h.0), at));
            }
        }
        self.count += part.len();
    }

    /// What there is to know of it, that ffmpeg has as `loud`; `None` if it is
    /// silent.
    fn taken(self, loud: f32) -> Option<Taken> {
        let seconds = |sample: usize| sample as f64 / 2.0 / RATE as f64;
        let length = seconds(self.count);
        let (first, last) = self.heard?;
        let (from, to) = ((seconds(first) - EDGE).max(0.0), (seconds(last) + EDGE * 5.0).min(length));
        // Of a very short one, how strong it is on the whole.
        let strong = self.strength / ((to - from) * 2.0 * RATE as f64).max(1.0);
        let loud = if loud > SILENT { loud } else { 10.0 * strong.max(1e-9).log10() as f32 };
        let level = (LEVEL - loud).min(20.0 * (HIGHEST * 32768.0 / self.highest as f32).log10());
        Some(Taken { length, from, to, level })
    }
}

/// Where the sound is in a WAV file, and how much there is of it, in bytes.
pub fn sound(file: &mut File) -> io::Result<(u64, u64)> {
    let (mut head, mut at) = ([0u8; 12], 12);
    file.read_exact(&mut head)?;
    let size = file.metadata()?.len();
    while head[..4] == *b"RIFF" && at < size {
        let mut chunk = [0u8; 8];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut chunk)?;
        let long = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as u64;
        if chunk[..4] == *b"data" {
            return Ok((at + 8, long.min(size - at - 8)));
        }
        at += 8 + long + long % 2;
    }
    Err(io::ErrorKind::InvalidData.into())
}

/// Has `add` hear the sound at `path`, a part after the other; how many samples
/// there are.
fn each(path: &Path, mut add: impl FnMut(&[i16])) -> io::Result<u64> {
    let mut file = File::open(path)?;
    let (at, long) = sound(&mut file)?;
    file.seek(SeekFrom::Start(at))?;
    let (mut bytes, mut samples, mut left) = (vec![0; PART], Vec::with_capacity(PART / 2), long / FRAME * FRAME);
    while left > 0 {
        let part = &mut bytes[..left.min(PART as u64) as usize];
        file.read_exact(part)?;
        samples.clear();
        samples.extend(part.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)));
        add(&samples);
        left -= part.len() as u64;
    }
    Ok(long / FRAME * 2)
}

/// How loud each part of the sound at `path` is, 0 to 1; none if there is none.
pub fn wave(path: &Path) -> Arc<[f32]> {
    let all = File::open(path).and_then(|mut f| sound(&mut f)).map_or(0, |s| s.1 / FRAME * 2) as usize;
    let (mut highest, mut n) = ([0u16; BARS], 0);
    let _ = each(path, |part| {
        for s in part {
            let bar = &mut highest[n * BARS / all.max(1)];
            *bar = (*bar).max(s.unsigned_abs());
            n += 1;
        }
    });
    highest.iter().map(|&high| shown(high)).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A WAV file of these samples, as ffmpeg writes one: with a word about
    /// itself before the sound.
    pub fn wav(samples: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut out = b"RIFF\0\0\0\0WAVE".to_vec();
        for (name, body) in [(b"fmt ", &[0u8; 16][..]), (b"LIST", &b"INFOISF"[..]), (b"data", &data)] {
            out.extend(name);
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
            out.extend(vec![0; body.len() % 2]);
        }
        out
    }

    fn samples(path: &Path) -> io::Result<Vec<i16>> {
        let mut all = Vec::new();
        assert_eq!(each(path, |part| all.extend_from_slice(part))?, all.len() as u64);
        Ok(all)
    }

    fn measured(samples: &[i16], loud: f32) -> Option<Taken> {
        let mut heard = Heard::default();
        // (It comes in parts.)
        samples.chunks(1000).for_each(|part| heard.add(part));
        heard.taken(loud)
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xiq-board-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_sound_is_found_in_a_file_and_no_more_than_is_there() {
        let dir = folder("wav");
        let path = dir.join("a.wav");
        std::fs::write(&path, wav(&[1, 2, 3, 4])).unwrap();
        assert_eq!(samples(&path).unwrap(), [1, 2, 3, 4]);
        // Cut short, as with a full disk, there is what there is.
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..whole.len() - 3]).unwrap();
        assert_eq!(samples(&path).unwrap(), [1, 2]);
        for bad in [&b""[..], b"RIFF\0\0\0\0WAVE", b"OggS\0\0\0\0\0\0\0\0data\x04\0\0\0abcd"] {
            std::fs::write(&path, bad).unwrap();
            assert!(samples(&path).is_err(), "{bad:?}");
        }
        assert_eq!(*wave(&dir.join("none")), [0.0; BARS]);
        // Longer than is read at a time, and loud in its second half.
        let long: Vec<i16> = (0..PART * 2).map(|n| if n < PART { 0 } else { 16384 }).collect();
        std::fs::write(&path, wav(&long)).unwrap();
        assert_eq!(samples(&path).unwrap().len(), long.len());
        let bars = wave(&path);
        assert!(bars[..BARS / 2].iter().all(|b| *b == 0.0) && bars[BARS / 2..].iter().all(|b| *b > 0.7));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn it_begins_and_ends_with_what_is_heard() {
        let second = RATE as usize * 2;
        let mut samples = vec![3i16; second * 3];
        samples[second..second * 2].fill(3277);
        let taken = measured(&samples, -30.0).unwrap();
        assert_eq!((taken.length, (taken.from * 100.0).round(), (taken.to * 100.0).round()), (3.0, 98.0, 210.0));
        assert_eq!(taken.level, 12.0);
        assert_eq!(measured(&vec![0; second], -70.0), None);
    }

    #[test]
    fn it_is_not_made_louder_than_can_be_played_and_a_short_one_is_measured_too() {
        let level = |high: i16, loud: f32| measured(&vec![high; 4800], loud).unwrap().level;
        assert_eq!(level(16384, -8.0), -10.0);
        assert!((level(16384, -40.0) - 5.0).abs() < 0.1, "{}", level(16384, -40.0));
        assert!((level(1036, -70.0) - 12.0).abs() < 0.1, "{}", level(1036, -70.0));
    }

    #[test]
    fn one_is_taken_out_of_any_file_with_sound() {
        let dir = folder("take");
        let (from, to) = (dir.join("a.ogg"), dir.join("new/5.wav"));
        let tone = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=f=440:d=1.5:r=44100", "-c:a", "libvorbis"]).arg(&from).status();
        if !tone.is_ok_and(|s| s.success()) {
            return eprintln!("no ffmpeg to try it with");
        }
        let taken = take(Of::File(from.clone()), &to).unwrap();
        assert!((taken.length - 1.5).abs() < 0.03 && taken.from < 0.05 && taken.to > 1.4, "{taken:?}");
        assert!((2.0..5.0).contains(&taken.level), "{taken:?}");
        assert!(wave(&to).iter().filter(|b| **b > 0.3).count() > BARS * 9 / 10);
        std::fs::write(&from, "no sound").unwrap();
        assert!(take(Of::File(from), &dir.join("6.wav")).is_err());
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left.len(), 2, "{left:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// How much of a tone is in those samples, of what they could hold.
    fn tone(samples: &[i16], hertz: f64) -> f64 {
        let left = samples.iter().step_by(2).enumerate();
        let turn = std::f64::consts::TAU * hertz / RATE as f64;
        let (a, b) = left.fold((0.0, 0.0), |(a, b), (n, s)| (a + (turn * n as f64).cos() * *s as f64, b + (turn * n as f64).sin() * *s as f64));
        4.0 * a.hypot(b) / samples.len() as f64 / 32768.0
    }

    /// Three seconds of 440 Hz and three of 880 with 1500 Hz on a track of its
    /// own beside them all, and what is left of that after an edit.
    #[test]
    fn of_a_clip_what_is_heard_is_what_it_was_edited_to() {
        let dir = folder("clip");
        let (path, song, to) = (dir.join("a.mp4"), dir.join("song.wav"), dir.join("1.wav"));
        let make = |args: &str, to: &Path| Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-y"]).args(args.split(' ')).arg(to).status().is_ok_and(|s| s.success());
        let tones = "-f lavfi -i color=s=64x64:d=6:r=30 -f lavfi -i sine=f=440:d=3:r=48000 -f lavfi -i sine=f=880:d=3:r=48000 -f lavfi -i sine=f=1500:d=6:r=48000";
        if !make(&format!("{tones} -filter_complex [1:a][2:a]concat=n=2:v=0:a=1[g] -map 0:v -map [g] -map 3:a -c:v mpeg4 -c:a aac"), &path) || !make("-f lavfi -i sine=f=2500:d=9:r=48000", &song) {
            return eprintln!("no ffmpeg to try it with");
        }
        let of = Source { length: 6.0, w: 64, h: 64, tracks: vec!["Game".into(), "Discord".into()], all: false, mixed: false, plain: false, rate: 30, bytes: 1000 };
        // How long it is, and which of the tones are in its middle.
        let heard = |edit: Edit| {
            let taken = take(Of::Clip(Box::new(Clip { path: path.clone(), of: of.clone(), edit })), &to)?;
            let all = samples(&to).unwrap();
            let middle = &all[all.len() / 2 - 9600..all.len() / 2 + 9600];
            let there = [440.0, 880.0, 1500.0, 2500.0].into_iter().filter(|h| tone(middle, *h) > 0.03);
            Ok::<_, String>(((taken.length * 10.0).round() / 10.0, there.map(|h| h as u32).collect::<Vec<_>>()))
        };
        let as_it_is = Edit::none(&of);
        assert_eq!(heard(as_it_is.only(&[(0.0, 2.0)], &of)).unwrap(), (2.0, vec![440]), "the game alone, unless it is set so");
        let mut edit = as_it_is.clone();
        edit.cut(0.5, 3.5);
        edit.voices[1].on = true;
        assert_eq!(heard(edit.clone()).unwrap(), (3.0, vec![880, 1500]), "what is cut out is not heard");
        edit.speed = 2.0;
        assert_eq!(heard(edit.clone()).unwrap().0, 1.5);
        edit.speed = 1.0;
        edit.add_song(&song, 9.0, 0.0, &of).unwrap();
        assert_eq!(heard(edit.clone()).unwrap().1, [880, 1500, 2500]);
        let mut one = edit.clone();
        one.hear_only(None, Some(0));
        assert_eq!(heard(one).unwrap().1, [2500]);
        edit.hear_only(Some(1), None);
        assert_eq!(heard(edit).unwrap().1, [1500]);
        let mut silent = as_it_is;
        silent.voices[0].put(crate::services::xlip::voice::Part { from: 0.0, to: 6.0, percent: 0, fade: 0 });
        assert!(heard(silent).unwrap_err().contains("nothing to be heard"));
        // A recording says of its tracks that all are to be heard.
        let whole = dir.join("all.mp4");
        assert!(make(&format!("-i {} -map 0 -c copy -disposition:a default", path.display()), &whole));
        take(Of::File(whole), &to).unwrap();
        let all = samples(&to).unwrap();
        assert!(tone(&all[..19200], 440.0) > 0.03 && tone(&all[..19200], 1500.0) > 0.03);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
