//! The last while of what programs played, a track for each, in memory that is
//! there for as long as something of that program is kept. All tracks are of one
//! clock: that of the pictures.

use std::time::Duration;

/// Left and right.
pub type Frame = [i16; 2];

const SECOND: i128 = 1_000_000_000;
/// A sound this far from where it is due is not a clock that runs a little
/// fast or slow but one that stood still.
const APART: i128 = SECOND / 20;
/// What a clock may be off before it is followed: more than what it says varies
/// by from turn to turn. It is followed by a frame each turn, which
/// nobody hears.
const OFF: i128 = SECOND / 200;

/// One program's.
#[derive(Clone, Debug, Default)]
struct Track {
    /// None for as long as nothing is to be heard on it.
    frames: Vec<Frame>,
    /// How many frames there were when it was last heard.
    last: u64,
}

#[derive(Debug)]
pub struct Sound {
    rate: u32,
    /// Frames each track has room for.
    room: usize,
    tracks: Vec<Track>,
    /// The time of the first frame ever, and how many there were since: a
    /// frame's place in its track is its number, going around.
    since: Duration,
    count: u64,
    /// How far off its clock has been of late, evened out: what a turn says of
    /// itself varies by milliseconds.
    off: i128,
    /// How many of the last are there to be had.
    kept: u64,
}

fn sample(value: f32) -> i16 {
    // One that is no number becomes 0.
    (value * 32767.0).clamp(-32768.0, 32767.0) as i16
}

impl Sound {
    /// `tracks` of them, each of the last `seconds`.
    pub fn new(tracks: usize, seconds: usize, rate: u32) -> Self {
        let room = (seconds * rate as usize).max(1);
        Sound {
            rate,
            room,
            tracks: vec![Track::default(); tracks],
            since: Duration::ZERO,
            count: 0,
            off: 0,
            kept: 0,
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn tracks(&self) -> usize {
        self.tracks.len()
    }

    fn nanoseconds(&self, frames: u64) -> i128 {
        i128::from(frames) * SECOND / i128::from(self.rate.max(1))
    }

    /// When the next frame is due.
    fn due(&self) -> i128 {
        self.since.as_nanos() as i128 + self.nanoseconds(self.count)
    }

    /// Begins anew with the next that comes.
    pub fn clear(&mut self) {
        self.count = 0;
        self.off = 0;
        self.kept = 0;
        self.tracks.fill(Track::default());
    }

    fn add(&mut self, frame: impl Fn(usize) -> Frame) {
        let at = (self.count % self.room as u64) as usize;
        for (index, track) in self.tracks.iter_mut().enumerate() {
            if let Some(place) = track.frames.get_mut(at) {
                *place = frame(index);
            }
        }
        self.count += 1;
        self.kept = (self.kept + 1).min(self.room as u64);
    }

    /// Takes in `frames` that begin at `at`. `sides` are their samples, left
    /// and right of each track in turn; one that is short is silent.
    pub fn push(&mut self, at: Duration, frames: usize, sides: &[Vec<f32>]) {
        if self.kept == 0 {
            self.count = 0;
            self.since = at;
        }
        let late = at.as_nanos() as i128 - self.due();
        let missing = late * i128::from(self.rate) / SECOND;
        if late < -APART || missing > self.room as i128 {
            self.clear();
            self.since = at;
        } else if late > APART {
            (0..missing).for_each(|_| self.add(|_| [0; 2]));
            self.off = 0;
        } else {
            self.off += (late - self.off) / 16;
        }
        let loud = |side: usize| {
            let samples = sides.get(side).into_iter().flatten();
            samples.copied().any(|value| !hushed(sample(value)))
        };
        let loud: Vec<_> = (0..self.tracks.len())
            .map(|track| loud(track * 2) || loud(track * 2 + 1))
            .collect();
        for (track, _) in self.tracks.iter_mut().zip(&loud).filter(|(_, loud)| **loud) {
            track.frames.resize(self.room, [0; 2]);
        }
        let of = |side: usize, n: usize| {
            let samples = sides.get(side).map_or(&[][..], Vec::as_slice);
            sample(samples.get(n).copied().unwrap_or(0.0))
        };
        let frame = |n: usize| move |track: usize| [of(track * 2, n), of(track * 2 + 1, n)];
        let (slow, fast) = (self.off > OFF, self.off < -OFF);
        for n in usize::from(fast)..frames {
            self.add(frame(n));
        }
        if slow && frames > 0 {
            self.add(frame(frames - 1));
        }
        for (track, loud) in self.tracks.iter_mut().zip(loud) {
            if loud {
                track.last = self.count;
            } else if self.count - track.last > self.room as u64 {
                track.frames = Vec::new();
            }
        }
    }

    /// Whether nothing on a track is as late as `from`.
    pub fn silent_since(&self, track: usize, from: Duration) -> bool {
        let track = self.tracks.get(track).filter(|t| !t.frames.is_empty());
        let end = |t: &Track| self.since.as_nanos() as i128 + self.nanoseconds(t.last);
        track.is_none_or(|t| end(t) < from.as_nanos() as i128)
    }

    /// `frames` of a track from `from` on; silence where there is nothing.
    pub fn cut(&self, track: usize, from: Duration, frames: usize) -> Vec<Frame> {
        let track = self.tracks.get(track).map_or(&[][..], |t| &t.frames);
        if track.is_empty() {
            return vec![[0; 2]; frames];
        }
        let after = from.as_nanos() as i128 - self.since.as_nanos() as i128;
        let first = (after * i128::from(self.rate) + SECOND / 2).div_euclid(SECOND);
        let there = i128::from(self.count - self.kept)..i128::from(self.count);
        let numbers = first..first + frames as i128;
        let frame = |n: i128| match there.contains(&n) {
            true => track[(n as u64 % self.room as u64) as usize],
            false => [0; 2],
        };
        numbers.map(frame).collect()
    }
}

/// All of `tracks` at once, no louder than there is room for.
pub fn mix(tracks: &[Vec<Frame>]) -> Vec<Frame> {
    let longest = tracks.iter().map(Vec::len).max().unwrap_or(0);
    let mut all = vec![[0i16; 2]; longest];
    for track in tracks {
        for (onto, frame) in all.iter_mut().zip(track) {
            *onto = [0, 1].map(|side: usize| onto[side].saturating_add(frame[side]));
        }
    }
    all
}

/// Below this is what a mixer makes of nothing.
fn hushed(sample: i16) -> bool {
    sample.unsigned_abs() < 4
}

/// Whether nothing is to be heard.
pub fn silent(frames: &[Frame]) -> bool {
    frames.iter().flatten().all(|&s| hushed(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    /// Ten frames of `level`, left on the first track, right on the second.
    fn turn(level: f32) -> Vec<Vec<f32>> {
        vec![vec![level; 10], vec![], vec![], vec![level; 10]]
    }

    /// A frame each millisecond, a hundred of them kept.
    fn sound() -> Sound {
        let mut sound = Sound::new(2, 1, 1000);
        sound.room = 100;
        sound
    }

    fn lefts(sound: &Sound, from: u64, frames: usize) -> Vec<i16> {
        let cut = sound.cut(0, MS(from), frames);
        cut.iter().map(|f| f[0]).collect()
    }

    #[test]
    fn tracks_together_are_as_long_as_the_longest_and_no_louder_than_there_is_room() {
        let mixed = mix(&[
            vec![[1, 2], [30_000, -30_000]],
            vec![[10, 20], [9_000, -9_000], [5, 5]],
        ]);
        assert_eq!(mixed, [[11, 22], [i16::MAX, i16::MIN], [5, 5]]);
        assert!(mix(&[]).is_empty());
    }

    #[test]
    fn each_track_has_its_own_and_silence_where_nothing_was() {
        let mut sound = sound();
        sound.push(MS(1000), 10, &turn(1.0));
        assert_eq!(lefts(&sound, 998, 4), [0, 0, 32767, 32767]);
        assert_eq!(sound.cut(1, MS(1009), 2), [[0, 32767], [0, 0]]);
        assert!(silent(&sound.cut(7, MS(1000), 3)));
        assert!(!silent(&sound.cut(0, MS(1000), 3)));
    }

    #[test]
    fn a_track_takes_memory_only_while_something_of_it_is_kept() {
        let mut sound = sound();
        let there = |sound: &Sound| [0, 1].map(|t: usize| !sound.tracks[t].frames.is_empty());
        let one = |level| vec![vec![level; 10]];
        sound.push(MS(1000), 10, &one(0.0));
        assert_eq!(there(&sound), [false, false]);
        sound.push(MS(1010), 10, &one(1.0));
        assert_eq!(there(&sound), [true, false]);
        assert_eq!(lefts(&sound, 1009, 2), [0, 32767]);
        assert!(!sound.silent_since(0, MS(1015)) && sound.silent_since(0, MS(1025)));
        assert!(sound.silent_since(1, MS(0)) && sound.silent_since(7, MS(0)));
        for n in 2..12 {
            sound.push(MS(1000 + n * 10), 10, &one(0.0));
            assert!(there(&sound)[0], "{n}: its end is still kept");
        }
        sound.push(MS(1120), 10, &one(0.0));
        assert_eq!(there(&sound), [false, false]);
        sound.push(MS(1130), 10, &one(1.0));
        sound.clear();
        assert_eq!(there(&sound), [false, false]);
    }

    #[test]
    fn a_pause_is_as_long_as_it_was() {
        let mut sound = sound();
        sound.push(MS(1000), 10, &turn(0.5));
        sound.push(MS(1070), 10, &turn(1.0));
        assert_eq!(lefts(&sound, 1009, 2), [16383, 0]);
        assert_eq!(lefts(&sound, 1069, 2), [0, 32767]);
    }

    #[test]
    fn only_the_last_while_is_kept() {
        let mut sound = sound();
        for n in 0..30 {
            sound.push(MS(1000 + n * 10), 10, &turn(1.0));
        }
        assert_eq!(lefts(&sound, 1199, 2), [0, 32767]);
        assert_eq!(lefts(&sound, 1299, 2), [32767, 0]);
    }

    #[test]
    fn accepts_a_clock_a_little_off_and_follows_it() {
        // Turns say they are 10.05 ms apart, and have 10 frames: over ten
        // seconds that is 50 ms.
        let mut sound = sound();
        let at = |n: u64| Duration::from_micros(1_000_000 + n * 10_050);
        for n in 0..1000 {
            sound.push(at(n), 10, &turn(1.0));
        }
        let off = sound.due() - at(1000).as_nanos() as i128;
        assert!(off.abs() <= OFF * 2, "{off} ns");
        assert!(!lefts(&sound, at(995).as_millis() as u64, 40).contains(&0));
    }

    #[test]
    fn rejects_what_was_kept_when_the_clock_goes_back_or_far_ahead() {
        for next in [500, 9000] {
            let mut sound = sound();
            sound.push(MS(1000), 10, &turn(1.0));
            sound.push(MS(next), 10, &turn(1.0));
            assert_eq!(lefts(&sound, next, 1), [32767]);
            assert_eq!(lefts(&sound, 1000, 1), [0], "{next}");
        }
    }

    #[test]
    fn what_is_too_loud_or_no_number_does_no_harm() {
        let values = [9.0, -9.0, f32::NAN, f32::INFINITY].map(sample);
        assert_eq!(values, [32767, -32768, 0, 32767]);
    }
}
