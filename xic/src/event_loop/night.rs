//! The night light's hours by the clock on the wall, and each display told
//! how warm it is to be. The time of day is no input: it changes no picture
//! and nothing a client hears.

use std::io;
use std::os::fd::AsFd;

use super::sources::Source;
use super::{Backend, EventLoop};
use crate::backend::wall::{self, Wall, Woken};
use crate::log::Level;
use crate::night::NEUTRAL;
use crate::night::hours::Hours;

/// Without hours only a jump of the clock, as after sleep, is waited for.
const FAR: i64 = 10 * 365 * 24 * 3600;

#[derive(Default)]
pub(super) struct Clock {
    /// Only while the night light is on.
    wall: Option<Wall>,
    /// The hours it goes by; `None` while there is nothing to go by.
    set: Option<Option<Hours>>,
    /// It is the time for warm colours.
    within: bool,
}

impl Clock {
    /// Finds what time it is for `hours`, and waits for when that changes.
    fn follow(&mut self, hours: Option<Hours>) -> io::Result<()> {
        let now = wall::now();
        let minute = wall::minute(now);
        self.set = Some(hours);
        self.within = hours.is_none_or(|h| h.contain(minute));
        let at = hours.map_or(now + FAR, |h| wall::next(now, h.next(minute)));
        let wall = match self.wall.take() {
            Some(wall) => wall,
            None => Wall::new()?,
        };
        self.wall.insert(wall).arm(at)
    }
}

impl EventLoop {
    /// The colour temperature monitor `number` is to have, in kelvin.
    pub fn kelvin(&self, number: u32) -> u32 {
        let night = self.desktop.night();
        let lit = night.on && !self.desktop.game().night_light();
        let monitor = self.desktop.monitor(number).filter(|_| lit);
        monitor.map_or(NEUTRAL, |m| {
            let on = m.connector();
            let covered = !night.fullscreen && self.desktop.covers_top(on);
            night.kelvin_on(on, self.night.within, covered)
        })
    }

    /// Has the clock and the displays go by the settings as they are.
    pub(super) fn follow_night(&mut self) {
        let night = self.desktop.night();
        let wanted = night.on.then_some(night.hours);
        if wanted != self.night.set {
            match wanted {
                Some(hours) => {
                    if let Err(error) = self.night.follow(hours) {
                        crate::log!(Level::Warn, "the night light has no clock: {error}");
                    }
                }
                None => self.night = Clock::default(),
            }
            // What was watched may be gone.
            self.rest.closed();
        }
        if !matches!(self.backend, Backend::Tty(_)) {
            return;
        }
        for at in 0..self.desktop.monitors().count() {
            let number = self.desktop.monitors().nth(at).map(|m| m.number());
            let warm = number.map(|n| (n, self.kelvin(n), self.shows_game(n)));
            if let (Backend::Tty(drm), Some((number, kelvin, game))) = (&mut self.backend, warm) {
                drm.shows_game(number, game);
                drm.warm(number, kelvin);
            }
        }
    }

    fn hear_wall(&mut self) {
        let Some(wall) = &self.night.wall else {
            return;
        };
        match wall.read() {
            Ok(Woken::No) => return,
            Ok(Woken::Due) => {}
            Ok(Woken::Jumped) => {
                if let Backend::Tty(drm) = &mut self.backend {
                    drm.doubt_colours();
                }
            }
            // Unreadable, it would be ready for ever.
            Err(error) => {
                crate::log!(Level::Warn, "the night light's clock: {error}");
                self.night.wall = None;
                return;
            }
        }
        // Read anew as the turn ends.
        self.night.set = None;
    }
}

pub(super) const NIGHT: Source = Source {
    inputs_only: true,
    closes: true,
    watch: |event_loop| {
        if let Some(wall) = &event_loop.night.wall {
            event_loop.polled.watch(wall.as_fd(), false);
        }
    },
    due: |_| None,
    ready: |event_loop, _| event_loop.hear_wall(),
};

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::backend::Event;
    use crate::desktop::OWN;
    use crate::event_loop::Input;
    use crate::server::Settings;

    /// With one monitor; nothing is drawn.
    fn screen() -> EventLoop {
        let mut event_loop = EventLoop::headless(Settings::default());
        let size = layout::Size { w: 1000, h: 800 };
        event_loop.input(Input::Backend(Event::Resized(size)));
        event_loop
    }

    fn set(event_loop: &mut EventLoop, key: &str, value: &str) {
        event_loop.input(Input::Set {
            key: key.into(),
            value: value.into(),
        });
        event_loop.turn(Some(Duration::ZERO)).unwrap();
    }

    /// Hours that begin `from` and end `until` minutes from now.
    fn hours(from: i32, until: i32) -> String {
        let now = i32::from(wall::minute(wall::now()));
        let at = |minute: i32| {
            let minute = (now + minute).rem_euclid(24 * 60);
            format!("{:02}:{:02}", minute / 60, minute % 60)
        };
        format!("{}-{}", at(from), at(until))
    }

    #[test]
    fn accepts_the_hours_it_is_and_rejects_others() {
        let mut event_loop = screen();
        assert_eq!(event_loop.kelvin(OWN), NEUTRAL);
        set(&mut event_loop, "night-temperature", "3400");
        assert_eq!(event_loop.kelvin(OWN), NEUTRAL, "off still");
        set(&mut event_loop, "night-light", "on");
        assert_eq!(event_loop.kelvin(OWN), 3400);
        set(&mut event_loop, "night-hours", &hours(60, 120));
        assert_eq!(event_loop.kelvin(OWN), NEUTRAL);
        set(&mut event_loop, "night-hours", &hours(-60, 60));
        assert_eq!(event_loop.kelvin(OWN), 3400);
        set(&mut event_loop, "night-light", "off");
        assert_eq!(event_loop.kelvin(OWN), NEUTRAL);
    }

    #[test]
    fn nothing_wakes_it_before_the_hours_change_and_no_clock_is_kept_while_off() {
        let mut event_loop = screen();
        assert!(event_loop.night.wall.is_none());
        set(&mut event_loop, "night-hours", &hours(60, 120));
        set(&mut event_loop, "night-light", "on");
        assert!(event_loop.night.wall.is_some());
        assert_eq!(event_loop.sleep_limit(), None);
        assert_eq!(event_loop.turn(Some(Duration::ZERO)).unwrap(), 0);
        set(&mut event_loop, "night-light", "off");
        assert!(event_loop.night.wall.is_none());
    }

    #[test]
    fn the_hours_are_looked_at_again_as_their_time_comes() {
        let mut event_loop = screen();
        set(&mut event_loop, "night-light", "on");
        // As if evening came just now.
        event_loop.night.within = false;
        let wall = event_loop.night.wall.as_ref().unwrap();
        wall.arm(wall::now() - 1).unwrap();
        assert_eq!(event_loop.turn(Some(Duration::ZERO)).unwrap(), 1);
        assert!(event_loop.night.within);
        assert_eq!(event_loop.turn(Some(Duration::ZERO)).unwrap(), 0);
    }
}
