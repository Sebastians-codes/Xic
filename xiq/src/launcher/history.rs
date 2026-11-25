//! What the launcher learns from you: how often/recently each app is
//! launched (frecency) and *which app you pick for what you type* (query
//! learning).
//!
//! **Frecency** is an exponentially decaying count: each launch adds 1 and
//! the total halves every `APP_HALF_LIFE`. Stored as `(value, timestamp)`
//! and decayed exactly on read, so there are no cliffs ("launched within
//! 1 h") and no periodic aging jobs.
//!
//! **Query learning**: at each launch, every prefix of the typed query (up
//! to `MAX_PREFIX` chars) is credited to the chosen app (same decay, slower
//! half-life). Typing `s` and picking Spotify a few times teaches `s` →
//! Spotify, even though Steam and Signal match `s` just as well. The boost
//! is the app's *share* of that prefix's picks times a *confidence* that
//! grows with the evidence, so one stray pick doesn't take over a prefix.
//!
//! Persisted to `$XDG_STATE_HOME/xiq/launcher.json` (written atomically);
//! entries that have decayed to nothing are pruned on save.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::{json, Value};

const DAY: f64 = 86_400.0;
/// App frecency halves every 14 days.
const APP_HALF_LIFE: f64 = 14.0 * DAY;
/// Learned query → app associations fade more slowly (habits).
const QUERY_HALF_LIFE: f64 = 30.0 * DAY;
/// Longest query prefix remembered.
const MAX_PREFIX: usize = 8;
/// Decayed values below this are dropped on save.
const PRUNE: f64 = 0.02;

/// A decaying count: `value` as of time `t` (unix seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Decay {
    value: f64,
    t: f64,
}

impl Decay {
    fn at(&self, now: f64, half_life: f64) -> f64 {
        self.value * 0.5f64.powf(((now - self.t).max(0.0)) / half_life)
    }

    fn bump(&mut self, now: f64, half_life: f64) {
        self.value = self.at(now, half_life) + 1.0;
        self.t = now;
    }
}

#[derive(Default, Debug)]
pub struct History {
    apps: HashMap<String, Decay>,
    /// query prefix -> app id -> decaying picks
    queries: HashMap<String, HashMap<String, Decay>>,
    path: Option<PathBuf>,
}

pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// The query as learned: lowercased, inner whitespace collapsed.
fn normalize(q: &str) -> String {
    q.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn prefixes(q: &str) -> impl Iterator<Item = String> + '_ {
    let chars: Vec<char> = q.chars().collect();
    (1..=chars.len().min(MAX_PREFIX)).map(move |n| chars[..n].iter().collect())
}

impl History {
    fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_STATE_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
        Some(base.join("xiq/launcher.json"))
    }

    /// Load from the state dir (empty history if missing or unreadable).
    pub fn load() -> Self {
        let path = Self::default_path();
        let mut h = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| Self::from_json(&v))
            .unwrap_or_default();
        h.path = path;
        h
    }

    fn from_json(v: &Value) -> Self {
        let decay = |e: &Value| Some(Decay { value: e.get("v")?.as_f64()?, t: e.get("t")?.as_f64()? });
        let map = |o: &Value| -> HashMap<String, Decay> {
            o.as_object()
                .map(|m| m.iter().filter_map(|(k, e)| Some((k.clone(), decay(e)?))).collect())
                .unwrap_or_default()
        };
        Self {
            apps: map(&v["apps"]),
            queries: v["queries"]
                .as_object()
                .map(|m| m.iter().map(|(q, apps)| (q.clone(), map(apps))).collect())
                .unwrap_or_default(),
            path: None,
        }
    }

    fn to_json(&self, now: f64) -> Value {
        let enc = |m: &HashMap<String, Decay>, hl: f64| -> serde_json::Map<String, Value> {
            m.iter()
                .filter(|(_, d)| d.at(now, hl) >= PRUNE)
                .map(|(k, d)| (k.clone(), json!({ "v": d.value, "t": d.t })))
                .collect()
        };
        let queries: serde_json::Map<String, Value> = self
            .queries
            .iter()
            .map(|(q, m)| (q.clone(), Value::Object(enc(m, QUERY_HALF_LIFE))))
            .filter(|(_, v)| v.as_object().is_some_and(|o| !o.is_empty()))
            .collect();
        json!({ "version": 1, "apps": enc(&self.apps, APP_HALF_LIFE), "queries": queries })
    }

    /// Record a launch of `id` chosen after typing `query`, and save.
    pub fn record(&mut self, id: &str, query: &str, now: f64) {
        self.apps.entry(id.to_string()).or_insert(Decay { value: 0.0, t: now }).bump(now, APP_HALF_LIFE);
        for p in prefixes(&normalize(query)) {
            self.queries
                .entry(p)
                .or_default()
                .entry(id.to_string())
                .or_insert(Decay { value: 0.0, t: now })
                .bump(now, QUERY_HALF_LIFE);
        }
        self.save(now);
    }

    fn save(&self, now: f64) {
        let Some(path) = &self.path else { return };
        let Some(dir) = path.parent() else { return };
        let _ = std::fs::create_dir_all(dir);
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, self.to_json(now).to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    /// Decayed launch count of `id` (0 if never launched).
    pub fn frecency(&self, id: &str, now: f64) -> f64 {
        self.apps.get(id).map_or(0.0, |d| d.at(now, APP_HALF_LIFE))
    }

    /// 0..=1: how strongly typing `query` has meant `id` in the past —
    /// share of this prefix's picks × confidence in that evidence.
    pub fn learned(&self, id: &str, query: &str, now: f64) -> f64 {
        let q = normalize(query);
        let Some(p) = prefixes(&q).last() else { return 0.0 };
        let Some(picks) = self.queries.get(&p) else { return 0.0 };
        let total: f64 = picks.values().map(|d| d.at(now, QUERY_HALF_LIFE)).sum();
        let mine = picks.get(id).map_or(0.0, |d| d.at(now, QUERY_HALF_LIFE));
        if total <= 0.0 || mine <= 0.0 {
            return 0.0;
        }
        // 1 pick -> 0.39, 2 -> 0.63, 3 -> 0.78 ... of the share.
        (mine / total) * (1.0 - (-mine / 2.0).exp())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: f64 = 1_700_000_000.0;

    #[test]
    fn frecency_decays_smoothly_by_half_life() {
        let mut h = History::default();
        h.record("a", "", T0);
        h.record("a", "", T0);
        assert!((h.frecency("a", T0) - 2.0).abs() < 1e-9);
        assert!((h.frecency("a", T0 + APP_HALF_LIFE) - 1.0).abs() < 1e-9, "halved after one half-life");
        assert!(h.frecency("a", T0 + 3600.0) < 2.0 && h.frecency("a", T0 + 3600.0) > 1.99, "no cliff after an hour");
        assert_eq!(h.frecency("never", T0), 0.0);
    }

    #[test]
    fn learns_what_you_type_for_what_you_pick() {
        let mut h = History::default();
        h.record("spotify", "s", T0);
        h.record("spotify", "sp", T0);
        h.record("steam", "st", T0);
        // 's' has meant Spotify twice and Steam once.
        assert!(h.learned("spotify", "s", T0) > h.learned("steam", "s", T0));
        // 'st' only ever meant Steam.
        assert!(h.learned("steam", "st", T0) > 0.0);
        assert_eq!(h.learned("spotify", "st", T0), 0.0);
        // Unrelated / empty queries learn nothing.
        assert_eq!(h.learned("spotify", "x", T0), 0.0);
        assert_eq!(h.learned("spotify", "", T0), 0.0);
    }

    #[test]
    fn confidence_grows_with_evidence() {
        let mut h = History::default();
        h.record("a", "q", T0);
        let one = h.learned("a", "q", T0);
        h.record("a", "q", T0);
        h.record("a", "q", T0);
        let three = h.learned("a", "q", T0);
        assert!(one < 0.5 && three > one, "{one} -> {three}");
        assert!(three <= 1.0);
    }

    #[test]
    fn long_queries_use_their_prefix_and_normalize() {
        let mut h = History::default();
        h.record("code", "Visual  Studio", T0);
        // Same 8-char prefix ("visual s"), any case/spacing.
        assert!(h.learned("code", "visual studio code", T0) > 0.0);
        assert!(h.learned("code", "VISUAL S", T0) > 0.0);
    }

    #[test]
    fn round_trips_through_json_and_prunes_dead_entries() {
        let mut h = History::default();
        h.record("live", "l", T0);
        h.apps.insert("dead".into(), Decay { value: 1.0, t: T0 - 400.0 * DAY });
        let back = History::from_json(&h.to_json(T0));
        assert!((back.frecency("live", T0) - 1.0).abs() < 1e-9);
        assert!(back.learned("live", "l", T0) > 0.0);
        assert_eq!(back.frecency("dead", T0), 0.0, "decayed to nothing: pruned");
    }
}
