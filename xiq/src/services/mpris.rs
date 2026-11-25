//! Native MPRIS over D-Bus (session bus, via libdbus) — replaces the
//! `playerctl` subprocesses.
//!
//! Event-driven: we subscribe to
//! - `NameOwnerChanged` for `org.mpris.MediaPlayer2.*` (players appearing /
//!   quitting),
//! - `PropertiesChanged` on `/org/mpris/MediaPlayer2` (status, metadata),
//! - `Seeked` (position jumps),
//!
//! and the connection's fd joins the main `poll()`. Nothing is polled:
//! between events the playback position is extrapolated locally from the
//! last known position, the time it was read and the play state (MPRIS
//! defines `Position` as advancing at `Rate` while playing).
//!
//! Signals come from a player's *unique* bus name (`:1.42`), so each
//! player's owner is tracked to map them back.

use std::collections::BTreeMap;
use std::os::fd::RawFd;
use std::time::{Duration, Instant};

use dbus::arg::{PropMap, RefArg, Variant};
use dbus::blocking::Connection;
use dbus::message::MessageType;

use crate::services::NowPlaying;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPS: &str = "org.freedesktop.DBus.Properties";
const TIMEOUT: Duration = Duration::from_millis(500);
/// Notch.qml slices the song text to 40 characters.
const SONG_MAX: usize = 40;

/// One player's state as last reported.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// Short name, e.g. "spotify" (bus name minus the MPRIS prefix).
    pub name: String,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub length_us: u64,
    pub art_url: String,
    /// Position (µs) at `pos_at`.
    pub pos_us: i64,
    pub pos_at: Option<Instant>,
}

impl Player {
    /// Position now, in seconds, extrapolated while playing.
    pub fn position(&self, now: Instant) -> f64 {
        let base = self.pos_us as f64 / 1e6;
        match (self.playing, self.pos_at) {
            (true, Some(t)) => base + now.saturating_duration_since(t).as_secs_f64(),
            _ => base,
        }
    }
}

/// Pick like Notch.qml: the first playing player, else the first one.
/// The player to show: one that's playing; else the one that played last
/// (`last`, its name) — pausing must not hand the widget to some other,
/// idle player, or play would go there; else the first.
pub fn select(players: &[&Player], last: &str) -> NowPlaying {
    let p = players.iter().find(|p| p.playing).or_else(|| players.iter().find(|p| p.name == last)).or(players.first());
    let Some(p) = p else {
        return NowPlaying::default();
    };
    let song = match (p.title.is_empty(), p.artist.is_empty()) {
        (false, false) => format!("{} \u{2014} {}", p.title, p.artist),
        (false, true) => p.title.clone(),
        _ => p.artist.clone(),
    };
    NowPlaying {
        player: p.name.clone(),
        playing: p.playing,
        song: song.chars().take(SONG_MAX).collect(),
        title: p.title.clone(),
        artist: p.artist.clone(),
        length_us: p.length_us,
        art_url: p.art_url.clone(),
    }
}

/// Fill title/artist/length/art from an MPRIS `Metadata` map.
pub fn apply_metadata(p: &mut Player, md: &PropMap) {
    let s = |k: &str| md.get(k).and_then(|v| v.0.as_str()).unwrap_or("").to_string();
    p.title = s("xesam:title");
    p.art_url = s("mpris:artUrl");
    // xesam:artist is a list of strings.
    p.artist = md
        .get("xesam:artist")
        .and_then(|v| v.0.as_iter())
        .map(|it| it.filter_map(|a| a.as_str().map(str::to_string)).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    // mpris:length is x (i64) per spec; some players send t (u64).
    p.length_us = md
        .get("mpris:length")
        .and_then(|v| v.0.as_i64().or_else(|| v.0.as_u64().map(|u| u as i64)))
        .unwrap_or(0)
        .max(0) as u64;
}

pub struct Mpris {
    conn: Connection,
    /// Well-known bus name -> player.
    players: BTreeMap<String, Player>,
    /// Unique owner (":1.42") -> well-known bus name.
    owners: BTreeMap<String, String>,
    /// MPRIS track id of each player's current track (needed by SetPosition).
    track_ids: BTreeMap<String, dbus::Path<'static>>,
    /// The player that was playing most recently (its name).
    last: String,
}

impl Mpris {
    /// Connect to the session bus and load the current players. `None` if
    /// there is no session bus.
    pub fn connect() -> Option<Self> {
        // Like `Connection::new_session`, but with fd watching enabled so the
        // connection's fd can join the main poll() (`watch()` panics without).
        let mut channel = dbus::channel::Channel::get_private(dbus::channel::BusType::Session).ok()?;
        channel.set_watch_enabled(true);
        let conn = Connection::from(channel);
        for rule in [
            "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'",
            "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='/org/mpris/MediaPlayer2'",
            "type='signal',interface='org.mpris.MediaPlayer2.Player',member='Seeked',path='/org/mpris/MediaPlayer2'",
        ] {
            conn.add_match_no_cb(rule).ok()?;
        }
        let mut me = Self { conn, players: BTreeMap::new(), owners: BTreeMap::new(), track_ids: BTreeMap::new(), last: String::new() };
        let names: (Vec<String>,) = me
            .conn
            .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
            .method_call("org.freedesktop.DBus", "ListNames", ())
            .ok()?;
        for n in names.0.into_iter().filter(|n| n.starts_with(PREFIX)) {
            me.add(&n);
        }
        Some(me)
    }

    pub fn fd(&self) -> RawFd {
        self.conn.channel().watch().fd
    }

    fn get<T: for<'a> dbus::arg::Get<'a> + 'static>(&self, bus: &str, prop: &str) -> Option<T> {
        let r: (Variant<T>,) =
            self.conn.with_proxy(bus, PATH, TIMEOUT).method_call(PROPS, "Get", (PLAYER, prop)).ok()?;
        Some(r.0 .0)
    }

    /// (Re)read one player completely.
    fn add(&mut self, bus: &str) {
        let owner: Option<(String,)> = self
            .conn
            .with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
            .method_call("org.freedesktop.DBus", "GetNameOwner", (bus,))
            .ok();
        if let Some((o,)) = owner {
            self.owners.insert(o, bus.to_string());
        }
        let mut p = Player { name: bus.trim_start_matches(PREFIX).to_string(), ..Default::default() };
        p.playing = self.get::<String>(bus, "PlaybackStatus").as_deref() == Some("Playing");
        if let Some(md) = self.get::<PropMap>(bus, "Metadata") {
            apply_metadata(&mut p, &md);
            if let Some(id) = md.get("mpris:trackid").and_then(|v| v.0.as_str()).and_then(|s| dbus::Path::new(s.to_string()).ok()) {
                self.track_ids.insert(bus.to_string(), id);
            }
        }
        self.read_position(bus, &mut p);
        if p.playing {
            self.last = p.name.clone();
        }
        self.players.insert(bus.to_string(), p);
    }

    fn read_position(&self, bus: &str, p: &mut Player) {
        if let Some(pos) = self.get::<i64>(bus, "Position") {
            p.pos_us = pos;
            p.pos_at = Some(Instant::now());
        }
    }

    fn remove(&mut self, bus: &str) {
        self.players.remove(bus);
        self.track_ids.remove(bus);
        self.owners.retain(|_, b| b != bus);
    }

    /// Drain the bus. `Ok(true)` if anything we show may have changed;
    /// `Err` when the session bus went away.
    pub fn on_readable(&mut self) -> Result<bool, ()> {
        self.conn.channel().read_write(Some(Duration::ZERO))?;
        let mut changed = false;
        while let Some(msg) = self.conn.channel().pop_message() {
            if msg.msg_type() != MessageType::Signal {
                continue;
            }
            let member = msg.member().map(|m| m.to_string()).unwrap_or_default();
            let sender = msg.sender().map(|s| s.to_string()).unwrap_or_default();
            match member.as_str() {
                "NameOwnerChanged" => {
                    if let Ok((name, _old, new)) = msg.read3::<String, String, String>() {
                        if !name.starts_with(PREFIX) {
                            continue;
                        }
                        if new.is_empty() {
                            self.remove(&name);
                        } else {
                            self.add(&name);
                        }
                        changed = true;
                    }
                }
                "PropertiesChanged" => {
                    let Some(bus) = self.owners.get(&sender).cloned() else { continue };
                    let Ok((iface, props)) = msg.read2::<String, PropMap>() else { continue };
                    if iface != PLAYER {
                        continue;
                    }
                    // Status or track changed: re-read this player (cheap,
                    // in-process; the changed map's nested Metadata is
                    // simpler to fetch typed than to decode dynamically).
                    if props.contains_key("PlaybackStatus") || props.contains_key("Metadata") {
                        self.add(&bus);
                        changed = true;
                    }
                }
                "Seeked" => {
                    let Some(bus) = self.owners.get(&sender).cloned() else { continue };
                    if let (Ok(pos), Some(p)) = (msg.read1::<i64>(), self.players.get_mut(&bus)) {
                        p.pos_us = pos;
                        p.pos_at = Some(Instant::now());
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        Ok(changed)
    }

    /// The player shown (Notch.qml selection) and its state.
    pub fn now_playing(&self) -> NowPlaying {
        select(&self.players.values().collect::<Vec<_>>(), &self.last)
    }

    /// Extrapolated position (s) of the named player.
    pub fn position(&self, name: &str) -> f64 {
        self.players
            .values()
            .find(|p| p.name == name)
            .map(|p| p.position(Instant::now()))
            .unwrap_or(0.0)
    }

    /// Send a player method without waiting for the reply: a busy or hung
    /// player must never stall the caller (the bar's main loop). The
    /// message is flushed to the bus before this returns.
    fn send(&self, bus: &str, method: &str, args: impl FnOnce(dbus::Message) -> dbus::Message) {
        let Ok(msg) = dbus::Message::new_method_call(bus, PATH, PLAYER, method) else { return };
        let mut msg = args(msg);
        msg.set_no_reply(true);
        let ch = self.conn.channel();
        if ch.send(msg).is_err() {
            eprintln!("xiq: mpris {method}: send failed");
        }
        ch.flush();
    }

    /// Call a no-argument `org.mpris.MediaPlayer2.Player` method.
    pub fn call(&self, name: &str, method: &str) {
        self.send(&format!("{PREFIX}{name}"), method, |m| m);
    }

    pub fn play_pause(&self, name: &str) {
        self.call(name, "PlayPause");
    }

    pub fn next(&self, name: &str) {
        self.call(name, "Next");
    }

    pub fn previous(&self, name: &str) {
        self.call(name, "Previous");
    }

    /// Seek to `secs` (MPRIS SetPosition needs the current track id).
    pub fn seek(&mut self, name: &str, secs: f64) {
        let bus = format!("{PREFIX}{name}");
        let Some(id) = self.track_ids.get(&bus).cloned() else { return };
        let us = (secs.max(0.0) * 1e6) as i64;
        self.send(&bus, "SetPosition", |m| m.append2(id, us));
        // Optimistic; the player's Seeked signal confirms.
        if let Some(p) = self.players.get_mut(&bus) {
            p.pos_us = us;
            p.pos_at = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(name: &str, playing: bool, title: &str, artist: &str) -> Player {
        Player { name: name.into(), playing, title: title.into(), artist: artist.into(), ..Default::default() }
    }

    #[test]
    fn playing_player_wins_and_song_is_formatted() {
        let a = player("firefox", false, "Video", "");
        let b = player("spotify", true, "five4three2one", "Layto");
        let np = select(&[&a, &b], "");
        assert_eq!(np.player, "spotify");
        assert!(np.playing);
        assert_eq!(np.song, "five4three2one \u{2014} Layto");
        assert_eq!(select(&[&a], "").song, "Video", "falls back to the first");
        assert_eq!(select(&[], ""), NowPlaying::default());
    }

    #[test]
    fn paused_player_stays_selected() {
        // Spotify paused, an idle browser around (sorting first): play must
        // still go to Spotify.
        let a = player("brave.instance1", false, "Tab", "");
        let b = player("spotify", false, "Song", "Artist");
        assert_eq!(select(&[&a, &b], "spotify").player, "spotify");
        assert_eq!(select(&[&a, &b], "gone").player, "brave.instance1", "else the first");
    }

    #[test]
    fn song_is_capped_at_40_chars() {
        let p = player("p", true, &"x".repeat(60), "A");
        assert_eq!(select(&[&p], "").song.chars().count(), 40);
    }

    #[test]
    fn metadata_is_decoded() {
        let mut md = PropMap::new();
        md.insert("xesam:title".into(), Variant(Box::new("FRIENDLYFIRE".to_string())));
        md.insert("xesam:artist".into(), Variant(Box::new(vec!["Red Leather".to_string(), "X".to_string()])));
        md.insert("mpris:length".into(), Variant(Box::new(213_783_000i64)));
        md.insert("mpris:artUrl".into(), Variant(Box::new("https://i.scdn.co/image/ab".to_string())));
        let mut p = Player::default();
        apply_metadata(&mut p, &md);
        assert_eq!(p.title, "FRIENDLYFIRE");
        assert_eq!(p.artist, "Red Leather, X");
        assert_eq!(p.length_us, 213_783_000);
        assert_eq!(p.art_url, "https://i.scdn.co/image/ab");
        // u64 length (some players)
        md.insert("mpris:length".into(), Variant(Box::new(5u64)));
        apply_metadata(&mut p, &md);
        assert_eq!(p.length_us, 5);
    }

    #[test]
    fn position_extrapolates_only_while_playing() {
        let t0 = Instant::now();
        let mut p = Player { pos_us: 10_000_000, pos_at: Some(t0), playing: true, ..Default::default() };
        let later = t0 + Duration::from_millis(2500);
        assert!((p.position(later) - 12.5).abs() < 1e-6);
        p.playing = false;
        assert!((p.position(later) - 10.0).abs() < 1e-6, "paused: frozen");
    }
}
