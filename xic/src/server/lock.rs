//! The session lock: who holds it, whether the screen is covered, and when
//! the holder may be told. Once a lock is accepted the screen stays covered
//! until its holder unlocks: a holder that dies leaves it covered, for another
//! to take over. `surfaces` has what shows and takes input meanwhile.

mod fade;
mod surfaces;

pub use surfaces::LockSurface;

use super::ClientId;

/// An `ext_session_lock_v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockRef {
    pub client: ClientId,
    pub object: u32,
}

/// How far one monitor is with showing the cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cover {
    /// The backend's number of the monitor.
    monitor: u32,
    /// A picture of it covered was drawn, after this many pictures the
    /// display will answer for; 0 where it answers for none.
    drawn: Option<u64>,
    shown: bool,
}

#[derive(Debug, Default)]
pub struct Lock {
    covered: bool,
    /// It was covered already when the holder asked.
    taken_over: bool,
    /// A picture of it covered has been shown since it was covered.
    shown: bool,
    holder: Option<LockRef>,
    /// The holder has been told that the screen is locked: only once every
    /// monitor has shown a picture of it covered.
    told: bool,
    covers: Vec<Cover>,
    /// Input has been taken from the windows.
    pub(super) applied: bool,
    fade: fade::LockFade,
}

impl Lock {
    /// Nothing but the holder's surfaces may be seen or typed into.
    pub fn covered(&self) -> bool {
        self.covered
    }

    /// The screen is covered and has been seen to be: what a holder is told,
    /// and stays so until it is unlocked.
    pub fn hidden(&self) -> bool {
        self.covered && self.shown
    }

    pub fn holder(&self) -> Option<LockRef> {
        self.holder
    }

    /// Covers the screen with no holder yet: whoever locks first takes it
    /// over, and only they can lift it.
    pub fn cover(&mut self) {
        self.covered = true;
    }

    /// Covers the screen for `who`, unless someone holds the lock.
    #[must_use]
    pub fn ask(&mut self, who: LockRef) -> bool {
        if self.holder.is_some() {
            return false;
        }
        self.taken_over = self.covered;
        (self.covered, self.holder) = (true, Some(who));
        self.told = false;
        self.covers.clear();
        true
    }

    /// `who` has been told the screen is locked, and holds it.
    pub fn told(&self, who: LockRef) -> bool {
        self.holder == Some(who) && self.told
    }

    /// Only a holder that was told unlocks.
    #[must_use]
    pub fn unlock(&mut self, who: LockRef) -> bool {
        let may = self.told(who);
        if may {
            (self.covered, self.holder) = (false, None);
            self.shown = false;
        }
        may
    }

    /// `who` gave up before being told: as if it had never asked.
    pub fn withdraw(&mut self, who: LockRef) {
        if self.holder == Some(who) && !self.told(who) {
            (self.covered, self.holder) = (self.taken_over, None);
            self.settled();
        }
    }

    /// A client is gone. What it locked stays locked.
    pub fn gone(&mut self, client: ClientId) {
        if self.holder.is_some_and(|h| h.client == client) {
            self.settled();
        }
        self.holder = self.holder.filter(|h| h.client != client);
    }

    /// The holder waits to be told, and no picture of the cover on this
    /// monitor, with nothing else in it, is shown or on its way.
    pub fn undrawn(&self, monitor: u32) -> bool {
        let found = self.covers.iter().find(|c| c.monitor == monitor);
        let under_way = found.is_some_and(|c| c.shown || c.drawn.is_some());
        self.unconfirmed() && !self.over_desktop() && !under_way
    }

    /// The holder waits to hear that the screen is locked.
    pub fn unconfirmed(&self) -> bool {
        self.holder.is_some() && !self.told
    }

    /// Such a picture of `monitor` was drawn; its display answers for
    /// `pictures` so far, or for none ever.
    pub fn drawn(&mut self, monitor: u32, pictures: u64) {
        if !self.undrawn(monitor) {
            return;
        }
        let cover = Cover {
            monitor,
            drawn: Some(pictures),
            shown: false,
        };
        match self.covers.iter_mut().find(|c| c.monitor == monitor) {
            Some(found) => *found = cover,
            None => self.covers.push(cover),
        }
    }

    /// A frame was shown on `monitor`, or on all, by a display that answers
    /// for no picture.
    pub fn frame(&mut self, monitor: Option<u32>) {
        let of = |c: &&mut Cover| monitor.is_none_or(|m| c.monitor == m);
        for cover in self.covers.iter_mut().filter(of) {
            cover.shown |= cover.drawn == Some(0);
        }
    }

    /// The display of `monitor` is off: it shows nothing, covered or not.
    pub fn dark(&mut self, monitor: u32) {
        self.left(monitor);
        self.covers.push(Cover {
            monitor,
            drawn: Some(0),
            shown: true,
        });
    }

    /// The display of `monitor` answered for picture `number`: shown, or
    /// never.
    pub fn answered(&mut self, monitor: u32, number: u64, shown: bool) {
        let found = self.covers.iter_mut().find(|c| c.monitor == monitor);
        let Some(cover) = found.filter(|c| matches!(c.drawn, Some(n) if n > 0 && number >= n))
        else {
            return;
        };
        match shown {
            true => cover.shown = true,
            // Never shown: it has to be drawn again.
            false if !cover.shown => cover.drawn = None,
            false => {}
        }
    }

    /// Whom to tell that the screen is locked, once, now that each of
    /// `monitors` has shown it covered.
    pub fn confirm(&mut self, mut monitors: impl Iterator<Item = u32>) -> Option<LockRef> {
        let who = self.holder.filter(|_| !self.told && !self.over_desktop())?;
        let covers = &self.covers;
        let shown = |m: u32| covers.iter().any(|c| c.monitor == m && c.shown);
        let first = monitors.next()?;
        if !shown(first) || !monitors.all(shown) {
            return None;
        }
        (self.told, self.shown) = (true, true);
        Some(who)
    }

    /// Monitor `monitor` is gone, or its picture is: whatever has its number
    /// next starts anew.
    pub fn left(&mut self, monitor: u32) {
        self.covers.retain(|c| c.monitor != monitor);
    }
}

#[cfg(test)]
mod tests;
