//! The beats in time, and the shape each has on the trace.
//!
//! How fast it beats, how tall and how evenly are readings ([`Drive`]); a beat takes them as
//! they are when it begins and keeps them, so the trace is a record and not a wave that
//! changes behind one's back.

use std::collections::VecDeque;

/// How long the longest wave of a beat takes, in seconds, when there is time for it.
const WAVE: f32 = 0.62;
/// Where in it the tall one is: what is felt as the beat.
const PEAK: f32 = 0.225;
/// Seconds of beats that are kept.
const KEPT: f64 = 40.0;

/// What drives the heart now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    /// Beats a minute.
    pub rate: f32,
    /// How tall the next beat is, 0 to 1.
    pub tall: f32,
    /// How unevenly it beats, 0 to 1.
    pub uneven: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    /// When it began, in seconds.
    pub at: f64,
    /// Seconds to the next one.
    pub gap: f32,
    pub drive: Drive,
}

impl Beat {
    /// Its waves are pressed together where the next beat comes before they are over.
    fn pace(&self) -> f32 {
        (self.gap / WAVE).min(1.0)
    }

    /// When it is felt.
    pub fn peak(&self) -> f64 {
        self.at + f64::from(PEAK * self.pace())
    }

    /// How high the trace is `after` seconds into it, about -0.25 to 1.
    pub fn height(&self, after: f32) -> f32 {
        wave(after / self.pace()) * (0.4 + 0.6 * self.drive.tall)
    }
}

/// The five waves of a heartbeat, `t` seconds after it began.
fn wave(t: f32) -> f32 {
    let hill = |at: f32, wide: f32, high: f32| high * (-((t - at) / wide).powi(2)).exp();
    hill(0.10, 0.030, 0.13)
        + hill(0.195, 0.011, -0.14)
        + hill(PEAK, 0.013, 1.0)
        + hill(0.258, 0.013, -0.25)
        + hill(0.43, 0.055, 0.24)
}

/// Where a beat's line needs its points, in seconds of [`wave`]: close where it is steep.
pub const STEPS: [f32; 31] = [
    0.0, 0.04, 0.06, 0.08, 0.1, 0.12, 0.14, 0.165, 0.18, 0.19, 0.2, 0.208, 0.215, 0.22, 0.225,
    0.23, 0.235, 0.242, 0.25, 0.258, 0.266, 0.28, 0.3, 0.33, 0.36, 0.39, 0.42, 0.45, 0.49, 0.54,
    0.6,
];

#[derive(Debug, Default)]
pub struct Heart {
    beats: VecDeque<Beat>,
    /// How many there were: what an uneven beat takes its turn from.
    count: u32,
}

/// How far off a beat would be with nothing even about it, -0.45 to 0.75: a late one, as after a
/// wait, is what one sees best.
pub fn stagger(count: u32) -> f32 {
    let mixed = count.wrapping_mul(0x9E37_79B1);
    let mixed = (mixed ^ mixed >> 15).wrapping_mul(0x85EB_CA77);
    (mixed >> 16) as f32 / 65535.0 * 1.2 - 0.45
}

impl Heart {
    /// One that has beaten so, the oldest first.
    pub fn of(beats: Vec<Beat>) -> Self {
        Self { count: 0, beats: beats.into() }
    }

    /// Goes on to `now`. Every beat that begins until then takes `drive`; the last of them is
    /// answered.
    pub fn run(&mut self, now: f64, drive: Drive) -> Option<&Beat> {
        let next = self.beats.back().map_or(now, |last| last.at + f64::from(last.gap));
        // nobody looked for a while, or the machine slept: it does not catch up
        let mut next = if now - next > KEPT { now } else { next };
        let before = self.count;
        while next <= now {
            self.count = self.count.wrapping_add(1);
            let gap = 60.0 / drive.rate.max(1.0) * (1.0 + drive.uneven * stagger(self.count));
            self.beats.push_back(Beat { at: next, gap, drive });
            next += f64::from(gap);
        }
        while self.beats.front().is_some_and(|beat| now - beat.at > KEPT) {
            self.beats.pop_front();
        }
        self.beats.back().filter(|_| self.count != before)
    }

    /// How far it is from the last beat to the next, 0 to 1.
    pub fn between(&self, now: f64) -> f32 {
        let beat = self.beats.iter().rfind(|beat| beat.at <= now);
        beat.map_or(0.0, |beat| ((now - beat.at) as f32 / beat.gap).clamp(0.0, 1.0))
    }

    /// The beats, the oldest first.
    pub fn beats(&self) -> impl DoubleEndedIterator<Item = &Beat> {
        self.beats.iter()
    }

    /// How high the trace is at `now`.
    pub fn height(&self, now: f64) -> f32 {
        let beat = self.beats.iter().rfind(|beat| beat.at <= now);
        beat.map_or(0.0, |beat| beat.height((now - beat.at) as f32))
    }

    /// How much of the last beat is still felt at `now`: 1 at its peak, then fading.
    pub fn felt(&self, now: f64) -> f32 {
        let since = self.beats.iter().rev().map(|beat| (now - beat.peak()) as f32);
        // it swells for a moment before the peak
        let felt = since.map(|t| if t < 0.0 { (t / 0.045).exp() } else { (-t / 0.17).exp() });
        felt.take(6).fold(0.0, f32::max)
    }

    /// A beat's points: how long after its beginning, and how high.
    pub fn points(beat: &Beat) -> impl Iterator<Item = (f32, f32)> + '_ {
        let pace = beat.pace();
        // and one between each two, so that no corner shows
        let between = STEPS.windows(2).flat_map(|pair| [pair[0], (pair[0] + pair[1]) / 2.0]);
        let steps = between.chain(STEPS.last().copied());
        steps.map(move |t| (t * pace, beat.height(t * pace)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALM: Drive = Drive { rate: 60.0, tall: 1.0, uneven: 0.0 };

    fn gaps(drive: Drive) -> Vec<f32> {
        let mut heart = Heart::default();
        for frame in 0..300 {
            heart.run(f64::from(frame) * 0.1, drive);
        }
        heart.beats().map(|beat| beat.gap).collect()
    }

    #[test]
    fn it_beats_as_often_as_it_is_told() {
        assert_eq!(gaps(CALM).len(), 30);
        assert_eq!(gaps(Drive { rate: 180.0, ..CALM }).len(), 90);
        assert!(gaps(CALM).iter().all(|&gap| gap == 1.0));
    }

    #[test]
    fn waiting_makes_it_uneven_and_not_much_slower() {
        let gaps = gaps(Drive { uneven: 1.0, ..CALM });
        let (least, most) = gaps.iter().fold((9.0f32, 0.0f32), |(a, b), &g| (a.min(g), b.max(g)));
        assert!(least < 0.75 && most > 1.4, "{least} to {most}");
        assert!((20..=32).contains(&gaps.len()), "{}", gaps.len());
    }

    #[test]
    fn a_beat_is_felt_at_its_peak_and_the_trace_is_highest_there() {
        let mut heart = Heart::default();
        heart.run(0.0, CALM);
        assert!((heart.felt(f64::from(PEAK)) - 1.0).abs() < 1e-3);
        assert!(heart.felt(0.9) < 0.05);
        assert!((heart.height(f64::from(PEAK)) - 1.0).abs() < 0.03);
        assert!(heart.height(0.9).abs() < 1e-3);
    }

    #[test]
    fn a_fast_beat_is_over_when_the_next_begins() {
        let beat = Beat { at: 0.0, gap: 0.33, drive: Drive { rate: 180.0, ..CALM } };
        assert!(beat.height(0.33).abs() < 0.02, "{}", beat.height(0.33));
        assert!(beat.peak() < 0.15);
    }

    #[test]
    fn each_beat_is_answered_as_it_begins() {
        let mut heart = Heart::default();
        let began = (0..50).filter(|frame| heart.run(f64::from(*frame) * 0.1, CALM).is_some());
        assert_eq!(began.collect::<Vec<_>>(), [0, 10, 20, 30, 40]);
    }

    #[test]
    fn a_long_sleep_is_not_made_up_for() {
        let mut heart = Heart::default();
        heart.run(0.0, CALM);
        heart.run(90_000.0, CALM);
        assert_eq!(heart.beats().count(), 1);
    }
}
