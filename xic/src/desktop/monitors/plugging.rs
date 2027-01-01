//! Monitors plugged in and unplugged, and what becomes of number [`OWN`] as
//! they are.

use layout::Size;

use super::{Monitor, OWN, OWN_CONNECTOR, Plug};
use crate::desktop::Desktop;

impl Desktop {
    /// Plugs a monitor in, or changes a plugged one. False if there can be
    /// no such monitor.
    pub fn plug(&mut self, plug: &Plug) -> bool {
        if !self.monitors.admits(plug) {
            return false;
        }
        let fresh = Monitor::new(plug);
        let at = match self.monitors.find(plug.number) {
            Some(at) => {
                // Another monitor on the same number: the old one went.
                if self.monitors.list[at].name != fresh.name {
                    self.disconnect(at);
                    self.monitors.list[at] = fresh;
                } else {
                    let old = &mut self.monitors.list[at];
                    (old.window, old.origin) = (fresh.window, fresh.origin);
                    (old.given, old.refresh) = (fresh.given, fresh.refresh);
                    old.size = Size::default();
                }
                at
            }
            None => {
                self.monitors.list.push(fresh);
                self.monitors.list.len() - 1
            }
        };
        self.rescale(at);
        self.settle_monitors();
        true
    }

    /// A plugged monitor is gone; its workspaces move to another. Number
    /// [`OWN`] stands empty then, until one takes it: the others stay as
    /// they are. The last one there is stays as [`OWN`], showing nothing, and
    /// a waiting lock is not confirmed. A host's window is never unplugged.
    pub fn unplug(&mut self, number: u32) {
        let hosted = number == OWN && self.monitors.own().connector() == OWN_CONNECTOR;
        let Some(at) = self.monitors.find(number).filter(|_| !hosted) else {
            return;
        };
        if self.monitors.there().all(|m| m.number == number) {
            self.stay_as_own(at);
            return;
        }
        if self.over == Some(number) {
            self.lose_pointer();
        }
        self.disconnect(at);
        if number == OWN {
            self.monitors.list[at] = Monitor::own();
        } else {
            self.monitors.list.remove(at);
        }
        self.monitors.offers_none(number);
        self.settle_monitors();
    }

    /// The monitor at `at` is number [`OWN`] from now on, in the empty one's
    /// place.
    fn stay_as_own(&mut self, at: usize) {
        if at == 0 {
            return;
        }
        let mut last = self.monitors.list.remove(at);
        let number = std::mem::replace(&mut last.number, OWN);
        self.monitors.list[0] = last;
        if self.over == Some(number) {
            self.over = Some(OWN);
        }
        self.monitors.offers_none(number);
        self.monitors.version += 1;
        self.dirty = true;
    }
}
