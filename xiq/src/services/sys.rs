//! Data for the system panel (SysContent.qml): machine stats, network,
//! VPN, Bluetooth, audio devices, power profile and fedup.
//!
//! Costs nothing while the panel is closed. Cheap stats come straight from
//! the kernel on the main thread (`/proc/stat`, `/proc/meminfo`, `statvfs`,
//! sysfs battery, `/proc/net/route` — no subprocesses). Everything slower
//! runs on a worker thread, only while something shows it ([`Topics`]), and
//! wakes the main `poll()` through a pipe when a fresh snapshot is ready.
//!
//! NetworkManager, BlueZ and the power profiles' daemon are asked over the
//! system bus ([`bus`]) and say themselves when something changes; sound does
//! too (`pactl subscribe`). Only what nobody tells of (fedup's HTTP API) or
//! what drifts (a signal's strength) goes by the clock ([`Pace`],
//! [`agenda`]). Actions (connect, toggle, set default) go through the same
//! worker; what comes of them is looked at once they are answered.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agenda::Agenda;
use bus::Bus;
use pairing::Step;

use crate::lock::secret::Secret;

mod agenda;
mod bluetooth;
mod bus;
#[cfg(test)]
mod fakes;
#[cfg(test)]
mod heard_tests;
mod joining;
mod network;
mod pairing;
mod power;

pub use pairing::{Answer, Code, Paired};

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
    pub needs: Needs,
}

/// What it takes to connect to a network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Needs {
    /// Nothing: it is open, or was connected to before.
    #[default]
    Nothing,
    /// A password, of at least that many characters.
    Password { least: usize },
    /// More than that, as a name and a certificate: not asked for here.
    More,
}

impl Needs {
    /// What is wrong with `password` as one for such a network, before it is
    /// even tried.
    pub fn refuses(self, password: &str) -> Option<&'static str> {
        const LONGEST: usize = 63;
        let Needs::Password { least } = self else { return Some("not asked for") };
        let key = password.len() == LONGEST + 1 && password.bytes().all(|b| b.is_ascii_hexdigit());
        match password.len() {
            short if short < least => Some("too short"),
            // (WPA3 alone has no such limit.)
            long if long > LONGEST && least > 1 && !key => Some("too long"),
            _ => None,
        }
    }
}

/// How connecting to a network with a password ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    Connected,
    WrongPassword,
    Failed,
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

/// A Bluetooth device that is in reach and not paired.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub mac: String,
    pub name: String,
}

/// What is asked of the user to pair a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// The attempt it is for ([`SysWorker::pair`]).
    pub attempt: u32,
    /// Each time something is asked it has another number.
    pub turn: u32,
    pub code: Code,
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
    /// The adapter searches for us, and what it found.
    pub searching: bool,
    pub found: Vec<Found>,
    pub sinks: Vec<AudioDev>,
    pub sink: String,
    pub sources: Vec<AudioDev>,
    pub source: String,
    /// "balanced" | "performance" | "power-saver" ("" if unavailable).
    pub profile: String,
    /// None: `fedup serve` isn't running (section hidden).
    pub fedup: Option<Fedup>,
    /// The last attempt that ended, by its number ([`SysWorker::join`]).
    pub joined: Option<(u32, Attempt)>,
    /// What is asked to pair a device.
    pub asked: Option<Asked>,
    /// The last device's pairing that ended, by its number.
    pub paired: Option<(u32, Paired)>,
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
    /// Connect to that network with a password; the attempt's number.
    Join(u32, String, Secret),
    /// Search for Bluetooth devices, or stop.
    Search(bool),
    /// Pair the device of that address; the attempt's number.
    Pair(u32, String),
    /// What the user says to what was asked, by its number.
    Answer(u32, Answer),
    StopPairing,
}

/// Rows of networks shown at a time, and networks known of.
pub const NETS_SHOWN: usize = 4;
const MAX_NETS: usize = 24;
/// Rows of Bluetooth devices shown (SysContent.qml).
const MAX_BT: usize = 3;
/// What of a snapshot is wanted: each is asked of somebody else.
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

    pub fn only(self, other: Topics) -> Topics {
        Topics(self.0 & other.0)
    }
}

impl std::ops::BitOr for Topics {
    type Output = Topics;

    fn bitor(self, other: Topics) -> Topics {
        Topics(self.0 | other.0)
    }
}

/// How often what goes by the clock is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Pace {
    /// Nothing shows it.
    #[default]
    Never,
    /// Widgets do, beside a window over a whole screen.
    Rare,
    /// Widgets do, which are glanced at.
    Slow,
    /// A popup is open.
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
    /// What the open popup, which shows `open`, and what is glanced at, as
    /// widgets and the bar's icons, which show `shown`, ask for; `covered`
    /// says a window is over a whole screen.
    pub fn of(open: Topics, shown: Topics, covered: bool, heard: Topics) -> Self {
        let topics = open | shown;
        let pace = match covered {
            _ if open != Topics::NONE => Pace::Fast,
            _ if shown == Topics::NONE => Pace::Never,
            true => Pace::Rare,
            false => Pace::Slow,
        };
        Self { pace, topics, heard }
    }

    /// What of this has to be looked at to know whether it changed, `heard`
    /// being what the worker itself is told of.
    fn untold(self, heard: Topics) -> Topics {
        self.topics.without(self.heard | heard)
    }

    /// How often `topics` are looked at by the clock.
    fn period(self, topics: Topics) -> Option<Duration> {
        let period = self.pace.period().filter(|_| topics != Topics::NONE)?;
        Some(if topics == Topics::FEDUP { period.max(FEDUP_PERIOD) } else { period })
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
    /// Wakes the worker for what was sent.
    bell: OwnedFd,
    done: Receiver<Snapshot>,
    wake: OwnedFd,
    wanted: Arc<Mutex<Wanted>>,
    /// The number of the last attempt to connect with a password, or to pair.
    attempts: std::cell::Cell<u32>,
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

/// The thread behind a [`SysWorker`].
struct Worker {
    asked: Receiver<Msg>,
    bell: OwnedFd,
    wanted: Arc<Mutex<Wanted>>,
    /// Where the system bus is, if not where it always is.
    address: Option<String>,
    bus: Option<Bus>,
    agenda: Agenda,
    snap: Snapshot,
    /// When fedup was last asked.
    fedup: Option<Instant>,
    /// The attempt to connect with a password that has not ended.
    joining: Option<u32>,
    /// The attempt to pair a device that has not ended.
    pairing: Option<u32>,
    /// How often something was asked to pair one.
    turns: u32,
}

impl Worker {
    fn wanted(&self) -> Wanted {
        *self.wanted.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    /// The topics the bus tells us of.
    fn heard(&self) -> Topics {
        self.bus.as_ref().map_or(Topics::NONE, Bus::heard)
    }

    /// The system bus, connected to if it is not yet.
    fn bus(&mut self) -> Option<&mut Bus> {
        if self.bus.is_none() {
            self.bus = Bus::open(self.address.as_deref());
        }
        self.bus.as_mut()
    }

    /// Takes in what was asked for and what the bus had to say; false once
    /// nobody asks any more.
    fn listen(&mut self) -> bool {
        drain(&self.bell);
        loop {
            match self.asked.try_recv() {
                Ok(Msg::Look(topics)) => self.agenda.ask(topics),
                Ok(Msg::Act(a)) => self.act(&a),
                Ok(Msg::Join(attempt, ssid, password)) => {
                    self.joining = Some(attempt);
                    if self.bus().and_then(|bus| network::join(bus, &ssid, &password)).is_none() {
                        self.joined(Attempt::Failed);
                    }
                }
                Ok(Msg::Search(on)) => {
                    // What is shown changes with it, if there is no answer.
                    if self.bus().and_then(|bus| bus.search(on)).is_none() {
                        self.agenda.ask(Topics::BLUETOOTH);
                    }
                }
                Ok(Msg::Pair(attempt, mac)) => {
                    self.pairing = Some(attempt);
                    if self.bus().and_then(|bus| bluetooth::pair(bus, &mac)).is_none() {
                        self.pairs(Step::Ended(Paired::Failed));
                    }
                }
                Ok(Msg::Answer(turn, answer)) => {
                    if self.snap.asked.as_ref().is_some_and(|a| a.turn == turn) {
                        self.snap.asked = None;
                        self.bus().into_iter().for_each(|bus| bus.answer(&answer));
                    }
                }
                Ok(Msg::StopPairing) => {
                    self.bus().into_iter().for_each(Bus::stop_pairing);
                    self.pairs(Step::Ended(Paired::Failed));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        let topics = self.wanted().topics;
        if let Some(bus) = self.bus.as_mut() {
            bus.hear(topics.only(bus::topics()));
            match bus.news() {
                Some(news) => {
                    let now = Instant::now();
                    // With no network in sight, any that comes is news.
                    let first = if self.snap.nets.is_empty() { news.later.only(Topics::NET) } else { Topics::NONE };
                    self.agenda.changed(news.soon | first, now);
                    self.agenda.drifted(news.later.without(first), now);
                    if let Some(end) = news.joined {
                        self.joined(end);
                    }
                    if let Some(step) = news.pairing {
                        self.pairs(step);
                    }
                }
                None => {
                    self.bus = None;
                    self.joined(Attempt::Failed);
                    self.pairs(Step::Ended(Paired::Failed));
                }
            }
        }
        true
    }

    /// The attempt to connect ended, if there is one: to be shown at once.
    fn joined(&mut self, end: Attempt) {
        if let Some(attempt) = self.joining.take() {
            self.snap.joined = Some((attempt, end));
            self.agenda.ask(Topics::NET);
        }
    }

    /// Pairing went on, if there is any: to be shown at once.
    fn pairs(&mut self, step: Step) {
        let Some(attempt) = self.pairing else { return };
        self.snap.asked = None;
        match step {
            Step::Asks(code) => {
                self.turns += 1;
                self.snap.asked = Some(Asked { attempt, turn: self.turns, code });
            }
            Step::AsksNothing => {}
            Step::Ended(end) => {
                self.snap.paired = Some((attempt, end));
                self.pairing = None;
            }
        }
        self.agenda.ask(Topics::BLUETOOTH);
    }

    fn act(&mut self, a: &SysAction) {
        // Waited for: nobody answers.
        let done = |argv: &[&str]| {
            run(argv);
            None
        };
        let (topic, told) = match a {
            SysAction::DefaultSink(n) => (Topics::SOUND, done(&["pactl", "set-default-sink", n])),
            SysAction::DefaultSource(n) => (Topics::SOUND, done(&["pactl", "set-default-source", n])),
            SysAction::WifiPower(on) => (Topics::NET, self.bus().and_then(|bus| network::power(bus, *on))),
            SysAction::WifiConnect(ssid) => (Topics::NET, self.bus().and_then(|bus| network::connect(bus, ssid))),
            SysAction::Vpn(name, up) => (Topics::NET, self.bus().and_then(|bus| network::vpn(bus, name, *up))),
            SysAction::BtPower(on) => (Topics::BLUETOOTH, self.bus().and_then(|bus| bluetooth::power(bus, *on))),
            SysAction::Bt(mac, on) => (Topics::BLUETOOTH, self.bus().and_then(|bus| bluetooth::connect(bus, mac, *on))),
            SysAction::Profile(p) => (Topics::POWER, self.bus().and_then(|bus| power::choose(bus, p))),
        };
        // What a service was told of, it answers. The rest is done, or cannot
        // be, and what is shown may be what was hoped for.
        if told.is_none() {
            self.agenda.ask(topic);
        }
    }

    /// Looks at `topics` anew; the rest of the snapshot stays as it was.
    fn look(&mut self, topics: Topics, now: Instant) {
        if topics.only(bus::topics()) != Topics::NONE {
            self.ask_bus(topics);
        }
        let snap = &mut self.snap;
        if topics.has(Topics::SOUND) {
            snap.sinks = parse_pactl_devices(&run(&["pactl", "-f", "json", "list", "sinks"]));
            snap.sources = parse_pactl_devices(&run(&["pactl", "-f", "json", "list", "sources"]));
            (snap.sink, snap.source) = parse_pactl_defaults(&run(&["pactl", "-f", "json", "info"]));
        }
        if topics.has(Topics::FEDUP) && self.fedup.is_none_or(|t| now.duration_since(t) >= FEDUP_PERIOD) {
            let info = run(&["curl", "-sm", "3", "http://localhost:8641/v1/info"]);
            let updates = if info.is_empty() { String::new() } else { run(&["curl", "-sm", "10", "http://localhost:8641/v1/updates"]) };
            (self.fedup, snap.fedup) = (Some(now), parse_fedup(&info, &updates));
        }
    }

    fn ask_bus(&mut self, topics: Topics) {
        let wanted = self.wanted().topics.only(bus::topics());
        let (mut net, mut bt, mut profile) = Default::default();
        if let Some(bus) = self.bus() {
            // Told of changes from here on, none is missed.
            bus.hear(wanted);
            net = topics.has(Topics::NET).then(|| network::look(bus));
            bt = topics.has(Topics::BLUETOOTH).then(|| bluetooth::look(bus));
            profile = topics.has(Topics::POWER).then(|| power::look(bus));
        }
        let snap = &mut self.snap;
        if topics.has(Topics::NET) {
            let net: network::Network = net.take().unwrap_or_default();
            (snap.wifi_on, snap.nets, snap.vpns) = (net.wifi_on, net.nets, net.vpns);
        }
        if topics.has(Topics::BLUETOOTH) {
            let bt: bluetooth::Bluetooth = bt.take().unwrap_or_default();
            (snap.bt_on, snap.bt, snap.searching, snap.found) = (bt.on, bt.paired, bt.searching, bt.found);
        }
        if topics.has(Topics::POWER) {
            snap.profile = profile.take().unwrap_or_default();
        }
    }

    /// Sleeps until something is asked for or heard of, or is due.
    fn rest(&self, now: Instant) {
        let until = self.agenda.due(self.wanted(), self.heard(), now);
        // A part of a millisecond too long, or it would wake too early.
        let wait = until.map_or(-1, |due| due.saturating_duration_since(now).as_micros().div_ceil(1000).min(i32::MAX as u128) as i32);
        let on = |fd: RawFd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // (A descriptor below zero is passed over.)
        let mut fds = [on(self.bell.as_raw_fd()), on(self.bus.as_ref().map_or(-1, Bus::fd))];
        // SAFETY: `fds` is as long as said and outlives the call.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) };
    }

    fn run(mut self, done: Sender<Snapshot>, wake: OwnedFd) {
        while self.listen() {
            let now = Instant::now();
            let topics = self.agenda.take(self.wanted(), self.heard(), now);
            if topics == Topics::NONE {
                self.rest(now);
                continue;
            }
            self.look(topics, now);
            if done.send(self.snap.clone()).is_err() {
                return;
            }
            ring(&wake);
        }
    }
}

/// A pipe to wake a `poll()` with: its reading end and its writing end.
fn pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0i32; 2];
    // SAFETY: `fds` has room for the two descriptors, which are ours alone.
    unsafe {
        (libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) == 0).then(|| (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

fn ring(bell: &OwnedFd) {
    // SAFETY: writes the one byte given. A full pipe wakes as well.
    unsafe { libc::write(bell.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
}

fn drain(bell: &OwnedFd) {
    let mut sink = [0u8; 64];
    // SAFETY: reads no more than `sink` has room for.
    while unsafe { libc::read(bell.as_raw_fd(), sink.as_mut_ptr().cast(), sink.len()) } > 0 {}
}

impl SysWorker {
    pub fn spawn() -> Option<Self> {
        Self::on(None)
    }

    /// One that asks the bus at `address` instead of the system's.
    fn on(address: Option<String>) -> Option<Self> {
        let (wake, wake_w) = pipe()?;
        let (bell_r, bell) = pipe()?;
        let (tx, asked) = channel();
        let (done_tx, done) = channel();
        let wanted = Arc::new(Mutex::new(Wanted::default()));
        let worker = Worker {
            asked,
            bell: bell_r,
            wanted: wanted.clone(),
            address,
            bus: None,
            agenda: Agenda::default(),
            snap: Snapshot::default(),
            fedup: None,
            joining: None,
            pairing: None,
            turns: 0,
        };
        std::thread::spawn(move || worker.run(done_tx, wake_w));
        Some(Self { tx, bell, done, wake, wanted, attempts: Default::default() })
    }

    /// One that nobody works for, and what it is asked.
    #[cfg(test)]
    fn nowhere() -> (Self, Receiver<Msg>) {
        let (tx, asked) = channel();
        let wake = std::fs::File::open("/dev/null").unwrap().into();
        (Self { tx, bell: pipe().unwrap().1, done: channel().1, wake, wanted: Arc::default(), attempts: Default::default() }, asked)
    }

    /// The same for the tests of others: `asked` gives the next network that
    /// is to be connected to, and the password for it.
    #[cfg(test)]
    pub fn nobody() -> (Self, impl FnMut() -> Option<(u32, String, String)>) {
        let (worker, asked) = Self::nowhere();
        let next = move || {
            asked.try_iter().find_map(|msg| match msg {
                Msg::Join(attempt, ssid, password) => Some((attempt, ssid, password.as_str().to_string())),
                Msg::Act(SysAction::WifiConnect(ssid)) => Some((0, ssid, String::new())),
                Msg::Search(on) => Some((0, "search".into(), on.to_string())),
                Msg::Pair(attempt, mac) => Some((attempt, "pair".into(), mac)),
                Msg::Answer(turn, answer) => Some((turn, "answer".into(), format!("{answer:?}"))),
                Msg::StopPairing => Some((0, "stop pairing".into(), String::new())),
                Msg::Act(_) | Msg::Look(_) => None,
            })
        };
        (worker, next)
    }

    fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
        ring(&self.bell);
    }

    /// From now on this is wanted; what is new in it is looked at right away.
    pub fn want(&self, now: Wanted) {
        let was = std::mem::replace(&mut *self.wanted.lock().unwrap_or_else(|broken| broken.into_inner()), now);
        self.look(now.news(was));
        // The worker sleeps by the old pace: it is to take the new one.
        if now != was && now.news(was) == Topics::NONE {
            self.send(Msg::Look(Topics::NONE));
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
            self.send(Msg::Look(topics));
        }
    }

    pub fn act(&self, a: SysAction) {
        self.send(Msg::Act(a));
    }

    /// Connects to a network that needs a password, for the first time. How
    /// that ended a snapshot says ([`Snapshot::joined`]), by this number.
    pub fn join(&self, ssid: String, password: Secret) -> u32 {
        let attempt = self.attempt();
        self.send(Msg::Join(attempt, ssid, password));
        attempt
    }

    fn attempt(&self) -> u32 {
        self.attempts.set(self.attempts.get() + 1);
        self.attempts.get()
    }

    /// Searches for Bluetooth devices, or stops: snapshots have what is found.
    pub fn search(&self, on: bool) {
        self.send(Msg::Search(on));
    }

    /// Pairs the device of that address. What is asked for it, and how that
    /// ended, a snapshot says ([`Snapshot::asked`], [`Snapshot::paired`]), by
    /// this number.
    pub fn pair(&self, mac: String) -> u32 {
        let attempt = self.attempt();
        self.send(Msg::Pair(attempt, mac));
        attempt
    }

    /// Says something to what was asked, by its number.
    pub fn answer(&self, turn: u32, answer: Answer) {
        self.send(Msg::Answer(turn, answer));
    }

    pub fn stop_pairing(&self) {
        self.send(Msg::StopPairing);
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    /// The newest snapshot, if one arrived.
    pub fn take(&self) -> Option<Snapshot> {
        drain(&self.wake);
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
        Wanted::of(Topics::NONE, topics, false, SOUND)
    }

    #[test]
    fn the_panel_wants_all_often_widgets_what_they_show_seldom_and_nothing_nothing() {
        let timed = |w: Wanted| w.period(w.untold(Topics::NONE)).map(|p| (p.as_secs(), w.untold(Topics::NONE)));
        assert_eq!(timed(Wanted::of(SOUND, NET, true, Topics::NONE)), Some((3, SOUND | NET)));
        assert_eq!(timed(widgets(NET)), Some((15, NET)));
        assert_eq!(timed(widgets(Topics::NONE)), None);
        // Behind a game nobody glances at them, but on the other screen.
        assert_eq!(timed(Wanted::of(Topics::NONE, NET, true, Topics::NONE)), Some((60, NET)));
    }

    #[test]
    fn what_is_heard_of_is_not_looked_at_for_the_time_alone() {
        assert_eq!(widgets(SOUND).untold(NET), Topics::NONE);
        assert_eq!(widgets(SOUND | NET).untold(Topics::NONE), NET);
        // Unless nothing says when it changes.
        assert_eq!(Wanted::of(Topics::NONE, SOUND, false, Topics::NONE).untold(NET), SOUND);
        // The open panel is then left with fedup, which is asked seldom.
        let panel = Wanted::of(Topics::ALL, NET, false, SOUND);
        let left = panel.untold(bus::topics());
        assert_eq!((left, panel.period(left)), (Topics::FEDUP, Some(FEDUP_PERIOD)));
    }

    /// A worker without its thread: what it would be asked to look at.
    fn idle() -> (SysWorker, Receiver<Msg>) {
        SysWorker::nowhere()
    }

    #[test]
    fn accepts_what_can_be_a_password() {
        let wpa = Needs::Password { least: 8 };
        for good in ["12345678", &"x".repeat(63), &"0aF9".repeat(16)] {
            assert_eq!(wpa.refuses(good), None, "{good}");
        }
        assert_eq!(Needs::Password { least: 1 }.refuses(&"x".repeat(100)), None);
    }

    #[test]
    fn rejects_what_cannot_be_one() {
        let wpa = Needs::Password { least: 8 };
        assert_eq!((wpa.refuses("1234567"), wpa.refuses(&"x".repeat(64))), (Some("too short"), Some("too long")));
        assert_eq!(wpa.refuses(&"0".repeat(65)), Some("too long"));
        assert_eq!(Needs::Password { least: 1 }.refuses(""), Some("too short"));
        assert!(Needs::More.refuses("12345678").is_some());
    }

    fn looks(asked: &Receiver<Msg>) -> Topics {
        asked.try_iter().fold(Topics::NONE, |all, msg| match msg {
            Msg::Look(topics) => all | topics,
            _ => all,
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
        worker.want(Wanted::of(Topics::ALL, SOUND, false, SOUND));
        assert_eq!(looks(&asked), Topics::ALL);
    }

    #[test]
    fn rejects_looking_for_less_the_same_or_what_nothing_shows() {
        let (worker, asked) = idle();
        worker.changed(SOUND);
        worker.want(widgets(NET));
        looks(&asked);
        for now in [widgets(NET), Wanted::of(Topics::NONE, NET, true, SOUND), widgets(Topics::NONE)] {
            worker.want(now);
            worker.changed(SOUND);
            assert_eq!(looks(&asked), Topics::NONE, "{now:?}");
        }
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
