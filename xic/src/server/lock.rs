//! The session lock: who holds it, whether the screen is covered, and when
//! the holder may be told. Once a lock is accepted the screen stays covered
//! until its holder unlocks: a holder that dies leaves it covered, for another
//! to take over. `surfaces` has what shows and takes input meanwhile.

mod surfaces;

pub use surfaces::LockSurface;

use super::ClientId;

/// An `ext_session_lock_v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockRef {
    pub client: ClientId,
    pub object: u32,
}

/// How far the holder is from being told that the screen is locked: only
/// once a picture of the covered screen has been shown.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Confirm {
    #[default]
    Undrawn,
    /// Drawn, after this many pictures the display will answer for.
    Drawn(u64),
    Told,
}

#[derive(Debug, Default)]
pub struct Lock {
    covered: bool,
    /// It was covered already when the holder asked.
    taken_over: bool,
    /// A picture of it covered has been shown since it was covered.
    shown: bool,
    holder: Option<LockRef>,
    confirm: Confirm,
    /// Input has been taken from the windows.
    pub(super) applied: bool,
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

    /// Covers the screen for `who`, unless someone holds the lock.
    #[must_use]
    pub fn ask(&mut self, who: LockRef) -> bool {
        if self.holder.is_some() {
            return false;
        }
        self.taken_over = self.covered;
        (self.covered, self.holder) = (true, Some(who));
        self.confirm = Confirm::Undrawn;
        true
    }

    /// `who` has been told the screen is locked, and holds it.
    pub fn told(&self, who: LockRef) -> bool {
        self.holder == Some(who) && self.confirm == Confirm::Told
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
        }
    }

    /// A client is gone. What it locked stays locked.
    pub fn gone(&mut self, client: ClientId) {
        self.holder = self.holder.filter(|h| h.client != client);
    }

    /// The holder waits for a picture of the covered screen to be drawn.
    pub fn undrawn(&self) -> bool {
        self.holder.is_some() && self.confirm == Confirm::Undrawn
    }

    /// The holder waits to hear that it is shown.
    pub fn unconfirmed(&self) -> bool {
        self.holder.is_some() && self.confirm != Confirm::Told
    }

    /// Such a picture was drawn; the display answers for `pictures` so far,
    /// or for none ever.
    pub fn drawn(&mut self, pictures: u64) {
        if self.undrawn() {
            self.confirm = Confirm::Drawn(pictures);
        }
    }

    /// A frame was shown by a display that answers for no picture.
    pub fn frame(&mut self) -> Option<LockRef> {
        self.confirmed(self.confirm == Confirm::Drawn(0))
    }

    /// The display answered for picture `number`: shown, or never.
    pub fn answered(&mut self, number: u64, shown: bool) -> Option<LockRef> {
        let ours = matches!(self.confirm, Confirm::Drawn(n) if n > 0 && number >= n);
        if ours && !shown {
            self.confirm = Confirm::Undrawn;
            return None;
        }
        self.confirmed(ours)
    }

    fn confirmed(&mut self, now: bool) -> Option<LockRef> {
        let who = self.holder.filter(|_| now)?;
        (self.confirm, self.shown) = (Confirm::Told, true);
        Some(who)
    }
}

#[cfg(test)]
mod tests;
