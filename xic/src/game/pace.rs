//! When the frames of games were shown: the newest of each, for whoever asks
//! (`xic frames`). Kept whether or not anybody does, as what one wants to
//! know of a stutter is what came before it.

use std::collections::VecDeque;
use std::fmt::Write;
use std::time::Duration;

use crate::server::WindowRef;

/// The newest frames kept of a game: six seconds of them at 165 a second.
const MOST: usize = 1024;
/// The games followed at once: any client can say that its windows are some.
const GAMES: usize = 8;
/// The pictures made and not yet shown that a monitor can have.
const AHEAD: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Frame {
    /// Since the one before, in microseconds; 0 if that one is not told of,
    /// as the game was out of sight in between.
    after: u32,
    /// How many the game drew for it: those before the last were replaced
    /// before any picture held them.
    drawn: u16,
}

/// A game's.
#[derive(Debug)]
struct Pace {
    window: WindowRef,
    /// The monitor it is on, by registry name, and the last picture of that
    /// which held it.
    on: u32,
    held: u32,
    /// The frame in each picture that is on its way.
    ahead: VecDeque<(u32, u64)>,
    /// The newest frame shown, and when that was.
    last: Option<(u64, Duration)>,
    /// Nanoseconds from a refresh to the next, as its monitor says; 0 if it
    /// does not.
    refresh: u32,
    frames: VecDeque<Frame>,
}

impl Pace {
    fn of(window: WindowRef) -> Self {
        Pace {
            window,
            on: 0,
            held: 0,
            ahead: VecDeque::with_capacity(AHEAD),
            last: None,
            refresh: 0,
            frames: VecDeque::with_capacity(MOST),
        }
    }

    fn shown(&mut self, version: u64, at: Duration, refresh: u32) {
        self.refresh = refresh;
        let frame = match self.last {
            // The same again, with something else of the picture new.
            Some((before, _)) if version <= before => return,
            Some((before, since)) => Frame {
                after: u32::try_from(at.saturating_sub(since).as_micros()).unwrap_or(u32::MAX),
                drawn: u16::try_from(version - before).unwrap_or(u16::MAX),
            },
            None => Frame { after: 0, drawn: 1 },
        };
        self.last = Some((version, at));
        if self.frames.len() == MOST {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }
}

#[derive(Debug, Default)]
pub struct Paces(Vec<Pace>);

impl Paces {
    /// Forgets the games whose windows are no longer `there`.
    pub fn keep(&mut self, there: impl Fn(WindowRef) -> bool) {
        self.0.retain(|pace| there(pace.window));
    }

    /// Picture `picture` of monitor `on`, just made, holds the frame `version`
    /// of the game in `window`.
    pub fn holds(&mut self, on: u32, picture: u32, window: WindowRef, version: u64) {
        let found = self.0.iter().position(|pace| pace.window == window);
        if found.is_none() {
            if self.0.len() == GAMES {
                return;
            }
            self.0.push(Pace::of(window));
        }
        let at = found.unwrap_or(self.0.len() - 1);
        let pace = &mut self.0[at];
        if pace.on != on {
            // Pictures are numbered by each monitor for itself.
            pace.ahead.clear();
        }
        (pace.on, pace.held) = (on, picture);
        if pace.ahead.len() == AHEAD {
            pace.ahead.pop_front();
        }
        pace.ahead.push_back((picture, version));
    }

    /// All of them that picture holds have been told: the others of that
    /// monitor are out of sight.
    pub fn held(&mut self, on: u32, picture: u32) {
        let gone = |pace: &&mut Pace| pace.on == on && pace.held != picture;
        self.0.iter_mut().filter(gone).for_each(|pace| {
            pace.ahead.clear();
            pace.last = None;
        });
    }

    /// The display showed picture `picture` of monitor `on` at `at`, or never
    /// will.
    pub fn answered(&mut self, on: u32, picture: u32, shown: Option<(Duration, u32)>) {
        for pace in self.0.iter_mut().filter(|pace| pace.on == on) {
            let Some(found) = pace.ahead.iter().position(|&(of, _)| of == picture) else {
                continue;
            };
            let Some((_, version)) = pace.ahead.remove(found) else {
                continue;
            };
            if let Some((at, refresh)) = shown {
                // Nothing was said of those before it, nor will be.
                pace.ahead.drain(..found);
                pace.shown(version, at, refresh);
            }
        }
    }

    /// What is known of the game in `window`, as `xic frames` says it.
    pub fn tell(&self, window: WindowRef, out: &mut String) {
        let Some(pace) = self.0.iter().find(|pace| pace.window == window) else {
            return;
        };
        let at = pace.last.map_or(0, |(_, at)| at.as_micros());
        let _ = write!(out, "refresh {}\nshown {at}", pace.refresh);
        for frame in &pace.frames {
            let _ = write!(out, " {}", frame.after);
            if frame.drawn != 1 {
                let _ = write!(out, "x{}", frame.drawn);
            }
        }
        out.push('\n');
    }

    /// The games there is something to say of.
    pub fn games(&self) -> impl Iterator<Item = WindowRef> {
        let told = self.0.iter().filter(|pace| !pace.frames.is_empty());
        told.map(|pace| pace.window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handles::Handle;

    fn window(index: u32) -> WindowRef {
        WindowRef {
            client: Handle::made(index),
            xdg: Handle::made(0),
        }
    }

    fn us(at: u64) -> Duration {
        Duration::from_micros(at)
    }

    /// Picture `picture` holds frame `version` of a game and is shown at `at`.
    fn show(paces: &mut Paces, picture: u32, version: u64, at: u64) {
        paces.holds(1, picture, window(0), version);
        paces.held(1, picture);
        paces.answered(1, picture, Some((us(at), 6_060_606)));
    }

    fn told(paces: &Paces) -> String {
        let mut out = String::new();
        paces.tell(window(0), &mut out);
        out
    }

    #[test]
    fn tells_when_each_frame_was_shown_and_how_many_were_drawn_for_it() {
        let mut paces = Paces::default();
        for (picture, version, at) in [(1, 7, 1000), (2, 8, 7061), (3, 11, 13_121)] {
            show(&mut paces, picture, version, at);
        }
        assert_eq!(told(&paces), "refresh 6060606\nshown 13121 0 6061 6060x3\n");
    }

    #[test]
    fn rejects_a_picture_with_no_new_frame_and_one_never_shown() {
        let mut paces = Paces::default();
        show(&mut paces, 1, 1, 1000);
        show(&mut paces, 2, 1, 7000);
        paces.holds(1, 3, window(0), 2);
        paces.held(1, 3);
        paces.answered(1, 3, None);
        show(&mut paces, 4, 3, 19_000);
        assert!(told(&paces).ends_with("shown 19000 0 18000x2\n"));
    }

    #[test]
    fn what_passes_while_it_is_out_of_sight_is_no_wait_for_a_frame() {
        let mut paces = Paces::default();
        show(&mut paces, 1, 1, 1000);
        // Another monitor's pictures say nothing of it.
        paces.held(2, 9);
        show(&mut paces, 2, 2, 7000);
        paces.held(1, 3);
        show(&mut paces, 4, 50, 9_000_000);
        assert!(told(&paces).ends_with("shown 9000000 0 6000 0\n"));
    }

    #[test]
    fn pictures_under_way_at_once_are_each_told_of_as_they_are_shown() {
        let mut paces = Paces::default();
        paces.holds(1, u32::MAX, window(0), 1);
        paces.holds(1, 0, window(0), 2);
        paces.answered(1, u32::MAX, Some((us(5000), 0)));
        paces.answered(1, 0, Some((us(9000), 0)));
        // Said again, as a display might: once is enough.
        paces.answered(1, 0, Some((us(9500), 0)));
        assert_eq!(told(&paces), "refresh 0\nshown 9000 0 4000\n");
    }

    #[test]
    fn keeps_only_the_newest_of_only_so_many_games_that_are_there() {
        let mut paces = Paces::default();
        let most = MOST as u32;
        (0..most + 5).for_each(|n| show(&mut paces, n, u64::from(n), u64::from(n) * 100));
        assert_eq!(told(&paces).matches(" 100").count(), MOST);
        for n in 0..100 {
            paces.holds(1, 1, window(n), 1);
            paces.answered(1, 1, Some((us(1), 0)));
        }
        assert_eq!(paces.games().count(), GAMES);
        paces.keep(|w| w == window(3));
        assert!(paces.games().eq([window(3)]));
    }
}
