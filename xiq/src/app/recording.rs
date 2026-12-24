//! That something is being recorded: the red dot and the time beside the
//! clock, on every monitor and whatever else the bar hides.

use super::*;

/// "0:07", or with hours "1:02:07".
fn told(since: Instant) -> String {
    let s = since.elapsed().as_secs();
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

impl AppState {
    pub(super) fn set_recording(&mut self, since: Option<Instant>) {
        self.recording = since;
        if self.tell_recorded() {
            self.recording_shown();
        }
    }

    /// Has the time told follow; whether it is another now.
    pub(super) fn tell_recorded(&mut self) -> bool {
        let told = self.recording.map(told);
        let changed = self.model.recording != told;
        self.model.recording = told;
        changed
    }

    fn recording_shown(&mut self) {
        self.dirty();
        // They are placed beside the clock's pill, which grows or shrinks.
        self.dirty_drop(Kind::Np);
        self.dirty_drop(Kind::Cal);
        self.dirty_xlip();
    }

    /// The clock is in the bar: the user's wish, or the red dot has to be
    /// somewhere.
    pub(super) fn clock_shown(&self, name: &str) -> bool {
        self.bar_prefs.clock(name) || self.recording.is_some()
    }

    /// Has the user pick something to record, or ends what is recorded.
    pub(super) fn record(&mut self) {
        if let Some(b) = self.backend.as_ref() {
            b.record();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Recorded for `seconds`.
    fn app(seconds: u64) -> AppState {
        let mut app = AppState::default();
        app.set_recording(Instant::now().checked_sub(Duration::from_secs(seconds)));
        app
    }

    #[test]
    fn the_time_is_told_while_something_is_recorded() {
        for (seconds, said) in [(0, "0:00"), (67, "1:07"), (3727, "1:02:07")] {
            let mut app = app(seconds);
            assert_eq!(app.model.recording.as_deref(), Some(said));
            assert_eq!(app.tick_every(), crate::tick::Tick::Second);
            app.set_recording(None);
            assert_eq!(app.model.recording, None);
        }
    }

    #[test]
    fn the_clock_is_shown_with_the_dot_though_it_is_switched_off() {
        let mut app = app(1);
        let mut hidden = app.bar_prefs.of("A");
        hidden.clock = false;
        app.bar_prefs.monitors.insert("A".into(), hidden);
        assert!(app.clock_shown("A"));
        app.set_recording(None);
        assert!(!app.clock_shown("A"));
    }
}
