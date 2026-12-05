//! The devices we took from logind: which are ours to use, and what each
//! signal asks of us. Pure.

use super::{Device, Pause, Signal};

/// What is to be done after a signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Use the device no more until it is resumed.
    Stop(Device),
    /// Tell logind we stopped: it waits for this before it goes on.
    Acknowledge(Device),
    /// Use it again, through this descriptor of those that came with the
    /// signal; the old one is dead.
    Use(Device, u32),
    /// It is gone for good: let it go.
    Forget(Device),
    /// The session came to the screen, or left it.
    Active(bool),
}

#[derive(Debug, Default)]
pub struct Held {
    /// Each device taken, and whether it is paused.
    devices: Vec<(Device, bool)>,
    active: bool,
}

impl Held {
    pub fn new(active: bool) -> Self {
        Held {
            devices: Vec::new(),
            active,
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    /// `device` was taken, `paused` if it is not ours to use yet.
    pub fn taken(&mut self, device: Device, paused: bool) {
        self.released(device);
        self.devices.push((device, paused));
    }

    pub fn released(&mut self, device: Device) {
        self.devices.retain(|&(d, _)| d != device);
    }

    /// Every device held, and whether it is paused.
    pub fn devices(&self) -> &[(Device, bool)] {
        &self.devices
    }

    pub fn paused(&self, device: Device) -> Option<bool> {
        let found = self.devices.iter().find(|(d, _)| *d == device);
        found.map(|&(_, paused)| paused)
    }

    /// Takes a signal in: appends what it asks for.
    pub fn heard(&mut self, signal: Signal, out: &mut Vec<Effect>) {
        match signal {
            Signal::Active(active) => {
                if std::mem::replace(&mut self.active, active) != active {
                    out.push(Effect::Active(active));
                }
            }
            Signal::Paused(device, how) => {
                if self.set(device, true) {
                    out.push(Effect::Stop(device));
                    if how == Pause::Gone {
                        self.released(device);
                        out.push(Effect::Forget(device));
                    }
                }
                // logind waits for an answer to this whatever we hold.
                if how == Pause::Ask {
                    out.push(Effect::Acknowledge(device));
                }
            }
            Signal::Resumed(device, descriptor) => {
                if self.set(device, false) {
                    out.push(Effect::Use(device, descriptor));
                }
            }
        }
    }

    /// False for a device not held.
    fn set(&mut self, device: Device, paused: bool) -> bool {
        let found = self.devices.iter_mut().find(|(d, _)| *d == device);
        found.map(|d| d.1 = paused).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Device = Device {
        major: 226,
        minor: 1,
    };

    fn after(held: &mut Held, signal: Signal) -> Vec<Effect> {
        let mut out = Vec::new();
        held.heard(signal, &mut out);
        out
    }

    #[test]
    fn accepts_a_pause_by_stopping_and_saying_so_and_a_resume_by_using_it_anew() {
        let mut held = Held::new(true);
        held.taken(CARD, false);
        let asked = after(&mut held, Signal::Paused(CARD, Pause::Ask));
        assert_eq!(asked, [Effect::Stop(CARD), Effect::Acknowledge(CARD)]);
        assert_eq!(held.paused(CARD), Some(true));
        let back = after(&mut held, Signal::Resumed(CARD, 0));
        assert_eq!(back, [Effect::Use(CARD, 0)]);
        assert_eq!(held.paused(CARD), Some(false));
    }

    #[test]
    fn accepts_a_forced_pause_without_answering_and_a_gone_device_for_good() {
        let mut held = Held::new(true);
        held.taken(CARD, false);
        let forced = after(&mut held, Signal::Paused(CARD, Pause::Force));
        assert_eq!(forced, [Effect::Stop(CARD)]);
        let gone = after(&mut held, Signal::Paused(CARD, Pause::Gone));
        assert_eq!(gone, [Effect::Stop(CARD), Effect::Forget(CARD)]);
        assert_eq!(held.paused(CARD), None);
    }

    #[test]
    fn rejects_using_a_device_not_held_but_still_answers_a_pause() {
        let mut held = Held::new(true);
        assert_eq!(after(&mut held, Signal::Resumed(CARD, 0)), []);
        let asked = after(&mut held, Signal::Paused(CARD, Pause::Ask));
        assert_eq!(asked, [Effect::Acknowledge(CARD)]);
    }

    #[test]
    fn the_session_leaving_the_screen_is_said_once() {
        let mut held = Held::new(true);
        assert_eq!(after(&mut held, Signal::Active(true)), []);
        let left = after(&mut held, Signal::Active(false));
        assert_eq!(left, [Effect::Active(false)]);
        assert!(!held.active());
    }
}
