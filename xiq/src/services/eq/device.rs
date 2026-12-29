//! Has PipeWire play an output through its curve.
//!
//! The filters run in the output's own converter, where its volume is worked
//! out too: a filter of its own between programs and the output (as other
//! equalizers are) would make all sound one turn of the sound server later,
//! which a game's would be heard to be.
//!
//! PipeWire's filters forget what they heard whenever they are set anew, which
//! clicks. So each output has two chains of them, `a` and `b`: one plays; the
//! one that does not is set, given time to settle, and then faded over to.
//!
//! A curve that goes up can bring the loudest sounds over what an output can
//! play, which would cut them off, hoarsely. What comes after the chains turns
//! those moments down instead (`HOLD`), and nothing else.
//!
//! One thread does it, which is only there once something is to be played
//! through a curve, and only connected while something is. It takes the latest
//! that is wished whenever it is through with a fade: a curve that is pulled at
//! is followed as fast as it can be heard. What an output plays stays when xiq
//! ends or starts anew.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pipewire::message;
use pipewire::outputs::{News, Outputs, Setting};

use super::{curve, quieter, Bands, BANDS, FLAT};

/// Bands by the name of the output that is to play them; those that are not in
/// here play as they always did.
pub type Wishes = BTreeMap<String, Bands>;

/// One of the places for filters in a converter. The first ones are what users
/// set in PipeWire's own configuration.
const SLOT: &str = "audioconvert.filter-graph.5";
const CHAINS: [char; 2] = ['a', 'b'];
/// A fade: the least and the most steps, how much of the sound each may change
/// (more is heard as a tick), and the time it is heard. What is set is heard
/// from the sound server's next turn on, mostly 21 ms at the longest.
const STEPS: (u32, u32) = (6, 24);
const CHANGES: f32 = 0.025;
const STEP: Duration = Duration::from_millis(22);
/// The least and the most a chain is given to settle.
const SETTLE: (f32, f32) = (0.030, 0.100);
/// The connection stays that long after the last that is set: the server reads
/// nothing any more from one that is closed.
const LINGERS: Duration = Duration::from_secs(1);
/// From one try to reach the server to the next, at first and at last.
const AGAIN: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(30));

/// After the chains: how loud it is of late, and that much turned down where it
/// is more than an output can play. The mean of the eighth power is all but
/// that of the peaks alone. It goes up at once with them, and takes about a
/// tenth of a second to forget. (Nothing below a quarter is told apart: that
/// would only be work, and numbers so small that processors take long for
/// them.)
const HOLD: &str = "{ type = builtin name = abs label = abs } \
{ type = builtin name = near label = clamp control = { Min = 0.25 Max = 8.0 } } \
{ type = builtin name = p2 label = mult } { type = builtin name = p4 label = mult } { type = builtin name = p8 label = mult } \
{ type = builtin name = late label = bq_lowpass control = { Freq = 10.0 Q = 0.5 } } \
{ type = builtin name = r2 label = sqrt } { type = builtin name = r4 label = sqrt } { type = builtin name = r8 label = sqrt } \
{ type = builtin name = loud label = linear control = { Mult = 1.175 Add = 0.0 } } \
{ type = builtin name = over label = clamp control = { Min = 1.0 Max = 16.0 } } \
{ type = builtin name = down label = recip } { type = builtin name = out label = mult }";
/// What each of those hears.
const HOLDS: [(&str, &str); 17] = [
    ("mix:Out", "abs:In"),
    ("abs:Out", "near:In"),
    ("near:Out", "p2:In 1"),
    ("near:Out", "p2:In 2"),
    ("p2:Out", "p4:In 1"),
    ("p2:Out", "p4:In 2"),
    ("p4:Out", "p8:In 1"),
    ("p4:Out", "p8:In 2"),
    ("p8:Out", "late:In"),
    ("late:Out", "r2:In"),
    ("r2:Out", "r4:In"),
    ("r4:Out", "r8:In"),
    ("r8:Out", "loud:In"),
    ("loud:Out", "over:In"),
    ("over:Out", "down:In"),
    ("down:Out", "out:In 1"),
    ("mix:Out", "out:In 2"),
];

/// What a chain is played at, for music to be as loud as without it.
fn level(bands: &Bands) -> f32 {
    10f32.powf(-quieter(bands) / 20.0)
}

/// How many steps it takes from one to the other: the further they are apart.
fn steps(from: &Bands, to: &Bands) -> u32 {
    let played = |bands: &Bands| {
        let quieter = quieter(bands);
        curve(bands, 48).into_iter().map(move |db| 10f32.powf((db - quieter) / 20.0))
    };
    let most = played(from).zip(played(to)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    ((most / CHANGES).ceil() as u32).clamp(STEPS.0, STEPS.1)
}

/// How long filters that were set anew take to sound as they should: low and
/// narrow ones take long.
fn settle(bands: &Bands) -> Duration {
    let rings = |b: &super::Band| b.q * 10f32.powf(b.db.abs() / 40.0) / (std::f32::consts::PI * b.hz);
    let longest = bands.iter().map(rings).fold(0.0, f32::max);
    Duration::from_secs_f32((4.6 * longest).clamp(SETTLE.0, SETTLE.1))
}

/// The two chains of an output.
#[derive(Debug)]
struct Chains {
    bands: [Bands; 2],
    /// The one that is heard.
    live: usize,
    /// While the other is faded over to.
    fade: Option<Fade>,
}

#[derive(Clone, Copy, Debug)]
struct Fade {
    done: u32,
    steps: u32,
    /// When the next is.
    due: Instant,
}

impl Chains {
    fn new(bands: Bands) -> Self {
        Self { bands: [bands, FLAT], live: 0, fade: None }
    }

    /// All of it, as PipeWire reads it.
    fn graph(&self) -> String {
        let mut nodes = "{ type = builtin name = in label = copy }".to_string();
        let mut links = String::new();
        for (c, (chain, bands)) in CHAINS.into_iter().zip(&self.bands).enumerate() {
            let mut from = "in".to_string();
            for (i, b) in bands.iter().enumerate() {
                let label = match i {
                    0 => "bq_lowshelf",
                    i if i == BANDS - 1 => "bq_highshelf",
                    _ => "bq_peaking",
                };
                let _ = write!(nodes, " {{ type = builtin name = {chain}{i} label = {label} control = {{ Freq = {:.2} Q = {:.4} Gain = {:.3} }} }}", b.hz, b.q, b.db);
                let _ = write!(links, "{{ output = \"{from}:Out\" input = \"{chain}{i}:In\" }} ");
                from = format!("{chain}{i}");
            }
            let _ = write!(links, "{{ output = \"{from}:Out\" input = \"mix:In {}\" }} ", c + 1);
        }
        let [one, other] = self.levels(0.0);
        let _ = write!(nodes, " {{ type = builtin name = mix label = mixer control = {{ \"Gain 1\" = {one:.5} \"Gain 2\" = {other:.5} }} }}");
        for (from, to) in HOLDS {
            let _ = write!(links, "{{ output = \"{from}\" input = \"{to}\" }} ");
        }
        format!("{{ nodes = [ {nodes} {HOLD} ] links = [ {links}] inputs = [ \"in:In\" ] outputs = [ \"out:Out\" ] }}")
    }

    /// How loud each is, that much of the way over to the other.
    fn levels(&self, over: f32) -> [f32; 2] {
        let mut levels = [0.0; 2];
        levels[self.live] = level(&self.bands[self.live]) * (1.0 - over);
        levels[1 - self.live] = level(&self.bands[1 - self.live]) * over;
        levels
    }

    /// Plays `wish` before long: what is to be set now for that, if anything.
    fn step(&mut self, wish: &Bands, now: Instant) -> Vec<(String, f32)> {
        let other = 1 - self.live;
        match self.fade {
            None if self.bands[self.live] == *wish => Vec::new(),
            None => {
                self.bands[other] = *wish;
                self.fade = Some(Fade { done: 0, steps: steps(&self.bands[self.live], wish), due: now + settle(wish) });
                let of = |i: usize, b: &super::Band| [("Freq", b.hz), ("Q", b.q), ("Gain", b.db)].map(|(what, v)| (format!("{}{i}:{what}", CHAINS[other]), v));
                wish.iter().enumerate().flat_map(|(i, b)| of(i, b)).collect()
            }
            Some(Fade { due, .. }) if due > now => Vec::new(),
            Some(Fade { done, steps, .. }) => {
                let [one, two] = self.levels((done + 1) as f32 / steps as f32);
                let mut set = vec![("mix:Gain 1".into(), one), ("mix:Gain 2".into(), two)];
                if done + 1 == steps {
                    (self.live, self.fade) = (other, None);
                    // What was wished for meanwhile.
                    set.extend(self.step(wish, now));
                } else {
                    self.fade = Some(Fade { done: done + 1, steps, due: now + STEP });
                }
                set
            }
        }
    }

    /// Whether it plays that, and nothing else is on its way.
    fn rests_at(&self, bands: &Bands) -> bool {
        self.fade.is_none() && self.bands[self.live] == *bands
    }
}

/// What the outputs that are there play, and what is to be set for them to
/// play what is wished. Knows nothing of the connection.
#[derive(Debug, Default)]
struct Desk {
    wishes: Wishes,
    /// Those that were wished for while xiq ran: they are faded in. The others
    /// played that before xiq started, or are only now there.
    anew: BTreeSet<String>,
    /// By the outputs' keys.
    there: BTreeMap<u32, (String, Option<Chains>)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Set {
    /// Everything; empty for nothing any more.
    Graph(String),
    Controls(Vec<(String, f32)>),
}

impl Desk {
    fn wish(&mut self, wishes: Wishes) {
        let new = wishes.keys().filter(|name| !self.wishes.contains_key(*name)).cloned();
        self.anew.extend(new);
        self.anew.retain(|name| wishes.contains_key(name));
        self.wishes = wishes;
    }

    fn outputs<'a>(&mut self, there: impl Iterator<Item = (u32, &'a str)>) {
        let mut was = std::mem::take(&mut self.there);
        self.there = there.map(|(key, name)| (key, was.remove(&key).unwrap_or_else(|| (name.to_owned(), None)))).collect();
    }

    /// What is to be set now, by the outputs' keys.
    fn step(&mut self, now: Instant) -> Vec<(u32, Set)> {
        let mut sets = Vec::new();
        for (&key, (name, chains)) in &mut self.there {
            let wish = self.wishes.get(name);
            if let (None, Some(wish)) = (&chains, wish) {
                let new = Chains::new(if self.anew.remove(name) { FLAT } else { *wish });
                sets.push((key, Set::Graph(new.graph())));
                *chains = Some(new);
            }
            let Some(c) = chains else { continue };
            let controls = c.step(wish.unwrap_or(&FLAT), now);
            if !controls.is_empty() {
                sets.push((key, Set::Controls(controls)));
            }
            if wish.is_none() && c.rests_at(&FLAT) {
                sets.push((key, Set::Graph(String::new())));
                *chains = None;
            }
        }
        sets
    }

    /// When there is more to be set.
    fn due(&self) -> Option<Instant> {
        self.there.values().filter_map(|(_, c)| c.as_ref()?.fade).map(|fade| fade.due).min()
    }

    /// Whether there is anything to do, now or when an output comes.
    fn busy(&self) -> bool {
        !self.wishes.is_empty() || self.there.values().any(|(_, c)| c.is_some())
    }
}

/// The connection to the sound server.
struct Link {
    socket: UnixStream,
    outputs: Outputs,
    unread: Vec<u8>,
}

/// Where the sound server listens: in the runtime directory, unless it is told
/// otherwise.
fn server() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let name = set("PIPEWIRE_REMOTE").unwrap_or_else(|| "pipewire-0".into());
    // (An absolute one stays as it is.)
    Some(set("PIPEWIRE_RUNTIME_DIR").or_else(|| set("XDG_RUNTIME_DIR"))?.join(name))
}

impl Link {
    fn new() -> io::Result<Self> {
        let path = server().ok_or_else(|| io::Error::other("no runtime directory to look for it in"))?;
        let socket = UnixStream::connect(path)?;
        socket.set_write_timeout(Some(AGAIN.0))?;
        let mut out = Vec::new();
        let outputs = Outputs::new("xiq", &mut out);
        let mut link = Self { socket, outputs, unread: Vec::new() };
        link.socket.write_all(&out)?;
        Ok(link)
    }

    /// Reads what has arrived; whether outputs came or went.
    fn read(&mut self) -> io::Result<bool> {
        let mut room = [0; 16 * 1024];
        match self.socket.read(&mut room)? {
            0 => return Err(io::Error::other("it hung up")),
            count => self.unread.extend_from_slice(&room[..count]),
        }
        let (mut out, mut at, mut changed) = (Vec::new(), 0, false);
        while let Some(length) = message::length(&self.unread[at..]).map_err(io::Error::other)? {
            let Some(bytes) = self.unread.get(at..at + length) else { break };
            let message = message::parse(bytes).map_err(io::Error::other)?;
            match self.outputs.hear(message, &mut out).map_err(io::Error::other)? {
                News::Nothing => {}
                News::Changed => changed = true,
                News::Refused(why) => eprintln!("xiq: equalizer: {why}"),
                News::Failed(why) => return Err(io::Error::other(why)),
            }
            at += length;
        }
        self.unread.drain(..at);
        self.socket.write_all(&out)?;
        Ok(changed)
    }

    fn set(&mut self, sets: &[(u32, Set)]) -> io::Result<()> {
        let mut out = Vec::new();
        for (key, set) in sets {
            let settings: Vec<_> = match set {
                Set::Graph(graph) => vec![(SLOT, Setting::Text(graph))],
                Set::Controls(all) => all.iter().map(|(name, v)| (name.as_str(), Setting::Number(*v))).collect(),
            };
            self.outputs.set(*key, &settings, &mut out);
        }
        self.socket.write_all(&out)
    }
}

pub struct Worker {
    wishes: Arc<Mutex<Wishes>>,
    /// A byte wakes the thread; it ends once this is closed.
    wake: UnixStream,
}

impl Worker {
    /// `wishes` are taken to be played already. `None` if there can be no
    /// thread.
    pub fn start(wishes: Wishes) -> Option<Self> {
        let (wake, woken) = UnixStream::pair().ok()?;
        wake.set_nonblocking(true).ok()?;
        let shared = Arc::new(Mutex::new(wishes.clone()));
        let theirs = shared.clone();
        let desk = Desk { wishes, ..Default::default() };
        std::thread::Builder::new().name("equalizer".into()).spawn(move || run(desk, &theirs, woken)).ok()?;
        Some(Self { wishes: shared, wake })
    }

    pub fn wish(&self, wishes: Wishes) {
        *self.wishes.lock().unwrap_or_else(|e| e.into_inner()) = wishes;
        // (Full only if it was woken often already.)
        let _ = (&self.wake).write(&[1]);
    }
}

fn run(mut desk: Desk, wishes: &Mutex<Wishes>, mut woken: UnixStream) {
    let mut link: Option<Link> = None;
    let (mut again, mut wait) = (Instant::now(), AGAIN.0);
    let mut ends: Option<Instant> = None;
    loop {
        if desk.busy() || link.is_none() {
            ends = None;
        } else if *ends.get_or_insert_with(|| Instant::now() + LINGERS) <= Instant::now() {
            link = None;
            desk.there.clear();
        }
        if desk.busy() && link.is_none() && again <= Instant::now() {
            match Link::new() {
                Ok(new) => (link, wait) = (Some(new), AGAIN.0),
                Err(_) => {
                    again = Instant::now() + wait;
                    wait = (wait * 2).min(AGAIN.1);
                }
            }
        }
        let next = if link.is_some() { desk.due().or(ends) } else { desk.busy().then_some(again) };
        let (told, arrived) = wait_for(&woken, link.as_ref().map(|l| &l.socket), next);
        if told {
            match woken.read(&mut [0; 64]) {
                Ok(0) | Err(_) => return,
                Ok(_) => desk.wish(wishes.lock().unwrap_or_else(|e| e.into_inner()).clone()),
            }
        }
        let Some(l) = link.as_mut() else { continue };
        if let Err(e) = turn(&mut desk, l, arrived) {
            eprintln!("xiq: equalizer: the sound server: {e}");
            // A new one knows nothing of what the last played.
            link = None;
            desk.there.clear();
            again = Instant::now() + AGAIN.0;
        }
    }
}

fn turn(desk: &mut Desk, link: &mut Link, arrived: bool) -> io::Result<()> {
    if arrived && link.read()? {
        desk.outputs(link.outputs.there());
    }
    link.set(&desk.step(Instant::now()))
}

/// Waits for either, or until then: which of them has something.
fn wait_for(woken: &UnixStream, server: Option<&UnixStream>, until: Option<Instant>) -> (bool, bool) {
    let watch = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // (One that is negative is passed over.)
    let mut fds = [watch(woken.as_raw_fd()), watch(server.map_or(-1, |s| s.as_raw_fd()))];
    let left = until.map(|at| at.saturating_duration_since(Instant::now()));
    // (Rounded up: a millisecond too early it would only wait again.)
    let ms = left.map_or(-1, |left| left.as_micros().div_ceil(1000).min(60_000) as i32);
    // SAFETY: both are open as long as this waits.
    let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) } > 0;
    (ready && fds[0].revents != 0, ready && fds[1].revents != 0)
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;
