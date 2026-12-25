//! What is on screen asks of the loop: which widgets' data has to be
//! gathered, and how often the clock timer has to fire. Widgets of a monitor
//! that isn't there ask for nothing.

use super::widget::Widgets;
use super::AppState;
use crate::services::sys::Topics;
use crate::tick::Tick;
use crate::widgets::{audio, player, W};

/// What the shown widgets need.
#[derive(Default, Debug, PartialEq)]
pub(super) struct Needs {
    /// Live sound: the wave player and the audio meter.
    pub capture: bool,
    pub wave: bool,
    /// The audio meter alone: the level it shows.
    pub meter: bool,
    pub vinyl: bool,
    /// A now-playing widget: its position moves while a track plays.
    pub player: bool,
    /// An analog clock's second hand.
    pub second_hand: bool,
    /// The stats rings, which pulse while charging.
    pub stats: bool,
    /// Of the sys worker's snapshot (networks, Bluetooth, sound, ...).
    pub snapshot: Topics,
    /// The 2 s samples behind the graphs.
    pub samples: bool,
}

impl Needs {
    pub fn of(widgets: &Widgets, there: impl Fn(&str) -> bool) -> Self {
        let mut needs = Self::default();
        for ((kind, _), widget) in widgets.0.iter().filter(|((_, out), _)| there(out)) {
            let kind = *kind;
            let wave = kind == W::Np && widget.style == player::WAVE;
            let meter = kind == W::Audio && widget.style == audio::METER;
            needs.capture |= wave || meter;
            needs.meter |= meter;
            needs.wave |= wave;
            needs.vinyl |= kind == W::Np && widget.style == player::VINYL;
            needs.player |= kind == W::Np;
            needs.second_hand |= kind == W::Clock && widget.style == 2;
            needs.stats |= kind == W::Stats;
            needs.snapshot = needs.snapshot | kind.topics();
            needs.samples |= kind.needs_samples();
        }
        needs
    }

    /// What is left of them while a game (any fullscreen window) has the
    /// focus: nothing moves for show, as every frame of it takes time on the
    /// CPU, the GPU and in the compositor from the game's. What tells
    /// something, as a clock or a track's position, goes on.
    fn resting(self) -> Self {
        Self { capture: false, wave: false, meter: false, vinyl: false, ..self }
    }
}

/// What can't wait for the next minute.
#[derive(Default, Clone, Copy)]
struct Seconds {
    /// niri and Hyprland follow xiq's theme and gaps through their configs.
    compositor_files: bool,
    /// No change events for volume or brightness: they're polled.
    polled_levels: bool,
    /// A read-back or a memory trim is owed.
    owed: bool,
    /// Machine stats are sampled: a popup, graphs or a bar that shows them.
    sampling: bool,
    /// A track's position moves where it shows.
    position: bool,
    /// An audio capture is wanted and waits to be tried again.
    capture: bool,
    /// The time beside the red dot goes on.
    recording: bool,
}

impl Seconds {
    fn tick(self) -> Tick {
        let any = self.compositor_files || self.polled_levels || self.owed || self.sampling || self.position || self.capture || self.recording;
        if any {
            Tick::Second
        } else {
            Tick::Minute
        }
    }
}

impl AppState {
    pub(super) fn widget_needs(&self) -> Needs {
        let needs = Needs::of(&self.widgets, |name| self.outs.iter().any(|o| !o.gone && o.name == name));
        if self.model.comp.fullscreen {
            needs.resting()
        } else {
            needs
        }
    }

    /// How often the clock timer has to fire as things stand.
    pub fn tick_every(&self) -> Tick {
        let needs = self.widget_needs();
        Seconds {
            compositor_files: self.backend.as_ref().is_some_and(|b| matches!(b.name(), "niri" | "hyprland")),
            polled_levels: self.vol_events.is_none() || (self.backlight_watch.is_none() && self.backlight.is_some()),
            owed: self.resync_pending || self.trim_due,
            sampling: needs.samples || self.sys_ext.target() > 0.0 || (0..self.outs.len()).any(|i| self.bar_shows(i)),
            position: (self.np_ext.target() > 0.0 || needs.player) && self.model.np.playing,
            capture: needs.capture && self.wdata.peak.is_none(),
            recording: self.recording.is_some(),
        }
        .tick()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wave player, an analog clock and network graphs, all on "A".
    fn widgets() -> Widgets {
        Widgets::parse(
            r#"{"np@A":{"output":"A","x":0,"y":0,"style":5},
                "clock@A":{"output":"A","x":0,"y":0,"style":2},
                "net@A":{"output":"A","x":0,"y":0,"style":0},
                "audio@B":{"output":"B","x":0,"y":0,"style":0}}"#,
        )
    }

    #[test]
    fn accepts_what_the_widgets_of_a_monitor_that_is_there_need() {
        let needs = Needs::of(&widgets(), |out| out == "A");
        assert!(needs.capture && needs.wave && needs.player && needs.second_hand);
        assert!(needs.snapshot == Topics::NET && needs.samples);
        assert!(!needs.vinyl && !needs.stats && !needs.meter);
    }

    #[test]
    fn rejects_every_need_of_widgets_on_monitors_that_are_not_there() {
        assert_eq!(Needs::of(&widgets(), |out| out == "nested"), Needs::default());
    }

    #[test]
    fn a_game_rests_what_moves_for_show_and_nothing_that_tells_something() {
        let needs = Needs::of(&widgets(), |_| true).resting();
        assert!(!needs.capture && !needs.wave && !needs.vinyl);
        assert!(needs.player && needs.second_hand && needs.snapshot == (Topics::NET | Topics::SOUND) && needs.samples);
    }

    #[test]
    fn accepts_a_tick_a_second_for_anything_that_cannot_wait() {
        let one = |set: fn(&mut Seconds)| {
            let mut seconds = Seconds::default();
            set(&mut seconds);
            seconds.tick()
        };
        let all: [fn(&mut Seconds); 6] = [
            |s| s.compositor_files = true,
            |s| s.polled_levels = true,
            |s| s.owed = true,
            |s| s.sampling = true,
            |s| s.position = true,
            |s| s.capture = true,
        ];
        assert!(all.into_iter().all(|set| one(set) == Tick::Second));
    }

    #[test]
    fn rejects_a_tick_a_second_when_only_the_clock_shows_minutes() {
        assert_eq!(Seconds::default().tick(), Tick::Minute);
    }
}
