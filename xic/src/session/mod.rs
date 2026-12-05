//! What logind is told and tells us about our session (pure): the calls as
//! messages, its signals read, and which of our devices may be used. The bus
//! is `backend/dbus`, the session itself `backend/session`.

mod asked;
pub mod calls;
mod held;

pub use asked::{Asked, Request};
pub use held::{Effect, Held};

/// A device as logind names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    pub major: u32,
    pub minor: u32,
}

impl std::fmt::Display for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.major, self.minor)
    }
}

/// How a device is being taken away for now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    /// Stop using it and say so: logind waits.
    Ask,
    /// It is gone from us already.
    Force,
    /// It was unplugged: it will not be back.
    Gone,
}

/// What logind said of the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Paused(Device, Pause),
    /// The device is ours again, by a new descriptor: this one of those the
    /// message came with.
    Resumed(Device, u32),
    /// Our session came to the screen, or left it.
    Active(bool),
}
