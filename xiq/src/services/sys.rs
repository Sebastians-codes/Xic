//! Data for the system panel (SysContent.qml): machine stats, network,
//! VPN, Bluetooth, audio devices, power profile and fedup.
//!
//! Costs nothing while the panel is closed. Cheap stats come straight from
//! the kernel on the main thread (`/proc/stat`, `/proc/meminfo`, `statvfs`,
//! sysfs battery, `/proc/net/route` — no subprocesses). Everything slower
//! (`nmcli`, `bluetoothctl`, `pactl`, the power profile, fedup's HTTP API)
//! runs on a worker thread, only while something shows it and as often as
//! that needs ([`Pace`], [`Topics`]), and wakes the main `poll()` through a pipe when a
//! fresh snapshot is ready. Actions
//! (connect, toggle, set default) go through the same worker, which then
//! refreshes immediately so the panel shows the result.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ------------------------------------------------------------------ stats --

/// Machine stats, 0..=1 each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub cpu: f32,
    pub ram: f32,
    pub disk: f32,
    /// Battery charge and whether it's charging (None: no battery).
    pub battery: Option<(f32, bool)>,
    /// Interface of the default route ("enp2s0", "wlan0"; "" = offline).
    pub route: String,
}

/// Samples stats; CPU is the busy share between two consecutive samples
/// (no sleeping — the panel's 2 s tick is the interval).
#[derive(Default)]
pub struct Sampler {
    prev_cpu: Option<(u64, u64)>,
}

/// `/proc/stat` first line -> (total, idle incl. iowait).
pub fn parse_cpu(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().next()?;
    let v: Vec<u64> = line.split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
    if v.len() < 5 {
        return None;
    }
    Some((v.iter().sum(), v[3] + v[4]))
}

/// `/proc/meminfo` -> used share (1 - MemAvailable/MemTotal).
pub fn parse_mem(meminfo: &str) -> Option<f32> {
    let get = |k: &str| {
        meminfo.lines().find(|l| l.starts_with(k))?.split_whitespace().nth(1)?.parse::<f64>().ok()
    };
    let (t, a) = (get("MemTotal:")?, get("MemAvailable:")?);
    (t > 0.0).then(|| (1.0 - a / t).clamp(0.0, 1.0) as f32)
}

/// `/proc/net/route` -> interface of the lowest-metric default route.
pub fn parse_route(route: &str) -> String {
    route
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() > 6 && f[1] == "00000000").then(|| (f[6].parse::<u32>().unwrap_or(u32::MAX), f[0]))
        })
        .min()
        .map(|(_, i)| i.to_string())
        .unwrap_or_default()
}

fn disk_used(path: &str) -> Option<f32> {
    let c = std::ffi::CString::new(path).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 || s.f_blocks == 0 {
        return None;
    }
    // Like df: used / (used + available to users).
    let used = (s.f_blocks - s.f_bfree) as f64;
    Some((used / (used + s.f_bavail as f64)).clamp(0.0, 1.0) as f32)
}

/// The machine's own battery (None on a desktop). A wireless mouse or
/// keyboard reports itself as a "Battery" too, with scope "Device": skipped.
fn battery() -> Option<(f32, bool)> {
    let dir = std::fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path()).find(|p| {
        std::fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "Battery")
            && std::fs::read_to_string(p.join("scope")).map_or(true, |s| s.trim() != "Device")
    })?;
    let cap: f32 = std::fs::read_to_string(dir.join("capacity")).ok()?.trim().parse().ok()?;
    let status = std::fs::read_to_string(dir.join("status")).unwrap_or_default();
    Some(((cap / 100.0).clamp(0.0, 1.0), status.trim() == "Charging"))
}

impl Sampler {
    pub fn sample(&mut self) -> Stats {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let cpu_now = parse_cpu(&read("/proc/stat"));
        let cpu = match (self.prev_cpu, cpu_now) {
            (Some((t0, i0)), Some((t1, i1))) if t1 > t0 => {
                let (dt, di) = ((t1 - t0) as f32, (i1.saturating_sub(i0)) as f32);
                ((dt - di) / dt).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };
        self.prev_cpu = cpu_now;
        Stats {
            cpu,
            ram: parse_mem(&read("/proc/meminfo")).unwrap_or(0.0),
            disk: disk_used("/").unwrap_or(0.0),
            battery: battery(),
            route: parse_route(&read("/proc/net/route")),
        }
    }
}

// --------------------------------------------------------------- snapshot --

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Net {
    pub ssid: String,
    /// 0..=100
    pub signal: u8,
    pub connected: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vpn {
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BtDevice {
    pub mac: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioDev {
    pub name: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fedup {
    pub updates: u32,
    pub desired: u32,
    pub managed: u32,
    pub orphaned: u32,
    /// (manager, pending updates), only managers with updates.
    pub managers: Vec<(String, u32)>,
}

/// Everything the worker gathers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub wifi_on: bool,
    pub nets: Vec<Net>,
    pub vpns: Vec<Vpn>,
    pub bt_on: Option<bool>,
    pub bt: Vec<BtDevice>,
    pub sinks: Vec<AudioDev>,
    pub sink: String,
    pub sources: Vec<AudioDev>,
    pub source: String,
    /// "balanced" | "performance" | "power-saver" ("" if unavailable).
    pub profile: String,
    /// None: `fedup serve` isn't running (section hidden).
    pub fedup: Option<Fedup>,
}

/// Visible networks: one row per SSID (the strongest access point / band;
/// connected if any of them is), hidden SSIDs dropped, connected first then
/// by signal, at most `max`.
pub fn parse_wifi(out: &str, max: usize) -> Vec<Net> {
    let mut by: Vec<Net> = Vec::new();
    for l in out.lines() {
        // IN-USE:SSID:SIGNAL:SECURITY — SSID may contain escaped colons.
        let f = split_terse(l);
        if f.len() < 3 || f[1].is_empty() {
            continue;
        }
        let (inuse, ssid, signal) = (f[0] == "*", f[1].clone(), f[2].parse::<u8>().unwrap_or(0));
        match by.iter_mut().find(|n| n.ssid == ssid) {
            Some(n) => {
                n.signal = n.signal.max(signal);
                n.connected |= inuse;
            }
            None => by.push(Net { ssid, signal, connected: inuse }),
        }
    }
    by.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
    by.truncate(max);
    by
}

/// nmcli `-t` fields: `:` separates, `\:` and `\\` are escapes.
fn split_terse(l: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut it = l.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                if let Some(n) = it.next() {
                    out.last_mut().unwrap().push(n);
                }
            }
            ':' => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out
}

/// VPN / WireGuard connections from `nmcli -t -f NAME,TYPE,ACTIVE con show`,
/// active first, then by name.
pub fn parse_vpns(out: &str) -> Vec<Vpn> {
    let mut v: Vec<Vpn> = out
        .lines()
        .filter_map(|l| {
            let f = split_terse(l);
            (f.len() >= 3 && (f[1] == "vpn" || f[1] == "wireguard")).then(|| Vpn { name: f[0].clone(), active: f[2] == "yes" })
        })
        .collect();
    v.sort_by(|a, b| b.active.cmp(&a.active).then(a.name.cmp(&b.name)));
    v
}

/// `bluetoothctl devices Paired` -> (mac, name).
pub fn parse_bt_devices(out: &str) -> Vec<(String, String)> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.strip_prefix("Device ")?.splitn(2, ' ');
            Some((it.next()?.to_string(), it.next().unwrap_or("").to_string()))
        })
        .collect()
}

/// `bluetoothctl info MAC` -> (connected, battery %).
pub fn parse_bt_info(out: &str) -> (bool, Option<u8>) {
    let connected = out.lines().any(|l| l.trim() == "Connected: yes");
    // "Battery Percentage: 0x55 (85)"
    let battery = out
        .lines()
        .find_map(|l| l.trim().strip_prefix("Battery Percentage:"))
        .and_then(|v| v.rsplit('(').next()?.trim_end_matches(')').trim().parse().ok());
    (connected, battery)
}

/// The default sink and source (`pactl -f json info`).
fn parse_pactl_defaults(json: &str) -> (String, String) {
    let info: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let name = |key: &str| info[key].as_str().unwrap_or_default().to_string();
    (name("default_sink_name"), name("default_source_name"))
}

/// `pactl -f json list sinks|sources` -> devices (monitors excluded).
pub fn parse_pactl_devices(json: &str) -> Vec<AudioDev> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let name = d["name"].as_str()?.to_string();
            if name.ends_with(".monitor") {
                return None;
            }
            // pactl pads some descriptions with runs of spaces.
            let label = d["description"].as_str().unwrap_or(&name).split_whitespace().collect::<Vec<_>>().join(" ");
            Some(AudioDev { name, label })
        })
        .collect()
}

/// fedup's `/v1/info` + `/v1/updates` JSON.
pub fn parse_fedup(info: &str, updates: &str) -> Option<Fedup> {
    let i: serde_json::Value = serde_json::from_str(info).ok()?;
    let t = i.get("totals")?.as_object()?;
    let n = |k: &str| t.get(k).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let u: serde_json::Value = serde_json::from_str(updates).unwrap_or_default();
    let managers = u["managers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| Some((m["name"].as_str()?.to_string(), m["count"].as_u64().unwrap_or(0) as u32)))
        .filter(|(_, c)| *c > 0)
        .collect();
    Some(Fedup {
        updates: n("updates_available"),
        desired: n("desired_packages"),
        managed: n("managed_packages"),
        orphaned: n("orphaned_packages"),
        managers,
    })
}

// ----------------------------------------------------------------- worker --

/// Things the panel can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum SysAction {
    WifiPower(bool),
    /// Connect to a known network by SSID.
    WifiConnect(String),
    /// Bring a VPN connection up (true) or down.
    Vpn(String, bool),
    BtPower(bool),
    /// Connect (true) or disconnect a device by MAC.
    Bt(String, bool),
    DefaultSink(String),
    DefaultSource(String),
    Profile(String),
}

enum Msg {
    Look(Topics),
    Act(SysAction),
}

/// Rows of networks / Bluetooth devices shown (SysContent.qml).
const MAX_NETS: usize = 4;
const MAX_BT: usize = 3;
/// What of a snapshot is wanted: each costs programs of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Topics(u8);

impl Topics {
    pub const NONE: Topics = Topics(0);
    pub const NET: Topics = Topics(1);
    pub const BLUETOOTH: Topics = Topics(1 << 1);
    pub const SOUND: Topics = Topics(1 << 2);
    pub const POWER: Topics = Topics(1 << 3);
    pub const FEDUP: Topics = Topics(1 << 4);
    pub const ALL: Topics = Topics((1 << 5) - 1);

    pub fn has(self, topic: Topics) -> bool {
        self.0 & topic.0 == topic.0
    }

    pub fn without(self, other: Topics) -> Topics {
        Topics(self.0 & !other.0)
    }
}

impl std::ops::BitOr for Topics {
    type Output = Topics;

    fn bitor(self, other: Topics) -> Topics {
        Topics(self.0 | other.0)
    }
}

/// How often a snapshot is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Pace {
    /// Nothing shows it.
    #[default]
    Never,
    /// Widgets do, beside a window over a whole screen.
    Rare,
    /// Widgets do, which are glanced at.
    Slow,
    /// The panel is open.
    Fast,
}

impl Pace {
    fn period(self) -> Option<Duration> {
        match self {
            Pace::Never => None,
            Pace::Rare => Some(Duration::from_secs(60)),
            Pace::Slow => Some(Duration::from_secs(15)),
            Pace::Fast => Some(Duration::from_secs(3)),
        }
    }
}

/// What is shown of a snapshot, and how often that is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pace: Pace,
    topics: Topics,
    /// Those whose changes are heard of ([`SysWorker::changed`]): time
    /// passing says nothing of them.
    heard: Topics,
}

impl Wanted {
    /// What the open panel, or without it widgets that show `widgets`, ask
    /// for; `covered` says a window is over a whole screen.
    pub fn of(panel: bool, widgets: Topics, covered: bool, heard: Topics) -> Self {
        let (pace, topics) = match (panel, covered) {
            (true, _) => (Pace::Fast, Topics::ALL),
            (false, _) if widgets == Topics::NONE => (Pace::Never, Topics::NONE),
            (false, true) => (Pace::Rare, widgets),
            (false, false) => (Pace::Slow, widgets),
        };
        Self { pace, topics, heard }
    }

    /// How often time alone is a reason to look, and at what.
    fn timed(self) -> Option<(Duration, Topics)> {
        let topics = self.topics.without(self.heard);
        self.pace.period().filter(|_| topics != Topics::NONE).map(|period| (period, topics))
    }

    /// What is to be looked at now that this is wanted instead of `was`.
    fn news(self, was: Self) -> Topics {
        // Looked at more often from now on: what there is may be old.
        let old = if self.pace > was.pace { Topics::NONE } else { was.topics };
        self.topics.without(old)
    }
}

/// fedup's server caches; asking more often is pointless.
const FEDUP_PERIOD: Duration = Duration::from_secs(60);

pub struct SysWorker {
    tx: Sender<Msg>,
    done: Receiver<Snapshot>,
    wake: OwnedFd,
    wanted: Arc<Mutex<Wanted>>,
}

fn run(argv: &[&str]) -> String {
    Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn act(a: &SysAction) {
    let onoff = |b: bool| if b { "on" } else { "off" };
    match a {
        SysAction::WifiPower(on) => drop(run(&["nmcli", "radio", "wifi", onoff(*on)])),
        SysAction::WifiConnect(ssid) => drop(run(&["nmcli", "device", "wifi", "connect", ssid])),
        SysAction::Vpn(name, up) => drop(run(&["nmcli", "connection", if *up { "up" } else { "down" }, "id", name])),
        SysAction::BtPower(on) => drop(run(&["bluetoothctl", "power", onoff(*on)])),
        SysAction::Bt(mac, c) => drop(run(&["bluetoothctl", if *c { "connect" } else { "disconnect" }, mac])),
        SysAction::DefaultSink(n) => drop(run(&["pactl", "set-default-sink", n])),
        SysAction::DefaultSource(n) => drop(run(&["pactl", "set-default-source", n])),
        SysAction::Profile(p) => drop(run(&["powerprofilesctl", "set", p])),
    }
}

/// The power profile, asked of its daemon: `powerprofilesctl` starts a Python
/// for it.
fn profile() -> Option<String> {
    use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
    const NAME: &str = "org.freedesktop.UPower.PowerProfiles";
    let bus = dbus::blocking::Connection::new_system().ok()?;
    let daemon = bus.with_proxy(NAME, "/org/freedesktop/UPower/PowerProfiles", Duration::from_secs(2));
    daemon.get(NAME, "ActiveProfile").ok()
}

/// Looks at `topics` anew; the rest of `snap` stays as it was.
fn gather(snap: &mut Snapshot, topics: Topics, fedup: &mut Option<Instant>) {
    if topics.has(Topics::NET) {
        snap.wifi_on = run(&["nmcli", "radio", "wifi"]).trim() == "enabled";
        snap.nets = parse_wifi(&run(&["nmcli", "-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", "no"]), MAX_NETS);
        snap.vpns = parse_vpns(&run(&["nmcli", "-t", "-f", "NAME,TYPE,ACTIVE", "connection", "show"]));
    }
    if topics.has(Topics::BLUETOOTH) {
        gather_bluetooth(snap);
    }
    if topics.has(Topics::SOUND) {
        snap.sinks = parse_pactl_devices(&run(&["pactl", "-f", "json", "list", "sinks"]));
        snap.sources = parse_pactl_devices(&run(&["pactl", "-f", "json", "list", "sources"]));
        (snap.sink, snap.source) = parse_pactl_defaults(&run(&["pactl", "-f", "json", "info"]));
    }
    if topics.has(Topics::POWER) {
        snap.profile = profile().unwrap_or_default();
    }
    if topics.has(Topics::FEDUP) && fedup.is_none_or(|t| t.elapsed() >= FEDUP_PERIOD) {
        let info = run(&["curl", "-sm", "3", "http://localhost:8641/v1/info"]);
        let updates = if info.is_empty() { String::new() } else { run(&["curl", "-sm", "10", "http://localhost:8641/v1/updates"]) };
        (*fedup, snap.fedup) = (Some(Instant::now()), parse_fedup(&info, &updates));
    }
}

fn gather_bluetooth(snap: &mut Snapshot) {
    let show = run(&["bluetoothctl", "show"]);
    snap.bt_on = (!show.is_empty()).then(|| show.lines().any(|l| l.trim() == "Powered: yes"));
    // Switched off, no device is connected and none is listed.
    if snap.bt_on != Some(true) {
        snap.bt.clear();
        return;
    }
    snap.bt = parse_bt_devices(&run(&["bluetoothctl", "devices", "Paired"]))
        .into_iter()
        .map(|(mac, name)| {
            let (connected, battery) = parse_bt_info(&run(&["bluetoothctl", "info", &mac]));
            BtDevice { mac, name, connected, battery }
        })
        .collect();
    snap.bt.sort_by_key(|d| std::cmp::Reverse(d.connected));
    snap.bt.truncate(MAX_BT);
}

/// What the worker is to look at next; `None` once nobody asks any more.
fn next(asked: &Receiver<Msg>, wanted: &Mutex<Wanted>) -> Option<Topics> {
    let want = || *wanted.lock().unwrap_or_else(|broken| broken.into_inner());
    // Idle: block until asked.
    let first = match want().timed() {
        None => Some(asked.recv().ok()?),
        Some((period, _)) => match asked.recv_timeout(period) {
            Ok(msg) => Some(msg),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return None,
        },
    };
    let Some(first) = first else {
        // (Nothing, if nothing shows it any more.)
        return Some(want().timed().map_or(Topics::NONE, |(_, topics)| topics));
    };
    // Collapse a burst of requests into one look.
    let mut topics = Topics::NONE;
    for msg in std::iter::once(first).chain(asked.try_iter()) {
        topics = topics
            | match msg {
                Msg::Look(at) => at,
                Msg::Act(a) => {
                    act(&a);
                    want().topics
                }
            };
    }
    Some(topics)
}

impl SysWorker {
    pub fn spawn() -> Option<Self> {
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return None;
        }
        let (wake, wake_w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let (tx, rx) = channel::<Msg>();
        let (done_tx, done) = channel();
        let wanted = Arc::new(Mutex::new(Wanted::default()));
        let want = wanted.clone();
        std::thread::spawn(move || {
            let (mut snap, mut fedup) = (Snapshot::default(), None);
            while let Some(topics) = next(&rx, &want) {
                if topics == Topics::NONE {
                    continue;
                }
                gather(&mut snap, topics, &mut fedup);
                if done_tx.send(snap.clone()).is_err() {
                    break;
                }
                unsafe { libc::write(wake_w.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
            }
        });
        Some(Self { tx, done, wake, wanted })
    }

    /// From now on this is wanted; what is new in it is looked at right away.
    pub fn want(&self, now: Wanted) {
        let was = std::mem::replace(&mut *self.wanted.lock().unwrap_or_else(|broken| broken.into_inner()), now);
        self.look(now.news(was));
        // The worker sleeps by the old pace: it is to take the new one.
        if now.timed() != was.timed() && now.news(was) == Topics::NONE {
            let _ = self.tx.send(Msg::Look(Topics::NONE));
        }
    }

    /// Something of `topics` has changed: a new snapshot now, if any of them
    /// is wanted.
    pub fn changed(&self, topics: Topics) {
        let shown = self.wanted.lock().unwrap_or_else(|broken| broken.into_inner()).topics;
        self.look(topics.without(Topics::ALL.without(shown)));
    }

    fn look(&self, topics: Topics) {
        if topics != Topics::NONE {
            let _ = self.tx.send(Msg::Look(topics));
        }
    }

    pub fn act(&self, a: SysAction) {
        let _ = self.tx.send(Msg::Act(a));
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    /// The newest snapshot, if one arrived.
    pub fn take(&self) -> Option<Snapshot> {
        let mut sink = [0u8; 64];
        while unsafe { libc::read(self.wake.as_raw_fd(), sink.as_mut_ptr().cast(), sink.len()) } > 0 {}
        self.done.try_iter().last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOUND: Topics = Topics::SOUND;
    const NET: Topics = Topics::NET;

    /// What widgets that show `topics` want, sound's changes being heard of.
    fn widgets(topics: Topics) -> Wanted {
        Wanted::of(false, topics, false, SOUND)
    }

    #[test]
    fn the_panel_wants_all_often_widgets_what_they_show_seldom_and_nothing_nothing() {
        let panel = Wanted::of(true, NET, true, Topics::NONE);
        assert_eq!(panel.timed(), Some((Duration::from_secs(3), Topics::ALL)));
        assert_eq!(widgets(NET).timed(), Some((Duration::from_secs(15), NET)));
        assert_eq!(widgets(Topics::NONE).timed(), None);
        // Behind a game nobody glances at them, but on the other screen.
        let covered = Wanted::of(false, NET, true, Topics::NONE);
        assert_eq!(covered.timed(), Some((Duration::from_secs(60), NET)));
    }

    #[test]
    fn what_is_heard_of_is_not_looked_at_for_the_time_alone() {
        assert_eq!(widgets(SOUND).timed(), None);
        assert_eq!(widgets(SOUND | NET).timed().map(|t| t.1), Some(NET));
        // Unless nothing says when it changes.
        assert!(Wanted::of(false, SOUND, false, Topics::NONE).timed().is_some());
    }

    /// A worker without its thread: what it would be asked to look at.
    fn idle() -> (SysWorker, Receiver<Msg>) {
        let (tx, asked) = channel();
        let wake = std::fs::File::open("/dev/null").unwrap().into();
        (SysWorker { tx, done: channel().1, wake, wanted: Arc::default() }, asked)
    }

    fn looks(asked: &Receiver<Msg>) -> Topics {
        asked.try_iter().fold(Topics::NONE, |all, msg| match msg {
            Msg::Look(topics) => all | topics,
            Msg::Act(_) => all,
        })
    }

    #[test]
    fn accepts_more_shown_a_faster_pace_and_a_change_as_reasons_to_look_at_once() {
        let (worker, asked) = idle();
        worker.want(widgets(SOUND));
        assert_eq!(looks(&asked), SOUND);
        worker.want(widgets(SOUND | NET));
        assert_eq!(looks(&asked), NET, "sound is there already");
        worker.changed(SOUND);
        assert_eq!(looks(&asked), SOUND);
        worker.want(Wanted::of(true, SOUND, false, SOUND));
        assert_eq!(looks(&asked), Topics::ALL);
    }

    #[test]
    fn rejects_looking_for_less_the_same_or_what_nothing_shows() {
        let (worker, asked) = idle();
        worker.changed(SOUND);
        worker.want(widgets(NET));
        looks(&asked);
        for now in [widgets(NET), Wanted::of(false, NET, true, SOUND), widgets(Topics::NONE)] {
            worker.want(now);
            worker.changed(SOUND);
            assert_eq!(looks(&asked), Topics::NONE, "{now:?}");
        }
    }

    #[test]
    fn a_burst_is_one_look_and_the_end_of_whoever_asks_is_the_end() {
        let (worker, asked) = idle();
        let wanted = worker.wanted.clone();
        worker.want(widgets(NET));
        worker.changed(NET);
        worker.look(SOUND);
        assert_eq!(next(&asked, &wanted), Some(NET | SOUND));
        drop(worker);
        assert_eq!(next(&asked, &wanted), None);
    }

    #[test]
    fn the_default_devices_are_read_from_one_answer() {
        let info = r#"{"server_name":"x","default_sink_name":"out","default_source_name":"in"}"#;
        assert_eq!(parse_pactl_defaults(info), ("out".into(), "in".into()));
        assert_eq!(parse_pactl_defaults(""), Default::default());
    }

    #[test]
    fn cpu_mem_route() {
        let (t, i) = parse_cpu("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3").unwrap();
        assert_eq!((t, i), (1000, 850));
        let m = parse_mem("MemTotal:       16000000 kB\nMemFree: 1 kB\nMemAvailable:    4000000 kB\n").unwrap();
        assert!((m - 0.75).abs() < 1e-6);
        let route = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\n\
                     wlan0\t00000000\t0144A8C0\t0003\t0\t0\t600\t00000000\n\
                     enp2s0\t00000000\t0144A8C0\t0003\t0\t0\t100\t00000000\n\
                     enp2s0\t0044A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\n";
        assert_eq!(parse_route(route), "enp2s0", "lowest-metric default route");
        assert_eq!(parse_route("Iface\tDestination\n"), "");
    }

    #[test]
    fn wifi_merges_access_points_and_drops_hidden() {
        // Real shape: one SSID per AP/band, a hidden SSID, an escaped colon.
        let out = " :Thedvall:100:WPA2\n :Thedvall_IoT:100:WPA1 WPA2\n*:Thedvall:96:WPA2\n :Thedvall:84:WPA2\n ::84:WPA2\n :Cafe\\:Guest:40:\n";
        let nets = parse_wifi(out, 4);
        let names: Vec<_> = nets.iter().map(|n| (n.ssid.as_str(), n.signal, n.connected)).collect();
        assert_eq!(names, [("Thedvall", 100, true), ("Thedvall_IoT", 100, false), ("Cafe:Guest", 40, false)]);
        assert_eq!(parse_wifi(out, 1).len(), 1);
    }

    #[test]
    fn vpns_only_vpn_types_active_first() {
        let out = "Wired connection 1:802-3-ethernet:yes\npvpn-killswitch-ipv6:dummy:yes\nZ Office:vpn:no\nProtonVPN SE#458:wireguard:yes\n";
        let v = parse_vpns(out);
        assert_eq!(v, [Vpn { name: "ProtonVPN SE#458".into(), active: true }, Vpn { name: "Z Office".into(), active: false }]);
    }

    #[test]
    fn bluetooth() {
        assert_eq!(
            parse_bt_devices("Device 11:22:33:44:55:66 WH-1000XM4\nDevice AA:BB:CC:DD:EE:FF Mouse\n"),
            [("11:22:33:44:55:66".into(), "WH-1000XM4".into()), ("AA:BB:CC:DD:EE:FF".into(), "Mouse".into())]
        );
        let info = "Device 11:22\n\tConnected: yes\n\tBattery Percentage: 0x55 (85)\n";
        assert_eq!(parse_bt_info(info), (true, Some(85)));
        assert_eq!(parse_bt_info("\tConnected: no\n"), (false, None));
    }

    #[test]
    fn audio_devices_skip_monitors_and_tidy_labels() {
        let json = r#"[{"name":"alsa_output.usb.analog-stereo","description":"C-Media USB Audio Device    Analog Stereo"},
                       {"name":"alsa_output.usb.analog-stereo.monitor","description":"Monitor of C-Media"}]"#;
        assert_eq!(
            parse_pactl_devices(json),
            [AudioDev { name: "alsa_output.usb.analog-stereo".into(), label: "C-Media USB Audio Device Analog Stereo".into() }]
        );
    }

    #[test]
    fn fedup_online_and_offline() {
        let f = parse_fedup(
            r#"{"totals":{"updates_available":3,"desired_packages":120,"managed_packages":118,"orphaned_packages":2}}"#,
            r#"{"managers":[{"name":"pacman","count":3},{"name":"cargo","count":0}]}"#,
        )
        .unwrap();
        assert_eq!((f.updates, f.desired, f.managed, f.orphaned), (3, 120, 118, 2));
        assert_eq!(f.managers, [("pacman".into(), 3)], "managers without updates hidden");
        assert!(parse_fedup("", "").is_none(), "server not running");
    }

    #[test]
    fn sampler_reads_this_machine() {
        let mut s = Sampler::default();
        let a = s.sample();
        assert!(a.ram > 0.0 && a.ram < 1.0 && a.disk > 0.0 && a.disk <= 1.0);
        let b = s.sample(); // second sample has a CPU delta
        assert!((0.0..=1.0).contains(&b.cpu));
    }
}
