//! What a cursor plane is to show and what it was last told. Pure: `sprite`
//! makes the picture, this says which of two buffers takes it, what the next
//! commit says and by when one of its own is due.

mod pace;
mod sprite;

use std::time::Duration;

pub use pace::Pace;
pub use sprite::Sprite;

/// How long before a refresh a commit of the cursor alone is made: late, for
/// the pointer to be where it is then. Only on a refresh no picture is due
/// on, which [`Pace`] tells.
const MARGIN: Duration = Duration::from_micros(1500);

/// Where the plane is told to show a picture: which buffer, and where its top
/// left corner lies on the monitor.
pub type Showing = Option<(usize, (i32, i32))>;

/// One thing to tell the plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// `None` darkens it.
    pub shows: Showing,
    /// The buffer named takes the picture first.
    pub write: bool,
    /// Which picture that is.
    picture: u64,
}

#[derive(Debug, Default)]
pub struct Cursor {
    /// Where the picture is wanted; `None` for no cursor on the plane.
    at: Option<(i32, i32)>,
    /// The number of the picture wanted, and of the one each buffer holds.
    picture: u64,
    held: [u64; 2],
    /// The buffer last given to the plane.
    last: usize,
    /// What the plane shows, as far as we know.
    told: Option<(Showing, u64)>,
    /// A commit showing it was refused: it is composed from now on.
    broken: bool,
    /// When a commit of the cursor alone is to be made.
    due: Option<Duration>,
    /// When the screen's pictures were shown.
    pace: Pace,
}

impl Cursor {
    /// Whether the plane can be asked to show a cursor.
    pub fn works(&self) -> bool {
        !self.broken
    }

    /// Whether the plane shows something or is to.
    pub fn used(&self) -> bool {
        self.at.is_some() || matches!(self.told, Some((Some(_), _)))
    }

    /// Wants the picture at `at`, or none; `redrawn` says it looks other
    /// than before.
    pub fn want(&mut self, at: Option<(i32, i32)>, redrawn: bool) {
        self.at = at.filter(|_| !self.broken);
        self.picture += u64::from(redrawn);
    }

    /// What the next commit has to tell the plane, if anything.
    pub fn step(&self) -> Option<Step> {
        let picture = self.picture;
        let Some(at) = self.at else {
            let dark = matches!(self.told, Some((None, _)));
            return (!dark).then_some(Step {
                shows: None,
                write: false,
                picture,
            });
        };
        let buffer = match self.held[self.last] == picture {
            true => self.last,
            false => 1 - self.last,
        };
        let shows = Some((buffer, at));
        (self.told != Some((shows, picture))).then_some(Step {
            shows,
            write: self.held[buffer] != picture,
            picture,
        })
    }

    /// The buffer `step` names now holds its picture.
    pub fn wrote(&mut self, step: Step) {
        if let Some((buffer, _)) = step.shows {
            self.held[buffer] = step.picture;
        }
    }

    /// A commit telling the plane `step` went through.
    pub fn committed(&mut self, step: Step) {
        if let Some((buffer, _)) = step.shows {
            self.last = buffer;
        }
        self.told = Some((step.shows, step.picture));
        self.due = None;
    }

    /// What the plane shows is not known: the next commit says all of it.
    pub fn forget(&mut self) {
        self.told = None;
        self.due = None;
    }

    /// The kernel would not take a commit because of the cursor: the plane
    /// is to be darkened and left so. If darkening it is what was refused,
    /// no more is said of it.
    pub fn refused(&mut self) {
        if self.broken {
            self.told = Some((None, self.picture));
        }
        self.broken = true;
        self.at = None;
        self.due = None;
    }

    /// The display is ours anew: the plane is tried again.
    pub fn resume(&mut self) {
        self.pace = Pace::default();
        self.broken = false;
        self.forget();
    }

    /// Sets, if none is set, when a commit of the cursor alone is due: just
    /// before the refresh after `now`, as `vblank`, one that was, and the
    /// time from one to the next have it. `slow`, where the refresh waits
    /// for pictures, holds it back that long after the last, so that the
    /// pointer starts no refresh of its own while pictures keep coming.
    /// `awaited` says a refresh is waited for even with nothing to tell.
    pub fn arm(
        &mut self,
        now: Duration,
        vblank: Option<Duration>,
        period: Duration,
        slow: Option<Duration>,
        awaited: bool,
    ) {
        if self.step().is_none() && !awaited {
            self.due = None;
        } else if self.due.is_none() {
            self.due = Some(match (vblank, slow) {
                (Some(last), Some(wait)) => now.max(last.saturating_add(wait)),
                (Some(last), None) => before_refresh(now, last, period),
                (None, _) => now,
            });
        }
    }

    /// A commit with nothing for the plane went through, telling of the
    /// refresh too: nothing is due any more unless there is something to tell.
    pub fn told_nothing(&mut self) {
        if self.step().is_none() {
            self.due = None;
        }
    }

    pub fn due(&self) -> Option<Duration> {
        self.due
    }

    /// A picture was shown at the refresh at `at`.
    pub fn shown(&mut self, at: Duration) {
        self.pace.shown(at);
    }

    /// Whether a commit of the cursor alone, due by now, may be made: not if
    /// the refresh it would take is one a picture is due on, which then takes
    /// the cursor along; the commit is put off to the refresh after. `vblank`
    /// is a refresh that was; `varying` says the next one starts with the
    /// commit.
    pub fn turn(
        &mut self,
        now: Duration,
        vblank: Option<Duration>,
        period: Duration,
        varying: bool,
    ) -> bool {
        let refresh = match vblank {
            Some(last) if !varying => after(now, last, period),
            _ => now,
        };
        let free = self.pace.spares(refresh, period);
        if !free {
            let next = refresh.saturating_add(period).saturating_sub(MARGIN);
            self.due = Some(next.max(now + MARGIN / 2));
        }
        free
    }

    /// The commit is to be tried again at `at`.
    pub fn postpone(&mut self, at: Duration) {
        self.due = Some(at);
    }
}

/// The first refresh after `now`, `last` being one that was.
fn after(now: Duration, last: Duration, period: Duration) -> Duration {
    let (since, period) = (now.saturating_sub(last), period.as_nanos());
    if period == 0 {
        return now;
    }
    let refreshes = since.as_nanos() / period + 1;
    let ahead = u64::try_from(refreshes * period).unwrap_or(u64::MAX);
    last.saturating_add(Duration::from_nanos(ahead))
}

/// `MARGIN` before the first refresh that is at least that far after `now`.
fn before_refresh(now: Duration, last: Duration, period: Duration) -> Duration {
    let (since, period) = ((now + MARGIN).saturating_sub(last), period.as_nanos());
    if period == 0 {
        return now;
    }
    let refreshes = since.as_nanos().div_ceil(period).max(1);
    let after = u64::try_from(refreshes * period).unwrap_or(u64::MAX);
    last.saturating_add(Duration::from_nanos(after))
        .saturating_sub(MARGIN)
}

#[cfg(test)]
mod tests;
