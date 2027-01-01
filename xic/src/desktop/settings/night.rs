//! The night light's settings.

use super::{Change, Key, on_off, switch};
use crate::desktop::Desktop;
use crate::night::hours::Hours;
use crate::night::{NEUTRAL, Night, Tune, WARMEST};

const MOST_CONNECTORS: usize = 16;
const LONGEST_CONNECTOR: usize = 32;

pub(super) const KEYS: [Key; 5] = [LIGHT, TEMPERATURE, HOURS, EXCEPT, FULLSCREEN];

const LIGHT: Key = Key {
    name: "night-light",
    shape: "choice off on",
    takes: "on or off",
    read: |v| switch(v).map(Tune::On).map(Change::Night),
    show: |now| on_off(now.night.on),
};

const TEMPERATURE: Key = Key {
    name: "night-temperature",
    shape: "number 2500 6500 100",
    takes: "kelvin, 2500 (warmest) to 6500 (neutral)",
    read: |v| {
        let kelvin = v.parse().ok();
        let kelvin = kelvin.filter(|k| (WARMEST..=NEUTRAL).contains(k))?;
        Some(Change::Night(Tune::Kelvin(kelvin)))
    },
    show: |now| now.night.kelvin.to_string(),
};

const HOURS: Key = Key {
    name: "night-hours",
    shape: "text",
    takes: "always, or local times as 21:00-07:00",
    read: |v| {
        let hours = match v {
            "always" => None,
            _ => Some(Hours::read(v)?),
        };
        Some(Change::Night(Tune::Hours(hours)))
    },
    show: |now| match now.night.hours {
        Some(hours) => hours.to_string(),
        None => "always".into(),
    },
};

const EXCEPT: Key = Key {
    name: "night-except",
    shape: "text",
    takes: "none, or connectors left neutral as DP-1,HDMI-A-1",
    read: |v| connectors(v).map(Tune::Except).map(Change::Night),
    show: |now| match now.night.except.is_empty() {
        true => "none".into(),
        false => now.night.except.join(","),
    },
};

const FULLSCREEN: Key = Key {
    name: "night-fullscreen",
    shape: "choice off on",
    takes: "on or off: whether a fullscreen window keeps it",
    read: |v| switch(v).map(Tune::Fullscreen).map(Change::Night),
    show: |now| on_off(now.night.fullscreen),
};

impl Desktop {
    /// The night light, as the settings have it.
    pub fn night(&self) -> &Night {
        &self.night
    }
}

/// One not plugged in is as good: it may be later.
fn connectors(value: &str) -> Option<Vec<String>> {
    if value == "none" {
        return Some(Vec::new());
    }
    let plain = |c: &str| c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let fits = |c: &str| (1..=LONGEST_CONNECTOR).contains(&c.len()) && plain(c);
    let all: Vec<&str> = value.split(',').map(str::trim).collect();
    let good = all.len() <= MOST_CONNECTORS && all.iter().all(|c| fits(c));
    good.then(|| all.into_iter().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::super::read;
    use super::*;

    #[test]
    fn accepts_what_the_night_light_can_be() {
        let night = |tune| Ok(Change::Night(tune));
        assert_eq!(read("night-light", "on"), night(Tune::On(true)));
        assert_eq!(read("night-temperature", "2500"), night(Tune::Kelvin(2500)));
        let hours = Hours::read("21:00-07:00");
        assert_eq!(read("night-hours", "21:00-7:00"), night(Tune::Hours(hours)));
        assert_eq!(read("night-hours", "always"), night(Tune::Hours(None)));
        let two = vec!["DP-1".into(), "HDMI-A-1".into()];
        assert_eq!(
            read("night-except", "DP-1, HDMI-A-1"),
            night(Tune::Except(two))
        );
        assert_eq!(
            read("night-except", "none"),
            night(Tune::Except(Vec::new()))
        );
        let bare = night(Tune::Fullscreen(false));
        assert_eq!(read("night-fullscreen", "off"), bare);
    }

    #[test]
    fn rejects_what_it_cannot_be() {
        for (key, value) in [
            ("night-light", "yes"),
            ("night-temperature", "2499"),
            ("night-temperature", "6501"),
            ("night-temperature", "warm"),
            ("night-hours", ""),
            ("night-hours", "21:00"),
            ("night-hours", "25:00-07:00"),
            ("night-except", ""),
            ("night-except", "DP-1,"),
            ("night-except", "DP 1"),
            ("night-except", "a\nb"),
            ("night-fullscreen", ""),
        ] {
            assert!(read(key, value).is_err(), "{key} {value:?}");
        }
    }
}
