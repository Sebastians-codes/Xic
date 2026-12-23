//! Key repeat: which held key repeats and when next. Pure: time is passed in,
//! and with no key held there is nothing to wait for.

use std::time::Duration;

use crate::input::bindings::Command;

#[derive(Debug)]
struct Held {
    code: u32,
    command: Command,
    due: Duration,
}

#[derive(Debug, Default)]
pub struct Repeat {
    /// Between repeats; `None` while keys do not repeat.
    interval: Option<Duration>,
    delay: Duration,
    held: Option<Held>,
}

impl Repeat {
    /// The host's `repeat_info`: times per second and the first delay.
    pub fn configure(&mut self, rate: u32, delay: Duration) {
        self.interval = (rate > 0).then(|| Duration::from_secs(1) / rate.min(1000));
        self.delay = delay;
        if self.interval.is_none() {
            self.held = None;
        }
    }

    /// A key that repeats went down.
    pub fn start(&mut self, code: u32, command: Command, now: Duration) {
        self.held = self.interval.map(|_| Held {
            code,
            command,
            due: now.saturating_add(self.delay),
        });
    }

    /// A key came up.
    pub fn release(&mut self, code: u32) {
        if self.held.as_ref().is_some_and(|h| h.code == code) {
            self.held = None;
        }
    }

    pub fn stop(&mut self) {
        self.held = None;
    }

    pub fn due(&self) -> Option<Duration> {
        self.held.as_ref().map(|h| h.due)
    }

    /// The key to repeat, if it is due; the next one is then an interval on.
    /// Repeats missed while we were busy are not made up.
    pub fn fire(&mut self, now: Duration) -> Option<u32> {
        let interval = self.interval?;
        let held = self.held.as_mut().filter(|h| h.due <= now)?;
        held.due = held.due.saturating_add(interval);
        if held.due <= now {
            held.due = now.saturating_add(interval);
        }
        Some(held.code)
    }

    /// Whether the repeating key still means this.
    pub fn is_of(&self, command: &Command) -> bool {
        self.held.as_ref().is_some_and(|h| &h.command == command)
    }
}

#[cfg(test)]
mod tests {
    use layout::Action;

    use super::*;

    const GROW: Command = Command::Layout(Action::GrowWidth);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn started() -> Repeat {
        let mut repeat = Repeat::default();
        repeat.configure(25, ms(600));
        repeat.start(35, GROW, ms(1000));
        repeat
    }

    #[test]
    fn fires_after_the_delay_and_then_every_interval() {
        let mut repeat = started();
        assert_eq!(repeat.due(), Some(ms(1600)));
        assert_eq!(repeat.fire(ms(1599)), None);
        assert_eq!(repeat.fire(ms(1600)), Some(35));
        assert_eq!(repeat.due(), Some(ms(1640)));
        assert!(repeat.is_of(&GROW));
        assert!(!repeat.is_of(&Command::Layout(Action::ShrinkWidth)));
    }

    #[test]
    fn missed_repeats_are_not_made_up() {
        let mut repeat = started();
        assert_eq!(repeat.fire(ms(9000)), Some(35));
        assert_eq!(repeat.fire(ms(9000)), None);
        assert_eq!(repeat.due(), Some(ms(9040)));
    }

    #[test]
    fn only_the_held_key_coming_up_ends_it() {
        let mut repeat = started();
        repeat.release(36);
        assert!(repeat.due().is_some());
        repeat.release(35);
        assert_eq!((repeat.due(), repeat.fire(ms(9000))), (None, None));
    }

    #[test]
    fn nothing_is_armed_when_the_host_says_not_to_repeat() {
        let mut repeat = Repeat::default();
        repeat.start(35, GROW, ms(0));
        assert_eq!(repeat.due(), None);
        let mut repeat = started();
        repeat.configure(0, ms(600));
        assert_eq!(repeat.due(), None);
    }
}
