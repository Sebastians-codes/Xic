//! The places kept for the windows that are coming back, while they come. A
//! window is known by the start it came by, which its process was given to
//! say, or else by its app id alone: apps of which one runs already hand a
//! start on to that one, and X11's programs are all behind one client.
//!
//! Once the user has pressed something a window may be one they opened
//! themself, which has to come up in front of them. In doubt it is theirs: a
//! returning one that opens in front is seen, one of theirs elsewhere is not.

use std::time::Duration;

use layout::{MonitorName, Seat, WorkspaceId};

use super::starts;
use crate::server::WindowRef;

/// Places are kept this long after the last start.
pub const LAPSE: Duration = Duration::from_secs(60);
/// And with all taken this long after the last window: one that was only an
/// app's opening picture gives its place up again.
pub const SETTLED: Duration = Duration::from_secs(10);
/// An app brings its other windows back this soon after one of them.
pub const TOGETHER: Duration = Duration::from_secs(3);

/// What is known of how a window came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// By this start of ours, or handed on by it.
    Start(u32),
    /// By none of ours.
    None,
    /// It cannot be told.
    Unknown,
}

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
    /// When someone last took it.
    came: Option<Duration>,
}

#[derive(Debug)]
pub struct Returning {
    places: Vec<Kept>,
    /// The monitor each workspace was on, of those that are there.
    homes: Vec<(WorkspaceId, MonitorName)>,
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
            came: None,
        };
        Some(Returning {
            places: places.into_iter().map(kept).collect(),
            homes: Vec::new(),
            lapses: now + starts::longest(starts) + LAPSE,
            last: now,
            acted: false,
        })
    }

    pub fn at_home(self, homes: Vec<(WorkspaceId, MonitorName)>) -> Self {
        Returning { homes, ..self }
    }

    /// The monitor this workspace was on, if that is there.
    pub fn home(&self, ws: WorkspaceId) -> Option<&MonitorName> {
        let found = self.homes.iter().find(|h| h.0 == ws);
        found.map(|h| &h.1)
    }

    fn free(&self, app: u64, by: By, now: Duration) -> Option<usize> {
        let free = |k: &Kept| {
            k.window.is_none() && k.place.app == app && (!self.acted || self.meant(k, by, now))
        };
        let by = |k: &Kept| By::Start(k.place.start) == by;
        let mut places = self.places.iter();
        let own = places.position(|k| free(k) && by(k));
        own.or_else(|| self.places.iter().position(free))
    }

    /// Whether this free place is meant for a window that came `by`, rather
    /// than the window being the user's own.
    fn meant(&self, kept: &Kept, by: By, now: Duration) -> bool {
        let start = kept.place.start;
        let its_own = match by {
            By::None => return false,
            By::Unknown => true,
            By::Start(s) => s == start,
        };
        let of_it = self.places.iter().filter(|k| k.place.start == start);
        match of_it.filter_map(|k| k.came).max() {
            // Another's is handed on as the starts are made, not later.
            None => its_own || now < self.last + SETTLED,
            Some(last) => {
                let within = if kept.came.is_some() {
                    SETTLED
                } else {
                    TOGETHER
                };
                its_own && now < last + within
            }
        }
    }

    /// Whether a window of this app that came `by` has a place to come back
    /// to.
    pub fn expects(&self, app: u64, by: By, now: Duration) -> bool {
        self.free(app, by, now).is_some()
    }

    /// The place of a window of this app that has opened, come `by`.
    pub fn take(&mut self, window: WindowRef, app: u64, by: By, now: Duration) -> Option<Seat> {
        let at = self.free(app, by, now)?;
        let kept = &mut self.places[at];
        (kept.window, kept.came, self.last) = (Some(window), Some(now), now);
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
        self.places
            .iter()
            .any(|k| k.came.is_some() && k.place.start == start)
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
    use layout::{Stand, Width};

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

    fn taken(r: &mut Returning, number: u32, app: u64, by: By) -> Option<usize> {
        taken_at(r, number, app, by, T)
    }

    fn taken_at(r: &mut Returning, number: u32, app: u64, by: By, now: Duration) -> Option<usize> {
        let seat = r.take(window(number), app, by, now)?;
        Some(seat.workspace.0)
    }

    #[test]
    fn accepts_a_window_at_the_place_of_its_own_start_first() {
        let mut r = returning(&[(1, 0), (1, 1), (2, 2)]);
        assert_eq!(taken(&mut r, 1, 1, By::Start(1)), Some(1));
        assert_eq!(
            taken(&mut r, 2, 1, By::Start(1)),
            Some(0),
            "else any of its app"
        );
        assert!(r.came(1) && r.came(0) && !r.came(2));
    }

    #[test]
    fn accepts_windows_that_do_not_say_in_the_order_remembered() {
        let mut r = returning(&[(1, 1), (1, 0)]);
        assert_eq!(taken(&mut r, 1, 1, By::None), Some(0));
        assert_eq!(taken(&mut r, 2, 1, By::None), Some(1));
    }

    #[test]
    fn rejects_other_apps_whatever_start_they_say_and_one_too_many() {
        let mut r = returning(&[(1, 0)]);
        assert_eq!(taken(&mut r, 1, 2, By::Start(0)), None);
        assert!(!r.expects(2, By::None, T) && r.expects(1, By::None, T));
        assert_eq!(taken(&mut r, 2, 1, By::Start(0)), Some(0));
        assert_eq!(taken(&mut r, 3, 1, By::Start(0)), None);
    }

    #[test]
    fn a_window_that_closes_leaves_its_place_to_the_next() {
        let mut r = returning(&[(1, 0)]);
        taken(&mut r, 1, 1, By::None);
        r.closed(window(1));
        assert!(r.came(0), "the start has shown something");
        assert_eq!(taken(&mut r, 2, 1, By::None), Some(0));
    }

    /// Two windows of start 0 and one of start 1, after a key was pressed.
    fn acted() -> Returning {
        let mut r = returning(&[(1, 0), (1, 0), (1, 1)]);
        r.acted();
        r
    }

    #[test]
    fn rejects_a_window_the_user_opened_from_a_place() {
        assert_eq!(taken(&mut acted(), 1, 1, By::None), None);
        // Of an app that is back, but not with all it had.
        for by in [By::Start(0), By::Unknown] {
            let mut r = acted();
            assert_eq!(taken(&mut r, 1, 1, By::Start(0)), Some(0));
            assert_eq!(taken(&mut r, 2, 1, By::Start(1)), Some(2));
            assert_eq!(taken_at(&mut r, 3, 1, by, T + TOGETHER), None);
        }
    }

    #[test]
    fn accepts_windows_that_come_back_after_the_user_pressed_something() {
        let mut r = acted();
        assert_eq!(taken(&mut r, 1, 1, By::Start(0)), Some(0));
        assert_eq!(taken(&mut r, 2, 1, By::Start(0)), Some(1));
        assert_eq!(taken_at(&mut r, 3, 1, By::Start(1), LAPSE), Some(2));
        let mut r = acted();
        assert_eq!(taken_at(&mut r, 1, 1, By::Unknown, LAPSE), Some(0));
    }

    #[test]
    fn a_start_handed_on_to_an_app_that_runs_counts_only_while_they_come() {
        for (late, place) in [(T, Some(2)), (T + SETTLED, None)] {
            let mut r = acted();
            taken(&mut r, 1, 1, By::Start(0));
            taken(&mut r, 2, 1, By::Start(0));
            assert_eq!(taken_at(&mut r, 3, 1, By::Start(0), late), place);
        }
    }

    #[test]
    fn an_opening_picture_gives_its_place_on_only_for_a_while() {
        for (late, place) in [(T + TOGETHER, Some(0)), (T + SETTLED, None)] {
            let mut r = returning(&[(1, 0)]);
            r.acted();
            taken(&mut r, 1, 1, By::Start(0));
            r.closed(window(1));
            assert_eq!(taken_at(&mut r, 2, 1, By::Start(0), late), place);
        }
    }

    #[test]
    fn the_focus_returns_only_to_a_user_who_has_done_nothing() {
        let mut r = returning(&[(1, 0), (1, 1)]);
        assert!(r.take(window(1), 1, By::None, T).unwrap().focused);
        r.acted();
        assert!(!r.take(window(2), 1, By::Start(1), T).unwrap().focused);
    }

    #[test]
    fn it_ends_soon_after_the_last_came_or_when_the_places_lapse() {
        assert!(Returning::new(Vec::new(), T).is_none());
        let mut r = returning(&[(1, 0), (1, 1)]);
        assert_eq!(r.ends(), LAPSE);
        taken(&mut r, 1, 1, By::None);
        assert_eq!(r.ends(), LAPSE);
        taken(&mut r, 2, 1, By::None);
        assert_eq!(r.ends(), T + SETTLED);
        let many: Vec<_> = (0..9).map(|start| (1, start)).collect();
        assert_eq!(returning(&many).ends(), LAPSE + 2 * starts::PATIENCE);
    }
}
