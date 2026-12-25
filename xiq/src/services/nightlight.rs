//! Night light: warmer colours, by the compositor where it can (xic, told
//! through its settings), else through one `wlsunset` that xiq owns: never
//! both.
//!
//! wlsunset is restarted 300 ms after the last change (dragging the
//! temperature slider doesn't restart it per pixel); xic is told at once, and
//! what is changed there (`xic set`) is taken over. All of it persists in
//! `$XDG_STATE_HOME/xiq/nightlight.json`; the first time, the old Quickshell
//! setting (`bluelight.json`) is picked up so nothing resets.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::config as C;
use crate::services::compositor::Setting;

const DEBOUNCE: Duration = Duration::from_millis(300);
/// So long what we asked xic for stands against what it tells: a slider
/// being dragged doesn't jump back to where it was.
const ANSWER: Duration = Duration::from_secs(1);
const DAY: u16 = 24 * 60;

/// What is kept from one run to the next.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub enabled: bool,
    /// Colour temperature in K (`C::NIGHT_MIN..=C::NIGHT_MAX`).
    pub temp: u32,
    /// Only between `hours` (xic only, as the rest).
    pub timed: bool,
    /// From and until, in minutes of the day.
    pub hours: (u16, u16),
    /// The monitors left as they are.
    pub except: Vec<String>,
    /// A fullscreen window keeps it.
    pub fullscreen: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Self { enabled: false, temp: 4500, timed: false, hours: (21 * 60, 7 * 60), except: Vec::new(), fullscreen: true }
    }
}

/// Who warms the colours.
#[derive(Default)]
enum By {
    /// Nobody yet: which compositor this is comes later.
    #[default]
    Unknown,
    Wlsunset(Option<Child>),
    Xic(Xic),
}

#[derive(Default)]
struct Xic {
    /// What it was asked for and has not told back, and since when.
    asked: Vec<(&'static str, String, Instant)>,
    /// What it told last, but for what is older than our asking.
    told: Vec<(&'static str, String)>,
}

impl Xic {
    /// Notes what it tells; whether that is another value than before.
    fn tells(&mut self, name: &'static str, value: &str) -> bool {
        match self.told.iter_mut().find(|(n, _)| *n == name) {
            Some((_, last)) if last == value => false,
            Some((_, last)) => {
                *last = value.into();
                true
            }
            None => {
                self.told.push((name, value.into()));
                false
            }
        }
    }
}

/// On what occasion xic's settings are heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// For the first time: what was kept goes over them.
    First,
    /// Later: what others set there is taken over.
    News,
    /// The screen was unlocked. A locked xic drops what it is asked for, so
    /// what it does not have is asked for again.
    Unlocked,
}

#[derive(Default)]
pub struct NightLight {
    kept: Kept,
    by: By,
    apply_at: Option<Instant>,
}

impl std::ops::Deref for NightLight {
    type Target = Kept;
    fn deref(&self) -> &Kept {
        &self.kept
    }
}

/// `HH:MM`.
pub fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn minute(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn hours(s: &str) -> Option<(u16, u16)> {
    let (from, until) = s.split_once('-')?;
    Some((minute(from)?, minute(until)?)).filter(|(f, u)| f != u)
}

impl Kept {
    /// As xic's settings are named and written.
    fn settings(&self) -> [(&'static str, String); 5] {
        let switch = |on| if on { "on" } else { "off" }.to_string();
        let hours = format!("{}-{}", clock(self.hours.0), clock(self.hours.1));
        [
            // (The light last: on, all else is in place.)
            ("night-temperature", self.temp.to_string()),
            ("night-hours", if self.timed { hours } else { "always".into() }),
            ("night-except", if self.except.is_empty() { "none".into() } else { self.except.join(",") }),
            ("night-fullscreen", switch(self.fullscreen)),
            ("night-light", switch(self.enabled)),
        ]
    }

    /// Takes one of xic's over.
    fn take(&mut self, name: &str, value: &str) {
        match name {
            "night-light" => self.enabled = value == "on",
            "night-fullscreen" => self.fullscreen = value == "on",
            "night-temperature" => self.temp = value.parse().unwrap_or(self.temp).clamp(C::NIGHT_MIN, C::NIGHT_MAX),
            "night-hours" => {
                let read = hours(value);
                self.timed = read.is_some();
                self.hours = read.unwrap_or(self.hours);
            }
            "night-except" => self.except = connectors(value),
            _ => {}
        }
    }
}

fn connectors(value: &str) -> Vec<String> {
    value.split(',').filter(|c| !c.is_empty() && *c != "none").map(str::to_string).collect()
}

fn state_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
}

/// `{"enabled": bool, "temp": n, ..}`, clamped; what is missing is as ever.
fn parse_state(json: &str) -> Option<Kept> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut kept = Kept::default();
    let t = v["temp"].as_u64().unwrap_or(4500) as u32;
    kept.enabled = v["enabled"].as_bool().unwrap_or(false);
    kept.temp = t.clamp(C::NIGHT_MIN, C::NIGHT_MAX);
    kept.timed = v["timed"].as_bool().unwrap_or(false);
    kept.hours = v["hours"].as_str().and_then(hours).unwrap_or(kept.hours);
    kept.except = v["except"].as_str().map(connectors).unwrap_or_default();
    kept.fullscreen = v["fullscreen"].as_bool().unwrap_or(true);
    Some(kept)
}

impl NightLight {
    /// Load the saved state; `start` or xic's settings have it applied.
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
        Self { kept: saved.unwrap_or_default(), by: By::Unknown, apply_at: None }
    }

    /// Which compositor this is, is known now. On xic, wait for its settings.
    pub fn start(&mut self, on_xic: bool) {
        if on_xic {
            self.by = By::Xic(Xic::default());
            return;
        }
        self.by = By::Wlsunset(None);
        self.apply();
    }

    /// xic told its settings: what was kept goes over them the first time,
    /// and later what others set there over it. True when something is
    /// different now; what is to be asked for is added to `ask`.
    ///
    /// Only a value that differs from what xic told before was set by
    /// anyone: one it merely still has may be so for having dropped ours.
    pub fn hear(&mut self, told: &[Setting], how: Told, ask: &mut Vec<(&'static str, String)>) -> bool {
        let now = Instant::now();
        let By::Xic(xic) = &mut self.by else { return false };
        let before = self.kept.clone();
        for (name, value) in before.settings() {
            let Some(s) = told.iter().find(|s| s.name == name) else { continue };
            xic.asked.retain(|(n, v, at)| *n != name || (*v != s.value && now.duration_since(*at) < ANSWER));
            let waiting = xic.asked.iter().any(|(n, ..)| *n == name);
            let new = !waiting && xic.tells(name, &s.value);
            if s.value == value {
                continue;
            }
            if new {
                self.kept.take(name, &s.value);
            } else if how != Told::News {
                xic.asked.retain(|(n, ..)| *n != name);
                xic.asked.push((name, value.clone(), now));
                ask.push((name, value));
            }
        }
        let changed = self.kept != before;
        if changed {
            self.apply_at = Some(now + DEBOUNCE);
        }
        changed
    }

    /// Changes what is kept, and says what xic is to be asked for. wlsunset
    /// and the file follow `after` a while.
    pub fn change(&mut self, after: Duration, how: impl FnOnce(&mut Kept)) -> Vec<(&'static str, String)> {
        let before = self.kept.clone();
        how(&mut self.kept);
        if self.kept == before {
            return Vec::new();
        }
        let now = Instant::now();
        self.apply_at = Some(now + after);
        let By::Xic(Xic { asked, .. }) = &mut self.by else { return Vec::new() };
        let pairs = self.kept.settings().into_iter().zip(before.settings());
        let new: Vec<_> = pairs.filter(|(new, old)| new != old).map(|(new, _)| new).collect();
        for (name, value) in &new {
            asked.retain(|(n, ..)| n != name);
            asked.push((name, value.clone(), now));
        }
        new
    }

    /// A state that isn't applied or saved (tests).
    #[cfg(test)]
    pub fn fixed(enabled: bool, temp: u32) -> Self {
        Self { kept: Kept { enabled, temp, ..Kept::default() }, by: By::Wlsunset(None), apply_at: None }
    }

    pub fn toggle(&mut self) -> Vec<(&'static str, String)> {
        self.change(Duration::ZERO, |k| k.enabled = !k.enabled)
    }

    /// Set the temperature (rounded to 50 K); turning it on if it was off.
    pub fn set_temp(&mut self, t: u32) -> Vec<(&'static str, String)> {
        self.change(DEBOUNCE, |k| {
            k.temp = ((t + 25) / 50 * 50).clamp(C::NIGHT_MIN, C::NIGHT_MAX);
            k.enabled = true;
        })
    }

    pub fn toggle_timed(&mut self) -> Vec<(&'static str, String)> {
        self.change(DEBOUNCE, |k| k.timed = !k.timed)
    }

    /// Half an hour earlier or later, over midnight and past the other end.
    pub fn step_hours(&mut self, until: bool, later: bool) -> Vec<(&'static str, String)> {
        self.change(DEBOUNCE, |k| {
            let step = |m: u16| (m + if later { 30 } else { DAY - 30 }) % DAY;
            let (end, other) = if until { (&mut k.hours.1, k.hours.0) } else { (&mut k.hours.0, k.hours.1) };
            *end = step(*end);
            if *end == other {
                *end = step(*end);
            }
            k.timed = true;
        })
    }

    /// Leaves `monitor` as it is, or warms it again.
    pub fn toggle_monitor(&mut self, monitor: &str) -> Vec<(&'static str, String)> {
        self.change(DEBOUNCE, |k| match k.except.iter().position(|m| m == monitor) {
            Some(at) => drop(k.except.remove(at)),
            None => k.except.push(monitor.into()),
        })
    }

    /// Whether a fullscreen window keeps it.
    pub fn toggle_fullscreen(&mut self) -> Vec<(&'static str, String)> {
        self.change(DEBOUNCE, |k| k.fullscreen = !k.fullscreen)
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
        let By::Wlsunset(child) = &mut self.by else { return };
        end(child);
        if !self.kept.enabled {
            return;
        }
        let spawned = crate::services::dies_with_us(&mut Command::new("wlsunset"))
            .args(["-l", C::NIGHT_LAT, "-L", C::NIGHT_LON])
            .args(["-t", &self.kept.temp.to_string(), "-T", &(self.kept.temp + 1).to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(c) => *child = Some(c),
            Err(e) => eprintln!("xiq: wlsunset: {e}"),
        }
    }

    fn save(&self) {
        let Some(dir) = state_dir().map(|d| d.join("xiq")) else { return };
        let _ = std::fs::create_dir_all(&dir);
        let k = &self.kept;
        let body = serde_json::json!({
            "enabled": k.enabled,
            "temp": k.temp,
            "timed": k.timed,
            "hours": format!("{}-{}", clock(k.hours.0), clock(k.hours.1)),
            "except": k.except.join(","),
            "fullscreen": k.fullscreen,
        })
        .to_string();
        let tmp = dir.join("nightlight.json.tmp");
        if std::fs::write(&tmp, body).is_ok() {
            let _ = std::fs::rename(tmp, dir.join("nightlight.json"));
        }
    }
}

fn end(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

impl Drop for NightLight {
    fn drop(&mut self) {
        if let By::Wlsunset(child) = &mut self.by {
            end(child);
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
            night.kept.temp = 3500;
            night.apply();
            night.kept.enabled = false;
            night.apply();
            assert!(matches!(night.by, By::Wlsunset(None)));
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
        let kept = |enabled, temp| Some(Kept { enabled, temp, ..Kept::default() });
        assert_eq!(parse_state(r#"{"enabled":true,"temp":3200}"#), kept(true, 3200));
        assert_eq!(parse_state(r#"{"enabled":false,"temp":99999}"#), kept(false, C::NIGHT_MAX));
        assert_eq!(parse_state(r#"{}"#), kept(false, 4500));
        let all = parse_state(r#"{"timed":true,"hours":"22:30-06:00","except":"DP-1,DP-2","fullscreen":false}"#).unwrap();
        assert_eq!((all.timed, all.hours, all.except.len(), all.fullscreen), (true, (1350, 360), 2, false));
        assert_eq!(parse_state(r#"{"hours":"22:30"}"#).unwrap().hours, Kept::default().hours);
        assert!(parse_state("nope").is_none());
    }

    #[test]
    fn slider_rounds_and_turns_it_on() {
        let mut n = NightLight::fixed(false, 4500);
        n.set_temp(3337);
        assert_eq!((n.enabled, n.temp), (true, 3350));
        assert!(n.apply_at.is_some(), "debounced, not immediate");
        n.set_temp(1000);
        assert_eq!(n.temp, C::NIGHT_MIN);
    }

    /// xic's settings, `with` one of another value.
    fn told(with: (&str, &str)) -> Vec<Setting> {
        let all = Kept::default().settings().into_iter();
        all.map(|(name, value)| Setting {
            name: name.into(),
            value: if name == with.0 { with.1.into() } else { value },
            takes: String::new(),
            shape: String::new(),
            default: None,
            kept: false,
        })
        .collect()
    }

    fn on_xic(enabled: bool, temp: u32) -> NightLight {
        let mut n = NightLight::fixed(enabled, temp);
        n.start(true);
        n
    }

    #[test]
    fn what_was_kept_goes_to_xic_first_and_no_wlsunset_starts() {
        let mut n = on_xic(true, 3200);
        let mut ask = Vec::new();
        assert!(!n.hear(&told(("", "")), Told::First, &mut ask));
        assert_eq!(ask, [("night-temperature", "3200".to_string()), ("night-light", "on".to_string())]);
        n.apply();
        assert!(matches!(n.by, By::Xic(_)));
        // An xic without a night light is asked for nothing.
        ask.clear();
        assert!(!on_xic(true, 3200).hear(&[], Told::First, &mut ask));
        assert!(ask.is_empty());
    }

    #[test]
    fn accepts_what_others_set_in_xic_and_rejects_what_is_older_than_ours() {
        let mut n = on_xic(false, 4500);
        let mut ask = Vec::new();
        n.hear(&told(("", "")), Told::First, &mut ask);
        assert!(n.hear(&told(("night-hours", "20:00-06:00")), Told::News, &mut ask));
        assert_eq!((n.timed, n.hours), (true, (1200, 360)));
        assert!(n.hear(&told(("night-except", "DP-1")), Told::News, &mut ask), "and always again");
        assert_eq!((n.timed, n.except.len()), (false, 1));
        n.hear(&told(("", "")), Told::News, &mut ask);
        // Dragged on while xic still tells of an earlier place.
        n.set_temp(4000);
        assert_eq!(n.set_temp(3000), [("night-temperature", "3000".to_string())]);
        n.hear(&told(("night-temperature", "4000")), Told::News, &mut ask);
        assert_eq!(n.temp, 3000);
        n.hear(&told(("night-temperature", "3000")), Told::News, &mut ask);
        n.hear(&told(("night-temperature", "5000")), Told::News, &mut ask);
        assert_eq!(n.temp, 5000, "answered: another's now");
        assert!(ask.is_empty());
    }

    /// The next news come after xic had long to answer.
    fn long_after(n: &mut NightLight) {
        let By::Xic(xic) = &mut n.by else { panic!("not on xic") };
        for (.., at) in &mut xic.asked {
            *at = at.checked_sub(2 * ANSWER).unwrap();
        }
    }

    #[test]
    fn what_a_locked_xic_dropped_is_kept_and_asked_for_again_once_unlocked() {
        let mut n = on_xic(true, 3200);
        let mut ask = Vec::new();
        n.hear(&told(("", "")), Told::First, &mut ask);
        let wanted = std::mem::take(&mut ask);
        long_after(&mut n);
        // A window opens: xic still has its own values, nobody set them.
        assert!(!n.hear(&told(("", "")), Told::News, &mut ask));
        assert_eq!((n.enabled, n.temp, n.pending()), (true, 3200, false));
        assert!(ask.is_empty());
        assert!(!n.hear(&told(("", "")), Told::Unlocked, &mut ask));
        assert_eq!(ask, wanted);
    }

    #[test]
    fn a_change_made_while_locked_is_asked_for_again_and_another_s_is_taken() {
        let mut n = on_xic(false, 4500);
        let mut ask = Vec::new();
        n.hear(&told(("", "")), Told::First, &mut ask);
        n.toggle();
        long_after(&mut n);
        n.hear(&told(("", "")), Told::News, &mut ask);
        assert!(n.enabled);
        // `xic set` meanwhile: heard of only with the unlock.
        assert!(n.hear(&told(("night-temperature", "5000")), Told::Unlocked, &mut ask));
        assert_eq!((n.enabled, n.temp), (true, 5000));
        assert_eq!(ask, [("night-light", "on".to_string())]);
    }

    #[test]
    fn the_hours_step_over_midnight_and_never_meet() {
        let mut n = on_xic(true, 4500);
        n.kept.hours = (23 * 60 + 30, 30);
        assert_eq!(n.step_hours(false, true), [("night-hours", "00:00-00:30".to_string())]);
        assert_eq!(n.step_hours(true, false), [("night-hours", "00:00-23:30".to_string())]);
        assert_eq!(n.toggle_timed(), [("night-hours", "always".to_string())]);
        assert_eq!(n.toggle_monitor("DP-1"), [("night-except", "DP-1".to_string())]);
        assert_eq!(n.toggle_monitor("DP-1"), [("night-except", "none".to_string())]);
    }
}
