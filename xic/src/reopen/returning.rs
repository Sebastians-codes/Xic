//! The places kept for the windows that are coming back, while they come. A
//! window is known by the start it came by, which its process was given to
//! say, or else by its app id alone: apps of which one runs already hand a
//! start on to that one, and X11's programs are all behind one client.

use std::time::Duration;

use layout::Seat;

use super::starts;
use crate::server::WindowRef;

/// Places are kept this long after the last start.
pub const LAPSE: Duration = Duration::from_secs(60);
/// And with all taken this long after the last window: one that was only an
/// app's opening picture gives its place up again.
pub const SETTLED: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy)]
pub struct Place {
    /// The hash of the app id.
    pub app: u64,
    /// Which start brings it.
    pub start: u32,
    pub seat: Seat,
}

#[derive(Debug)]
struct Kept {
    place: Place,
    /// Who has it.
    window: Option<WindowRef>,
    /// Someone had it.
    came: bool,
}

#[derive(Debug)]
pub struct Returning {
    places: Vec<Kept>,
    lapses: Duration,
    /// The last window came then.
    last: Duration,
    /// The user has pressed something: the focus is theirs.
    acted: bool,
}

impl Returning {
    /// `places` in the order they are given out, from now on; `None` with
    /// nothing to wait for.
    pub fn new(places: Vec<Place>, now: Duration) -> Option<Self> {
        let starts = places.iter().map(|p| p.start as usize + 1).max()?;
        let kept = |place| Kept {
            place,
            window: None,
            came: false,
        };
        Some(Returning {
            places: places.into_iter().map(kept).collect(),
            lapses: now + starts::longest(starts) + LAPSE,
            last: now,
            acted: false,
        })
    }

    fn free(&self, app: u64, start: Option<u32>) -> Option<usize> {
        let free = |k: &Kept| k.window.is_none() && k.place.app == app;
        let by = |k: &Kept| Some(k.place.start) == start;
        let mut places = self.places.iter();
        let own = places.position(|k| free(k) && by(k));
        own.or_else(|| self.places.iter().position(free))
    }

    /// Whether a window of this app has a place to come back to.
    pub fn expects(&self, app: u64) -> bool {
        self.free(app, None).is_some()
    }

    /// The place of a window of this app that has opened, by this start if it
    /// said.
    pub fn take(
        &mut self,
        window: WindowRef,
        app: u64,
        start: Option<u32>,
        now: Duration,
    ) -> Option<Seat> {
        let at = self.free(app, start)?;
        let kept = &mut self.places[at];
        (kept.window, kept.came, self.last) = (Some(window), true, now);
        let mut seat = kept.place.seat;
        seat.focused &= !self.acted;
        Some(seat)
    }

    /// The window has closed.
    pub fn closed(&mut self, window: WindowRef) {
        for kept in &mut self.places {
            kept.window = kept.window.filter(|&w| w != window);
        }
    }

    pub fn acted(&mut self) {
        self.acted = true;
    }

    /// Whether this start has brought a window.
    pub fn came(&self, start: u32) -> bool {
        self.places.iter().any(|k| k.came && k.place.start == start)
    }

    /// When all have come back, or are given up.
    pub fn ends(&self) -> Duration {
        let all = self.places.iter().all(|k| k.window.is_some());
        match all {
            true => (self.last + SETTLED).min(self.lapses),
            false => self.lapses,
        }
    }
}

#[cfg(test)]
mod tests {
    use layout::{Stand, Width, WorkspaceId};

    use super::*;
    use crate::server::ClientId;
    use crate::shell::XdgId;

    const T: Duration = Duration::from_secs(1);

    fn window(number: u32) -> WindowRef {
        WindowRef {
            client: ClientId::made(1),
            xdg: XdgId::made(number),
        }
    }

    /// Apps and starts; the workspace says which place it is.
    fn returning(places: &[(u64, u32)]) -> Returning {
        let places = places.iter().zip(0..).map(|(&(app, start), at)| Place {
            app,
            start,
            seat: Seat {
                workspace: WorkspaceId(at),
                stand: Stand::Tiled {
                    column: 0,
                    row: 0,
                    width: Width::Auto,
                    pinned: false,
                    share: None,
                },
                fullscreen: false,
                focused: true,
            },
        });
        Returning::new(places.collect(), Duration::ZERO).unwrap()
    }

    fn taken(r: &mut Returning, by: u32, app: u64, start: Option<u32>) -> Option<usize> {
        let seat = r.take(window(by), app, start, T)?;
        Some(seat.workspace.0)
    }

    #[test]
    fn accepts_a_window_at_the_place_of_its_own_start_first() {
        let mut r = returning(&[(1, 0), (1, 1), (2, 2)]);
        assert_eq!(taken(&mut r, 1, 1, Some(1)), Some(1));
        assert_eq!(taken(&mut r, 2, 1, Some(1)), Some(0), "else any of its app");
        assert!(r.came(1) && r.came(0) && !r.came(2));
    }

    #[test]
    fn accepts_windows_that_do_not_say_in_the_order_remembered() {
        let mut r = returning(&[(1, 1), (1, 0)]);
        assert_eq!(taken(&mut r, 1, 1, None), Some(0));
        assert_eq!(taken(&mut r, 2, 1, None), Some(1));
    }

    #[test]
    fn rejects_other_apps_whatever_start_they_say_and_one_too_many() {
        let mut r = returning(&[(1, 0)]);
        assert_eq!(taken(&mut r, 1, 2, Some(0)), None);
        assert!(!r.expects(2) && r.expects(1));
        assert_eq!(taken(&mut r, 2, 1, Some(0)), Some(0));
        assert_eq!(taken(&mut r, 3, 1, Some(0)), None);
    }

    #[test]
    fn a_window_that_closes_leaves_its_place_to_the_next() {
        let mut r = returning(&[(1, 0)]);
        taken(&mut r, 1, 1, None);
        r.closed(window(1));
        assert!(r.came(0), "the start has shown something");
        assert_eq!(taken(&mut r, 2, 1, None), Some(0));
    }

    #[test]
    fn the_focus_returns_only_to_a_user_who_has_done_nothing() {
        let mut r = returning(&[(1, 0), (1, 1)]);
        assert!(r.take(window(1), 1, None, T).unwrap().focused);
        r.acted();
        assert!(!r.take(window(2), 1, None, T).unwrap().focused);
    }

    #[test]
    fn it_ends_soon_after_the_last_came_or_when_the_places_lapse() {
        assert!(Returning::new(Vec::new(), T).is_none());
        let mut r = returning(&[(1, 0), (1, 1)]);
        assert_eq!(r.ends(), LAPSE);
        taken(&mut r, 1, 1, None);
        assert_eq!(r.ends(), LAPSE);
        taken(&mut r, 2, 1, None);
        assert_eq!(r.ends(), T + SETTLED);
        let many: Vec<_> = (0..9).map(|start| (1, start)).collect();
        assert_eq!(returning(&many).ends(), LAPSE + 2 * starts::PATIENCE);
    }
}
