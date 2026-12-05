//! The scales the user chose, which a monitor keeps when it goes and comes
//! back: its own, and else one chosen for every monitor. Pure.

use layout::MonitorName;

use crate::render::scale;

#[derive(Debug, Default)]
pub(super) struct Chosen {
    every: Option<u32>,
    own: Vec<(MonitorName, u32)>,
}

impl Chosen {
    /// Every monitor with none of its own is to have `scale`.
    pub fn every(&mut self, scale: u32) {
        self.every = Some(scale);
    }

    pub fn for_every(&self) -> Option<u32> {
        self.every
    }

    pub fn own(&mut self, name: &MonitorName, scale: u32) {
        match self.own.iter_mut().find(|(n, _)| n == name) {
            Some(found) => found.1 = scale,
            None => self.own.push((name.clone(), scale)),
        }
    }

    /// The scale of the monitor `name`, whose backend would have it at
    /// `given`, in 120ths.
    pub fn of(&self, name: &MonitorName, given: u32) -> u32 {
        let own = self.own.iter().find(|(n, _)| n == name).map(|o| o.1);
        let chosen = own.or(self.every).unwrap_or(given);
        chosen.clamp(scale::ONE, scale::MOST)
    }
}

#[cfg(test)]
mod tests {
    use layout::MonitorId;

    use super::*;

    fn name(connector: &str) -> MonitorName {
        MonitorName {
            id: MonitorId::new("a", "b", connector),
            connector: connector.to_owned(),
        }
    }

    #[test]
    fn accepts_a_monitor_s_own_scale_over_the_one_for_every_monitor() {
        let mut chosen = Chosen::default();
        assert_eq!(chosen.of(&name("A"), 150), 150);
        chosen.every(180);
        chosen.own(&name("B"), 240);
        assert_eq!(chosen.of(&name("A"), 120), 180);
        assert_eq!(chosen.of(&name("B"), 120), 240);
    }

    #[test]
    fn rejects_a_scale_for_every_monitor_over_one_a_monitor_has_of_its_own() {
        let mut chosen = Chosen::default();
        chosen.own(&name("B"), 240);
        chosen.every(180);
        assert_eq!(chosen.of(&name("B"), 120), 240);
        assert_eq!(chosen.of(&name("C"), 120), 180);
    }
}
