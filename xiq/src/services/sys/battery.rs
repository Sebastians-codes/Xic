//! The machine's own battery, as the kernel tells of it.

use std::path::{Path, PathBuf};

/// What a look at it as its popup shows tells beside the charge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct More {
    pub state: State,
    /// Going in or out, in watts (0: nothing, or not known).
    pub watts: f32,
    /// Until it is full or empty, at that rate.
    pub minutes: Option<u32>,
    /// What it still holds of what it did when it was new.
    pub health: Option<f32>,
    /// How often it was charged.
    pub cycles: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Charging,
    Discharging,
    Full,
    /// On power, and kept as it is.
    Resting,
}

/// Longer than this is no guess worth telling.
const MOST_MINUTES: f32 = 48.0 * 60.0;

/// Where it is (None on a desktop). A wireless mouse or keyboard reports
/// itself as a "Battery" too, with scope "Device": skipped.
fn place() -> Option<PathBuf> {
    std::fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path()).find(|p| {
        read(p, "type").is_some_and(|t| t == "Battery") && read(p, "scope").is_none_or(|s| s != "Device")
    })
}

fn read(dir: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(name)).ok().map(|t| t.trim().to_string())
}

/// Its charge, 0 to 1, and whether it is charging.
pub fn charge() -> Option<(f32, bool)> {
    let dir = place()?;
    let percent: f32 = read(&dir, "capacity")?.parse().ok()?;
    Some(((percent / 100.0).clamp(0.0, 1.0), read(&dir, "status").is_some_and(|s| s == "Charging")))
}

pub fn more() -> Option<More> {
    let dir = place()?;
    Some(told(|name| read(&dir, name)))
}

fn told(read: impl Fn(&str) -> Option<String>) -> More {
    let number = |name: &str| read(name)?.parse::<f32>().ok().map(f32::abs);
    // In millionths of a watt and a watt-hour, or of an ampere and an
    // ampere-hour: one or the other.
    let (now, full, new, rate) = match number("energy_full") {
        Some(full) => (number("energy_now"), Some(full), number("energy_full_design"), number("power_now")),
        None => (number("charge_now"), number("charge_full"), number("charge_full_design"), number("current_now")),
    };
    let watts = number("power_now").or_else(|| Some(number("current_now")? * number("voltage_now")? / 1e6));
    let state = match read("status").as_deref() {
        Some("Charging") => State::Charging,
        Some("Discharging") => State::Discharging,
        Some("Full") => State::Full,
        _ if number("capacity").is_some_and(|c| c >= 99.0) => State::Full,
        _ => State::Resting,
    };
    let left = match state {
        State::Charging => full.zip(now).map(|(full, now)| full - now),
        State::Discharging => now,
        _ => None,
    };
    let minutes = left.zip(rate).filter(|(left, rate)| *left > 0.0 && *rate > 0.0).map(|(left, rate)| left / rate * 60.0);
    More {
        state,
        watts: watts.unwrap_or(0.0) / 1e6,
        minutes: minutes.filter(|m| *m <= MOST_MINUTES).map(|m| m.round() as u32),
        health: full.zip(new).filter(|(_, new)| *new > 0.0).map(|(full, new)| (full / new).min(1.0)),
        // (0 where the machine doesn't count.)
        cycles: read("cycle_count").and_then(|c| c.parse().ok()).filter(|c| *c > 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(files: &[(&str, &str)]) -> More {
        told(|name| files.iter().find(|f| f.0 == name).map(|f| f.1.to_string()))
    }

    const CELL: [(&str, &str); 4] = [("energy_full", "76000000"), ("energy_full_design", "80000000"), ("energy_now", "38000000"), ("cycle_count", "68")];

    #[test]
    fn how_long_it_lasts_is_told_from_what_it_gives_or_takes_now() {
        let at = |status, watts| of(&[CELL.as_slice(), &[("status", status), ("power_now", watts)]].concat());
        let out = at("Discharging", "19000000");
        assert_eq!((out.state, out.watts, out.minutes), (State::Discharging, 19.0, Some(120)));
        assert_eq!((out.health, out.cycles), (Some(0.95), Some(68)));
        let into = at("Charging", "76000000");
        assert_eq!((into.state, into.minutes), (State::Charging, Some(30)));
        assert_eq!(at("Discharging", "0").minutes, None, "no guess from nothing");
        assert_eq!(at("Discharging", "10000").minutes, None, "nor of weeks");
    }

    /// Some tell of charge, and of a current that is below 0 as it goes out.
    #[test]
    fn one_that_counts_amperes_tells_the_same() {
        let cell = of(&[("status", "Discharging"), ("charge_full", "4000000"), ("charge_full_design", "5000000"), ("charge_now", "2000000"), ("current_now", "-1000000"), ("voltage_now", "15000000"), ("cycle_count", "0")]);
        assert_eq!(cell, More { state: State::Discharging, watts: 15.0, minutes: Some(120), health: Some(0.8), cycles: None });
    }

    #[test]
    fn on_power_it_is_full_or_kept_as_it_is() {
        let at = |status, capacity| of(&[("status", status), ("capacity", capacity)]).state;
        assert_eq!([at("Not charging", "100"), at("Full", "97"), at("Not charging", "80")], [State::Full, State::Full, State::Resting]);
        let bare = of(&[]);
        assert_eq!((bare.watts, bare.minutes, bare.health), (0.0, None, None));
    }
}
