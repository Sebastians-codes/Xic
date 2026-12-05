//! Graphics cards and their connectors, from the names and attributes sysfs
//! gives them.

use crate::session::Device;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// `card1`.
    pub name: String,
    pub device: Device,
    /// The kernel driver, as `amdgpu`; empty if not told.
    pub driver: String,
    /// The firmware showed the machine start on it.
    pub boot: bool,
    pub connectors: Vec<Connector>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connector {
    /// `eDP-2`.
    pub name: String,
    pub connected: bool,
    /// The first mode listed, which is the monitor's preferred one.
    pub mode: String,
}

/// Whether `name` under `/sys/class/drm` is a graphics card.
pub fn is_card(name: &str) -> bool {
    let number = name.strip_prefix("card");
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The connector that `name` is of `card`, but for writeback ones, which
/// show nothing.
pub fn connector_of<'a>(name: &'a str, card: &str) -> Option<&'a str> {
    let connector = name.strip_prefix(card)?.strip_prefix('-')?;
    (!connector.starts_with("Writeback")).then_some(connector)
}

pub fn connector(name: &str, status: &str, modes: &str) -> Connector {
    Connector {
        name: name.to_owned(),
        connected: status.trim() == "connected",
        mode: modes.lines().next().unwrap_or("").trim().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_cards_and_their_connectors() {
        assert!(is_card("card1") && is_card("card12"));
        assert_eq!(connector_of("card1-eDP-1", "card1"), Some("eDP-1"));
        let panel = connector("eDP-2", "connected\n", "2560x1600\n640x480\n");
        assert!(panel.connected);
        assert_eq!(panel.mode, "2560x1600");
        assert!(!connector("DP-1", "disconnected\n", "").connected);
    }

    #[test]
    fn rejects_other_names_other_cards_connectors_and_writeback() {
        for name in ["card", "renderD128", "card1-eDP-1", "version", "cards"] {
            assert!(!is_card(name), "{name}");
        }
        assert_eq!(connector_of("card12-DP-1", "card1"), None);
        assert_eq!(connector_of("card1-Writeback-1", "card1"), None);
    }
}
