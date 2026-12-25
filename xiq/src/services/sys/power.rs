//! The power profile, of its daemon.

use super::bus::{set, Bus, Service, Watched};
use super::Topics;

const NAME: &str = "org.freedesktop.UPower.PowerProfiles";
const PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

pub const SERVICE: Service = Service {
    name: NAME,
    topic: Topics::POWER,
    root: None,
    watched: &[Watched { interface: NAME, soon: &["ActiveProfile"], later: &[], comes: None }],
    signals: &[],
};

/// The profile's name; "" if the daemon does not run.
pub fn look(bus: &Bus) -> String {
    bus.get(NAME, &PATH.into(), NAME, "ActiveProfile").unwrap_or_default()
}

pub fn choose(bus: &mut Bus, profile: &str) -> Option<u32> {
    bus.tell(Topics::POWER, format!("the power profile {profile}"), set(NAME, &PATH.into(), NAME, "ActiveProfile", profile))
}
