//! Scaling the monitors, and moving those beside one whose size that changes.

use layout::Point;

use super::{Desktop, held_but, spread};

impl Desktop {
    /// The number of the monitor on this connector.
    pub(in crate::desktop) fn on_connector(&self, connector: &str) -> Option<u32> {
        self.monitors.named(connector).map(|m| m.number())
    }

    /// The scale chosen for every monitor, or what the first has while none
    /// was.
    pub(in crate::desktop) fn scale_for_every(&self) -> u32 {
        let chosen = self.monitors.chosen.for_every();
        chosen.unwrap_or_else(|| self.scale())
    }

    /// Scales every monitor with no scale of its own, and those still to
    /// come, in 120ths.
    pub fn set_scale(&mut self, scale: u32) {
        self.monitors.chosen.every(scale);
        for at in 0..self.monitors.list.len() {
            self.rescale(at);
        }
        self.settle_monitors();
        self.settings_touched();
    }

    /// The scale of the monitor on that connector, if there is one.
    pub fn set_scale_on(&mut self, connector: &str, scale: u32) {
        if let Some(number) = self.on_connector(connector) {
            self.set_scale_of(number, scale);
        }
    }

    /// Scales monitor `number` alone, which keeps that if it comes back.
    pub fn set_scale_of(&mut self, number: u32, scale: u32) {
        let Some(at) = self.monitors.find(number) else {
            return;
        };
        let name = self.monitors.list[at].name.clone();
        let held = held_but(&self.monitors.list, number);
        self.monitors.chosen.own(&name, scale, held);
        self.rescale(at);
        self.settle_monitors();
        self.settings_touched();
    }

    /// Gives a monitor the scale chosen for it.
    pub(super) fn rescale(&mut self, at: usize) {
        let monitor = &self.monitors.list[at];
        let held = held_but(&self.monitors.list, monitor.number);
        let put = self.monitors.screens.place(&monitor.name).map(|p| p.scale);
        let chosen = &self.monitors.chosen;
        let scale = chosen.of(&monitor.name, put, monitor.given.1, held);
        self.monitors.list[at].scale = scale;
        self.fit(at);
    }

    /// Moves the monitors that are there to where their sizes leave them, and
    /// the pointer with the one it is on.
    pub(super) fn spread(&mut self) {
        let list = &self.monitors.list;
        let there: Vec<usize> = (0..list.len()).filter(|&at| list[at].there()).collect();
        let placed = there.iter().map(|&at| spread::Placed {
            home: list[at].home_bounds(),
            size: list[at].size,
        });
        let origins = spread::origins(&placed.collect::<Vec<_>>());
        for (at, origin) in there.into_iter().zip(origins) {
            let monitor = &mut self.monitors.list[at];
            let from = std::mem::replace(&mut monitor.origin, origin);
            if from != origin {
                let carried = self.pointer.filter(|_| self.over == Some(monitor.number));
                if let Some(p) = carried {
                    self.pointer = Some(Point {
                        x: p.x - from.x + origin.x,
                        y: p.y - from.y + origin.y,
                    });
                }
                self.monitors.version += 1;
                self.dirty = true;
                self.connect(at);
            }
        }
    }
}
