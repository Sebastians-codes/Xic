//! The bar's heart (`Part::Pulse`): it beats as pulse says, and a click opens pulse.
//!
//! An open pulse tells of each beat as it begins (`xiq heart`), so that the two beat together;
//! while none is open its recorder says every five seconds how fast it beats, and the beats are
//! made here. With neither it goes by the load that is looked at for the bar anyway (`sys_tick`).
//!
//! Each picture of a beat has the compositor compose the monitor. So only the bars that show the
//! heart are drawn, between two beats nothing wakes, and nothing moves where nobody sees it or
//! beside a game: there only the colour changes, and only by as much as one sees.

use super::*;
use crate::bar::heart::{self, Look, SWELL};
use crate::bar::parts::Part;
use crate::ipc::Said;
use crate::launcher::desktop::App;

/// pulse, as the desktop knows it, and what its window is called.
const APP: &str = "pulse.desktop";
const TITLE: &str = "pulse";
/// For how long what was said holds: by one that tells of each beat, and by the recorder.
const BEATS: Duration = Duration::from_secs(4);
const RECORDS: Duration = Duration::from_secs(12);
/// A beat that is to be told of may come so much later than it was said to.
const LATE: Duration = Duration::from_millis(400);
/// From one picture of a beat to the next.
const PICTURE: Duration = Duration::from_millis(16);
/// A monitor that took no picture for so long is off.
const ASLEEP: Duration = Duration::from_millis(1500);
/// A change of the rate that shows in the colour.
const SEEN: f32 = 6.0;

#[derive(Clone, Copy, Debug)]
struct Beat {
    at: Instant,
    gap: f32,
    rate: f32,
    tall: f32,
}

#[derive(Default)]
pub struct Heart {
    said: Option<(Said, Instant)>,
    beat: Option<Beat>,
    /// The rate it had the colour of before this beat.
    was: f32,
    count: u32,
    /// What it is drawn with.
    look: Look,
    drawn_at: Option<Instant>,
}

impl Heart {
    pub fn look(&self) -> Look {
        self.look
    }

    /// What was said and still holds.
    fn told(&self, now: Instant) -> Option<Said> {
        let holds = |said: &Said| if said.gap.is_some() { BEATS } else { RECORDS };
        self.said.filter(|(said, at)| now.saturating_duration_since(*at) < holds(said)).map(|(said, _)| said)
    }

    /// Takes what a pulse says. Of two it follows the one it did, and sooner one that is seen
    /// than the recorder.
    fn hear(&mut self, said: Said, now: Instant) {
        if self.told(now).is_some_and(|held| held.from != said.from && (held.gap.is_some() || said.gap.is_none())) {
            return;
        }
        self.said = Some((said, now));
        if let Some(gap) = said.gap {
            self.begin(Beat { at: now, gap, rate: said.rate, tall: said.tall });
        }
    }

    fn begin(&mut self, beat: Beat) {
        self.was = self.beat.map_or(beat.rate, |last| last.rate);
        self.beat = Some(beat);
    }

    /// How it beats now, where nobody says it by the load: rate, how tall and how uneven.
    fn drive(&self, load: f32, now: Instant) -> [f32; 3] {
        self.told(now).map_or([heart::rate(load), (load * 4.0).min(1.0), 0.0], |said| [said.rate, said.tall, said.uneven])
    }

    /// When the next beat begins, if none is told of before.
    fn next(&self, now: Instant) -> Option<Instant> {
        let beat = self.beat?;
        let late = if self.told(now).is_some_and(|said| said.gap.is_some()) { LATE } else { Duration::ZERO };
        Some(beat.at + Duration::from_secs_f32(beat.gap) + late)
    }

    /// Goes on to `now`.
    fn run(&mut self, load: f32, now: Instant) {
        if self.next(now).is_some_and(|next| now < next) {
            return;
        }
        let [rate, tall, uneven] = self.drive(load, now);
        self.count = self.count.wrapping_add(1);
        let gap = 60.0 / rate.max(1.0) * (1.0 + uneven * heart::stagger(self.count));
        // (From where it was due, so that it keeps the time; not after it stood still.)
        let due = self.next(now).filter(|due| now - *due < Duration::from_millis(100));
        self.begin(Beat { at: due.unwrap_or(now), gap, rate, tall });
    }

    /// How it looks then.
    fn at(&self, now: Instant) -> Look {
        let Some(beat) = self.beat else { return self.look };
        let after = now.saturating_duration_since(beat.at).as_secs_f32();
        // The colour goes over from beat to beat, as far as this one has come.
        let part = (after / (heart::begins(beat.gap) + 0.25)).min(1.0);
        let swell = heart::felt(after, beat.gap) * (0.4 + 0.6 * beat.tall.clamp(0.0, 1.0)) * SWELL;
        Look { rate: self.was + (beat.rate - self.was) * part, swell }
    }

    /// How long until there is another picture of it, where it beats.
    fn wait(&self, now: Instant) -> Option<Duration> {
        let (beat, next) = (self.beat?, self.next(now)?);
        let begins = beat.at + Duration::from_secs_f32(heart::begins(beat.gap));
        if now < begins {
            return Some(begins - now);
        }
        // (Once more after the last of it, for the heart at rest.)
        if self.at(now).swell > 0.0 || self.look.swell > 0.0 {
            return Some(self.drawn_at.map_or(Duration::ZERO, |at| PICTURE.saturating_sub(now.saturating_duration_since(at))));
        }
        Some(next.saturating_duration_since(now))
    }
}

/// Whether pulse is among them.
pub(super) fn installed(apps: &[App]) -> bool {
    apps.iter().any(|a| a.id == APP)
}

impl AppState {
    /// The bars that show it now.
    fn hearts(&self) -> impl Iterator<Item = usize> + '_ {
        let shows = |&i: &usize| self.bar_shows(i) && self.bar_prefs.of(&self.outs[i].name).arranged().shows(Part::Pulse);
        (0..self.outs.len()).filter(|_| self.model.has_pulse).filter(shows)
    }

    /// Whether it beats: somebody sees it, and no game is to be disturbed.
    fn heart_beats(&self, now: Instant) -> bool {
        let awake = |i: usize| {
            let bar = &self.outs[i].bar;
            bar.frame_cb.is_none() || bar.frame_at.is_none_or(|at| now.saturating_duration_since(at) < ASLEEP)
        };
        !self.model.comp.fullscreen && self.hearts().any(awake)
    }

    /// A pulse says how it beats.
    pub(super) fn heart_hears(&mut self, said: Said) {
        self.heart.hear(said, Instant::now());
    }

    pub fn next_heart_deadline(&self) -> Option<Duration> {
        let now = Instant::now();
        self.heart_beats(now).then(|| self.heart.wait(now)).flatten()
    }

    /// Goes on with it, and has the bars drawn where it looks another way.
    pub(super) fn step_heart(&mut self, now: Instant) {
        if self.hearts().next().is_none() {
            return;
        }
        let load = self.sys_stats.cpu;
        let look = if self.heart_beats(now) {
            self.heart.run(load, now);
            self.heart.at(now)
        } else {
            let [rate, ..] = self.heart.drive(load, now);
            let seen = (rate - self.heart.look.rate).abs() >= SEEN;
            Look { rate: if seen { rate } else { self.heart.look.rate }, swell: 0.0 }
        };
        let resting = look.swell == 0.0 && self.heart.look.swell == 0.0;
        let soon = self.heart.drawn_at.is_some_and(|at| now.saturating_duration_since(at) < PICTURE);
        if look == self.heart.look || soon || resting && heart::color(look.rate) == heart::color(self.heart.look.rate) {
            return;
        }
        (self.heart.look, self.heart.drawn_at) = (look, Some(now));
        for i in self.hearts().collect::<Vec<_>>() {
            let bar = &mut self.outs[i].bar;
            // (One that has not shown the last picture yet would wake the loop until it has.)
            if bar.frame_cb.is_none() {
                bar.change = Change::Full;
            }
        }
    }

    /// To a window by its number, for a program that shows what runs in it.
    pub(super) fn go_to_numbered(&self, number: u32) -> Result<String, String> {
        let id = number.to_string();
        let Some(backend) = self.backend.as_ref().filter(|_| self.model.comp.windows.iter().any(|w| w.id == id)) else {
            return Err(format!("there is no window {number}"));
        };
        backend.go_to_window(&id);
        Ok(String::new())
    }

    /// A click on it: to the pulse that is open, or else one opens.
    pub(super) fn heart_press(&mut self) {
        // (In hyq a window is called by what runs in it and by its session: `pulse · hyq2`.)
        let named = |title: &str| title.strip_prefix(TITLE).is_some_and(|rest| rest.is_empty() || rest.starts_with(" \u{b7} "));
        let open = self.model.comp.windows.iter().find(|w| named(&w.title)).map(|w| w.id.clone());
        if let (Some(id), Some(b)) = (open, self.backend.as_ref()) {
            return b.go_to_window(&id);
        }
        if let Some(app) = self.dock_app(APP) {
            let argv = app.argv.clone();
            self.spawn_app(&app, argv);
        }
    }
}

#[cfg(test)]
#[path = "heart_tests.rs"]
mod tests;
