//! The night light: what is asked of it, and how warm that makes a monitor.
//! The display's own colour hardware does it (`backend/drm/tint.rs`); no
//! picture changes. Pure: what time it is comes from outside.

pub mod colour;
pub mod hours;

use hours::Hours;

use crate::config;

/// Colour temperatures, in kelvin: a display's own white, and the warmest.
pub const NEUTRAL: u32 = 6500;
pub const WARMEST: u32 = 2500;

/// As the settings have it.
#[derive(Debug, Clone, PartialEq)]
pub struct Night {
    pub on: bool,
    pub kelvin: u32,
    /// When it is warm; always, without.
    pub hours: Option<Hours>,
    /// The connectors whose monitors stay neutral.
    pub except: Vec<String>,
    /// A monitor covered by a fullscreen window stays warm.
    pub fullscreen: bool,
}

impl Default for Night {
    fn default() -> Self {
        Night {
            on: config::NIGHT_LIGHT,
            kelvin: config::NIGHT_KELVIN,
            hours: config::NIGHT_HOURS,
            except: Vec::new(),
            fullscreen: config::NIGHT_FULLSCREEN,
        }
    }
}

/// A change of one of them.
#[derive(Debug, Clone, PartialEq)]
pub enum Tune {
    On(bool),
    Kelvin(u32),
    Hours(Option<Hours>),
    Except(Vec<String>),
    Fullscreen(bool),
}

impl Night {
    pub fn tune(&mut self, tune: Tune) {
        match tune {
            Tune::On(on) => self.on = on,
            Tune::Kelvin(kelvin) => self.kelvin = kelvin,
            Tune::Hours(hours) => self.hours = hours,
            Tune::Except(connectors) => self.except = connectors,
            Tune::Fullscreen(kept) => self.fullscreen = kept,
        }
    }

    /// The colour temperature of the monitor on `connector`; `within` says
    /// it is the time for it, `covered` that a fullscreen window covers it.
    pub fn kelvin_on(&self, connector: &str, within: bool, covered: bool) -> u32 {
        let kept = self.fullscreen || !covered;
        let warm = self.on && within && kept && !self.except.iter().any(|c| c == connector);
        if warm { self.kelvin } else { NEUTRAL }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> Night {
        Night {
            on: true,
            kelvin: 3400,
            hours: None,
            except: vec!["DP-2".into()],
            fullscreen: true,
        }
    }

    #[test]
    fn accepts_a_monitor_while_it_is_on_and_the_time_for_it() {
        assert_eq!(on().kelvin_on("DP-1", true, false), 3400);
        assert_eq!(on().kelvin_on("DP-1", false, false), NEUTRAL);
        let off = Night { on: false, ..on() };
        assert_eq!(off.kelvin_on("DP-1", true, false), NEUTRAL);
    }

    #[test]
    fn a_monitor_excepted_stays_neutral() {
        assert_eq!(on().kelvin_on("DP-2", true, false), NEUTRAL);
    }

    #[test]
    fn a_fullscreen_window_keeps_it_unless_told_otherwise() {
        assert_eq!(on().kelvin_on("DP-1", true, true), 3400);
        let bare = Night {
            fullscreen: false,
            ..on()
        };
        assert_eq!(bare.kelvin_on("DP-1", true, true), NEUTRAL);
        assert_eq!(bare.kelvin_on("DP-1", true, false), 3400);
    }
}
