//! What the desktop does when a time comes rather than an event.

use std::time::Duration;

use super::Desktop;

impl Desktop {
    /// When something is due without any event: only while a repeating key is
    /// held, a picture waits for clients, a new window is to be taken in, the
    /// strip is to scroll under a carried one, windows come back after a
    /// restart, Alt+Tab's cards are to come, the pointer may be at rest, a
    /// game left a moment ago is to count as over, or the shell waits for a
    /// key.
    pub fn deadline(&self) -> Option<Duration> {
        let settled = self.clients.settling.due();
        let returned = self.returning.as_ref().map(|r| r.ends());
        let ours = [self.repeat.due(), self.frame_hold, self.shown.due()];
        let others = [settled, self.grab.due(), self.hiding.due(), returned];
        let others = others.into_iter().chain([self.game.due(), self.keys.due()]);
        ours.into_iter().chain(others).flatten().min()
    }

    /// Does what is due by now.
    pub fn timeout(&mut self) {
        self.take_in_settled();
        self.drag_due();
        self.cards_due();
        self.hiding.timeout(self.now);
        self.returning_due();
        self.waited_for_key();
        if self.frame_hold.is_some_and(|until| until <= self.now) {
            (self.frame_hold, self.dirty) = (None, true);
        }
        let Some(code) = self.repeat.fire(self.now) else {
            return;
        };
        match self.bound(code) {
            Some(command) if self.repeat.is_of(&command) => self.by_key(|d| d.run(command)),
            // The modifiers changed under the key: it means something else.
            _ => self.repeat.stop(),
        }
    }
}
