//! Night light: a warm colour filter through one `wlsunset` that xiq owns.
//!
//! Changes are applied 300 ms after the last one (dragging the temperature
//! slider doesn't restart wlsunset per pixel). On/off and the temperature
//! persist in `$XDG_STATE_HOME/xiq/nightlight.json`; the first time, the old
//! Quickshell setting (`bluelight.json`) is picked up so nothing resets.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::config as C;

const DEBOUNCE: Duration = Duration::from_millis(300);

pub struct NightLight {
    pub enabled: bool,
    /// Colour temperature in K (`C::NIGHT_MIN..=C::NIGHT_MAX`).
    pub temp: u32,
    child: Option<Child>,
    apply_at: Option<Instant>,
}

fn state_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
}

/// `{"enabled": bool, "temp": n}` -> (enabled, temp), clamped.
pub fn parse_state(json: &str) -> Option<(bool, u32)> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let t = v["temp"].as_u64().unwrap_or(4500) as u32;
    Some((v["enabled"].as_bool().unwrap_or(false), t.clamp(C::NIGHT_MIN, C::NIGHT_MAX)))
}

impl NightLight {
    /// Load the saved state and apply it (starts wlsunset if enabled).
    pub fn load() -> Self {
        let mut saved = state_dir()
            .and_then(|d| std::fs::read_to_string(d.join("xiq/nightlight.json")).ok())
            .and_then(|t| parse_state(&t));
        if saved.is_none() {
            // Carry over the Quickshell bar's setting once.
            let qs = state_dir().map(|d| d.join("quickshell/by-shell"));
            saved = qs
                .and_then(|d| std::fs::read_dir(d).ok())
                .into_iter()
                .flatten()
                .flatten()
                .find_map(|e| std::fs::read_to_string(e.path().join("bluelight.json")).ok())
                .and_then(|t| parse_state(&t));
        }
        let (enabled, temp) = saved.unwrap_or((false, 4500));
        let mut me = Self { enabled, temp, child: None, apply_at: None };
        me.apply();
        me
    }

    /// A state that isn't applied or saved (tests).
    #[cfg(test)]
    pub fn fixed(enabled: bool, temp: u32) -> Self {
        Self { enabled, temp, child: None, apply_at: None }
    }

    pub fn toggle(&mut self) {
        self.set_enabled(!self.enabled);
    }

    pub fn set_enabled(&mut self, on: bool) {
        if self.enabled != on {
            self.enabled = on;
            self.apply_at = Some(Instant::now()); // toggles apply at once
        }
    }

    /// Set the temperature (rounded to 50 K); turning it on if it was off.
    pub fn set_temp(&mut self, t: u32) {
        let t = ((t + 25) / 50 * 50).clamp(C::NIGHT_MIN, C::NIGHT_MAX);
        if t != self.temp || !self.enabled {
            self.temp = t;
            self.enabled = true;
            self.apply_at = Some(Instant::now() + DEBOUNCE);
        }
    }

    /// An apply is waiting for its debounce.
    pub fn pending(&self) -> bool {
        self.apply_at.is_some()
    }

    /// Run a due apply. True while one is pending (keep the loop awake).
    pub fn tick(&mut self) -> bool {
        if self.apply_at.is_some_and(|t| Instant::now() >= t) {
            self.apply_at = None;
            self.apply();
            self.save();
        }
        self.apply_at.is_some()
    }

    /// (Re)start wlsunset for the current state, or stop it. Only ever ours:
    /// by name it would reach the one of a desktop xiq runs nested in. None
    /// of ours is left over, as ours end with the bar.
    fn apply(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if !self.enabled {
            return;
        }
        let spawned = crate::services::dies_with_us(&mut Command::new("wlsunset"))
            .args(["-l", C::NIGHT_LAT, "-L", C::NIGHT_LON])
            .args(["-t", &self.temp.to_string(), "-T", &(self.temp + 1).to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(c) => self.child = Some(c),
            Err(e) => eprintln!("xiq: wlsunset: {e}"),
        }
    }

    fn save(&self) {
        let Some(dir) = state_dir().map(|d| d.join("xiq")) else { return };
        let _ = std::fs::create_dir_all(&dir);
        let body = serde_json::json!({ "enabled": self.enabled, "temp": self.temp }).to_string();
        let tmp = dir.join("nightlight.json.tmp");
        if std::fs::write(&tmp, body).is_ok() {
            let _ = std::fs::rename(tmp, dir.join("nightlight.json"));
        }
    }
}

impl Drop for NightLight {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wlsunset_xiq_never_started_is_left_alone() {
        let test = "services::nightlight::tests::a_wlsunset_xiq_never_started_is_left_alone";
        crate::services::orphan::assert_spares_strangers(test, "wlsunset", || {
            // On, a new temperature, off: whatever it ends is its own.
            let mut night = NightLight::fixed(true, 4500);
            night.apply();
            night.temp = 3500;
            night.apply();
            night.enabled = false;
            night.apply();
            assert!(night.child.is_none());
        });
    }

    #[test]
    fn wlsunset_dies_with_a_killed_bar() {
        let test = "services::nightlight::tests::wlsunset_dies_with_a_killed_bar";
        crate::services::orphan::assert_dies_with_its_parent(test, "wlsunset", || {
            let mut night = NightLight::fixed(true, 4500);
            night.apply();
            night
        });
    }

    #[test]
    fn parses_and_clamps_saved_state() {
        assert_eq!(parse_state(r#"{"enabled":true,"temp":3200}"#), Some((true, 3200)));
        assert_eq!(parse_state(r#"{"enabled":false,"temp":99999}"#), Some((false, C::NIGHT_MAX)));
        assert_eq!(parse_state(r#"{}"#), Some((false, 4500)));
        assert!(parse_state("nope").is_none());
    }

    #[test]
    fn slider_rounds_and_turns_it_on() {
        let mut n = NightLight { enabled: false, temp: 4500, child: None, apply_at: None };
        n.set_temp(3337);
        assert_eq!((n.enabled, n.temp), (true, 3350));
        assert!(n.apply_at.is_some(), "debounced, not immediate");
        n.set_temp(1000);
        assert_eq!(n.temp, C::NIGHT_MIN);
    }
}
