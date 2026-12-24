//! A clip's sound: what each program's looks like over the clip, and playing
//! them together, each as loud as it is set at that moment.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};

use super::command;
use super::edit::{Edit, Source};
use super::voice::Voice;

/// Parts of a waveform a second, and at most.
const FINE: f64 = 200.0;
const PARTS: usize = 40_000;
pub const RATE: u32 = 48_000;
/// Tracks that are played and shown.
pub const MOST: usize = 8;
/// Pairs of samples at a time: a fiftieth of a second.
const CHUNK: usize = RATE as usize / 50;

/// How loud each part of the clip is, 0 to 1, for each track.
pub type Waves = Arc<Vec<Vec<f32>>>;

/// The loudest of each part, drawn as the ear has it: what is a tenth as
/// strong is still half as high.
fn bars(samples: &[i16], count: usize) -> Vec<f32> {
    let each = samples.len().div_ceil(count).max(1);
    let loud = |part: &[i16]| part.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0;
    let mut bars: Vec<f32> = samples.chunks(each).map(|part| loud(part).powf(0.3)).map(|l| if l < 0.06 { 0.0 } else { l }).collect();
    bars.resize(count, 0.0);
    bars
}

pub fn waves(clip: &Path, of: &Source) -> Vec<Vec<f32>> {
    let count = ((of.length * FINE) as usize).clamp(1, PARTS);
    let track = |k: usize| {
        let mut ask = command("ffmpeg");
        ask.args(["-nostdin", "-loglevel", "error", "-i"]).arg(clip);
        ask.args(["-map", &format!("0:a:{k}"), "-ac", "1", "-ar", "12000", "-f", "s16le", "pipe:1"]);
        let bytes = super::output(ask).unwrap_or_default();
        bars(&bytes.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect::<Vec<_>>(), count)
    };
    (0..of.tracks.len().min(MOST)).map(track).collect()
}

/// How loud each track is played, changed while it plays.
#[derive(Clone, Default)]
pub struct Gains(Arc<Mutex<Vec<Voice>>>);

impl Gains {
    pub fn set(&self, voices: &[Voice]) {
        if let Ok(mut now) = self.0.lock() {
            *now = voices.to_vec();
        }
    }

    /// Each of `tracks` at `t` of a clip `length` long.
    fn at(&self, tracks: usize, t: f64, length: f64) -> Vec<f32> {
        let voices = self.0.lock().map(|v| v.clone()).unwrap_or_default();
        (0..tracks).map(|k| voices.get(k).map_or(0.0, |v| v.gain(t, length)) as f32).collect()
    }
}

/// Every track's two channels in `all`, each `gains` as loud, together. From
/// the gains `was` to them, so that a change does not click.
fn mix(all: &[i16], was: &[f32], gains: &[f32], out: &mut Vec<u8>) {
    out.clear();
    let wide = gains.len() * 2;
    let frames = all.len() / wide.max(1);
    for (n, frame) in all.chunks_exact(wide.max(1)).enumerate() {
        let far = (n + 1) as f32 / frames as f32;
        for side in 0..2 {
            let of = |k: usize| frame[k * 2 + side] as f32 * (was[k] + (gains[k] - was[k]) * far);
            let sum: f32 = (0..gains.len()).map(of).sum();
            out.extend((sum.clamp(-32768.0, 32767.0) as i16).to_le_bytes());
        }
    }
}

/// The two programs that play a clip's sound: one reads it, one is heard.
pub struct Player {
    read: Child,
    heard: Child,
    first: Vec<u8>,
    tracks: usize,
    /// The clip's, in seconds.
    length: f64,
}

impl Player {
    /// Ready to play `edit` from `at` on: what comes first is read. `None`
    /// where there is no sound, or none can be played.
    pub fn new(clip: &Path, edit: &Edit, of: &Source, at: f64) -> Option<Self> {
        let tracks = of.tracks.len().min(MOST);
        if tracks == 0 {
            return None;
        }
        let mut read = command("ffmpeg");
        read.args(edit.hearing(clip, at, tracks)).stdout(Stdio::piped());
        let mut heard = command("pw-cat");
        heard.args(["--playback", "--raw", "--format", "s16", "--rate", "48000", "--channels", "2", "--latency", "20ms"]);
        heard.args(["-P", "{ node.name = xlip application.name = xlip media.name = Clip }", "-"]);
        heard.stdin(Stdio::piped()).stdout(Stdio::null());
        let read = read.spawn().ok()?;
        let heard = heard.spawn();
        let mut player = Player { read, heard: heard.ok()?, first: vec![0; CHUNK * tracks * 4], tracks, length: of.length };
        if let Some(pipe) = &player.heard.stdin {
            // A volume that is changed is heard at once, not after what waits.
            // SAFETY: a number about our own pipe.
            unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, 4096) };
        }
        let out = player.read.stdout.as_mut()?;
        out.read_exact(&mut player.first).ok()?;
        Some(player)
    }

    /// Plays to the end, or for as long as it is `wanted`; `place` tells
    /// where in the clip it is after so many seconds.
    pub fn play(mut self, gains: &Gains, place: impl Fn(f64) -> Option<f64>, wanted: impl Fn() -> bool) {
        let (Some(mut from), Some(mut to)) = (self.read.stdout.take(), self.heard.stdin.take()) else { return };
        let mut bytes = std::mem::take(&mut self.first);
        let now = |chunks: u32| gains.at(self.tracks, place(chunks as f64 * CHUNK as f64 / RATE as f64).unwrap_or(self.length), self.length);
        let (mut was, mut mixed) = (now(0), Vec::new());
        for chunk in 1u32.. {
            if !wanted() {
                break;
            }
            let samples: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect();
            let gains = now(chunk);
            mix(&samples, &was, &gains, &mut mixed);
            was = gains;
            if to.write_all(&mixed).is_err() || from.read_exact(&mut bytes).is_err() {
                break;
            }
        }
        drop(to);
        if wanted() {
            // It plays what it still has, then ends by itself.
            let _ = self.heard.wait();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        for child in [&mut self.read, &mut self.heard] {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waveform_is_high_where_it_is_loud_and_flat_where_it_is_not() {
        let mut samples = vec![0i16; 960];
        samples[480..].fill(i16::MIN);
        let bars = bars(&samples, 96);
        assert_eq!((bars.len(), bars[0], bars[47], bars[48], bars[95]), (96, 0.0, 0.0, 1.0, 1.0));
        assert_eq!(super::bars(&[], 9), vec![0.0; 9]);
        assert_eq!(super::bars(&[i16::MAX; 5], 9).len(), 9);
    }

    #[test]
    fn tracks_are_added_up_each_as_loud_as_it_is_set() {
        let mut out = Vec::new();
        // Two tracks, one frame: 100 and 200 on the left, 0 and -40 right.
        mix(&[100, 0, 200, -40], &[1.0, 0.5], &[1.0, 0.5], &mut out);
        let heard: Vec<i16> = out.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect();
        assert_eq!(heard, [200, -20]);
        mix(&[30000, 0, 30000, 0], &[2.0, 2.0], &[2.0, 2.0], &mut out);
        assert_eq!(out[..2], i16::MAX.to_le_bytes());
    }

    #[test]
    fn one_that_is_off_is_not_heard_whatever_its_volume() {
        let gains = Gains::default();
        gains.set(&[Voice { volume: 150, ..Voice::default() }, Voice { on: false, ..Voice::default() }]);
        assert_eq!(gains.at(3, 1.0, 9.0), [1.5, 0.0, 0.0]);
    }
}
