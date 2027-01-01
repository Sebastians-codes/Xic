//! What a look at the card's connectors is to do, and what becomes of the
//! displays given up. Pure.

use super::choose::Connector;

/// Why the connectors are looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// udev says they changed.
    Message,
    /// The display is ours again.
    Back,
    /// What is wanted of them changed: a mode chosen, a display given up.
    Wanted,
}

impl Why {
    /// Whether the kernel is to look at each display anew. What it saw last
    /// will not do after a message or an absence: nvidia-drm only marks a
    /// connector as changed, and on Linux 6.12 and later nothing but a probe
    /// looks at it again. A probe takes the time of reading the display, so
    /// none is made where nothing can have changed.
    pub fn probes(self) -> bool {
        self != Why::Wanted
    }
}

/// How often a display given up is let back for a mode set, until it is seen
/// unplugged: each try may blink, and its commits send messages of their own.
pub const AGAIN: u8 = 3;

#[derive(Debug, Clone, Copy)]
struct One {
    connector: u32,
    /// Left alone for now.
    out: bool,
    tries: u8,
}

/// The connectors whose displays took no commit.
#[derive(Debug, Default)]
pub struct GivenUp(Vec<One>);

impl GivenUp {
    fn of(&mut self, connector: u32) -> Option<&mut One> {
        self.0.iter_mut().find(|o| o.connector == connector)
    }

    pub fn give_up(&mut self, connector: u32) {
        match self.of(connector) {
            Some(one) => one.out = true,
            None => self.0.push(One {
                connector,
                out: true,
                tries: 0,
            }),
        }
    }

    /// Whether the display there is to be left alone.
    pub fn holds(&self, connector: u32) -> bool {
        self.0.iter().any(|o| o.connector == connector && o.out)
    }

    /// `connected` have a display: the others are forgotten, to be tried anew
    /// when one comes back.
    pub fn looked(&mut self, connected: &[u32]) {
        self.0.retain(|o| connected.contains(&o.connector));
    }

    /// Whether the display there, left alone, may be tried once more.
    pub fn may_try(&self, connector: u32) -> bool {
        let left = |o: &One| o.out && o.tries < AGAIN;
        self.0.iter().any(|o| o.connector == connector && left(o))
    }

    /// It is tried once more.
    pub fn let_back(&mut self, connector: u32) {
        if let Some(one) = self.of(connector) {
            one.out = false;
            one.tries = one.tries.saturating_add(1);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// What a look found, for the log: each connector, and what of it.
pub fn said(all: &[Connector], given_up: &GivenUp) -> String {
    let one = |c: &Connector| {
        let what = match (c.connected, c.modes.is_empty()) {
            (false, _) => "not connected",
            (true, true) => "connected with no modes",
            (true, false) if given_up.holds(c.id) => "connected, given up",
            (true, false) => "connected",
        };
        format!("{} {what}", c.name())
    };
    all.iter().map(one).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests;
