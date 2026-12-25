//! The scales the user chose, which a monitor keeps when it goes and comes
//! back, on whatever port: its own, and else one chosen for every monitor.
//! Pure.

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

    /// The monitor `name` is to have `scale` of its own. `held` says whether
    /// another monitor is on a connector now.
    pub fn own(&mut self, name: &MonitorName, scale: u32, held: impl Fn(&str) -> bool) {
        self.own
            .retain(|(n, _)| n != name && (n.id != name.id || held(&n.connector)));
        self.own.push((name.clone(), scale));
    }

    /// None has one of its own any more.
    pub fn forget_own(&mut self) {
        self.own.clear();
    }

    /// What was chosen for the monitor `name`: on its connector, else for one
    /// of its identity that was on a connector no other is on now. Alike
    /// monitors side by side so keep apart.
    fn found(&self, name: &MonitorName, held: impl Fn(&str) -> bool) -> Option<u32> {
        let exact = self.own.iter().find(|(n, _)| n == name);
        let moved = || {
            let mut all = self.own.iter();
            all.find(|(n, _)| n.id == name.id && !held(&n.connector))
        };
        exact.or_else(moved).map(|o| o.1)
    }

    /// The scale of the monitor `name`, which was put where it is at `put`,
    /// if it was, and whose backend would have it at `given`, in 120ths.
    pub fn of(
        &self,
        name: &MonitorName,
        put: Option<u32>,
        given: u32,
        held: impl Fn(&str) -> bool,
    ) -> u32 {
        let own = self.found(name, held).or(put);
        let chosen = own.or(self.every).unwrap_or(given);
        chosen.clamp(scale::ONE, scale::MOST)
    }
}

#[cfg(test)]
mod tests {
    use layout::MonitorId;

    use super::*;

    /// The monitor of serial `serial` on `connector`.
    fn on(serial: &str, connector: &str) -> MonitorName {
        MonitorName {
            id: MonitorId::new("a", "b", serial),
            connector: connector.to_owned(),
        }
    }

    fn of(chosen: &Chosen, serial: &str, connector: &str, held: &[&str]) -> u32 {
        chosen.of(&on(serial, connector), None, 120, |c| held.contains(&c))
    }

    fn own(chosen: &mut Chosen, serial: &str, connector: &str, scale: u32) {
        chosen.own(&on(serial, connector), scale, |_| false);
    }

    #[test]
    fn accepts_a_monitor_s_own_scale_over_the_one_for_every_monitor() {
        let mut chosen = Chosen::default();
        assert_eq!(chosen.of(&on("A", "1"), None, 150, |_| false), 150);
        chosen.every(180);
        own(&mut chosen, "B", "2", 240);
        assert_eq!(of(&chosen, "A", "1", &[]), 180);
        assert_eq!(of(&chosen, "B", "2", &[]), 240);
    }

    #[test]
    fn rejects_a_scale_for_every_monitor_over_one_a_monitor_has_of_its_own() {
        let mut chosen = Chosen::default();
        own(&mut chosen, "B", "2", 240);
        chosen.every(180);
        assert_eq!(of(&chosen, "B", "2", &[]), 240);
        assert_eq!(of(&chosen, "C", "2", &[]), 180);
    }

    #[test]
    fn the_scale_a_monitor_was_put_at_is_its_own_until_another_is_chosen() {
        let mut chosen = Chosen::default();
        chosen.every(180);
        let put = |c: &Chosen| c.of(&on("A", "1"), Some(150), 120, |_| false);
        assert_eq!(put(&chosen), 150);
        own(&mut chosen, "A", "1", 240);
        assert_eq!(put(&chosen), 240);
        chosen.forget_own();
        assert_eq!(put(&chosen), 150);
    }

    #[test]
    fn accepts_a_monitor_on_another_port_and_the_scale_it_gets_there() {
        let mut chosen = Chosen::default();
        own(&mut chosen, "A", "HDMI", 240);
        assert_eq!(of(&chosen, "A", "DP", &[]), 240);
        own(&mut chosen, "A", "DP", 180);
        assert_eq!(of(&chosen, "A", "HDMI", &[]), 180, "the old one is gone");
    }

    #[test]
    fn rejects_the_scale_of_one_alike_that_is_still_there() {
        let mut chosen = Chosen::default();
        own(&mut chosen, "A", "1", 240);
        assert_eq!(of(&chosen, "A", "2", &["1"]), 120);
        chosen.own(&on("A", "2"), 180, |c| c == "1");
        assert_eq!(of(&chosen, "A", "1", &["2"]), 240);
    }
}
