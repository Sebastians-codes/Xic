//! The machine as a body: how hard it works, who makes it work, and how it has been.
//!
//! Every share here is of the whole CPU, all threads together, and all of them are smoothed the
//! same way. So the programs' shares sum up to the machine's at any moment, and with a rate that
//! is a straight line of it their beats do too.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use crate::flows::Moved;
use crate::game::Play;
use crate::heart::Drive;
use crate::read::vitals::{Battery, Doing, Flow};
use crate::read::{Glance, Held, Memory, Proc, Sample, Ticks};

/// Beats a minute with nothing to do, and with every thread busy.
pub const REST: f32 = 50.0;
pub const MOST: f32 = 180.0;
/// Seconds of the past that are kept.
pub const HISTORY: usize = 600;
/// Seconds from one look at the machine to the next, for somebody who watches, and so from one
/// value of a trend to the next.
pub const LOOK: f64 = 0.5;
const A_SECOND: usize = (1.0 / LOOK) as usize;
/// How many values a trend has: a minute of them.
pub const TREND: usize = 60 * A_SECOND;
/// Seconds it takes the rate to follow most of the way.
const FOLLOW: f32 = 1.3;
/// A program that adds this many beats within a second has jumped.
const JUMP: f32 = 6.0;
/// Processes of a program whose shares are told: as many as a hill shows.
const BUSY: usize = 9;
/// What the kernel's own threads are shown as, and the time no process there now accounts for:
/// nearly all of it went to some that began and ended between two looks.
pub const KERNEL: &str = "kernel";
pub const UNKNOWN: &str = "short-lived";

/// Beats a minute at a share of the CPU.
pub fn rate(share: f32) -> f32 {
    REST + beats(share)
}

/// The beats a share of the CPU adds.
pub fn beats(share: f32) -> f32 {
    share * (MOST - REST)
}

/// How hard it works, in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Zone {
    Resting,
    Easy,
    Working,
    Hard,
    AllOut,
}

impl Zone {
    pub const ALL: [Zone; 5] = [Zone::Resting, Zone::Easy, Zone::Working, Zone::Hard, Zone::AllOut];

    pub fn of(rate: f32) -> Self {
        Self::ALL.into_iter().rfind(|zone| rate >= zone.from()).unwrap_or(Self::Resting)
    }

    /// The rate it begins at.
    pub fn from(self) -> f32 {
        match self {
            Self::Resting => REST,
            Self::Easy => 70.0,
            Self::Working => 95.0,
            Self::Hard => 130.0,
            Self::AllOut => 160.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Resting => "resting",
            Self::Easy => "easy",
            Self::Working => "working",
            Self::Hard => "hard",
            Self::AllOut => "all out",
        }
    }
}

/// One process of a program.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub pid: i32,
    pub started: u64,
    pub mine: bool,
    pub share: f32,
    pub held: Held,
    pub threads: u32,
    pub paused: bool,
    /// What pulse lets it have of the processor at most, in hundredths of a thread.
    pub limit: Option<u32>,
}

/// A program: every process of one name.
#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    pub name: Arc<str>,
    pub share: f32,
    pub held: Held,
    /// Nothing where nobody looked for it.
    pub traffic: Option<Traffic>,
    /// How many processes it is, and the shares of the busiest, the most first.
    pub count: usize,
    pub busy: Vec<f32>,
    /// The busiest first. What was in the past has none that one could name.
    pub parts: Vec<Part>,
    /// The beats it added, a value each look, the newest last.
    pub trend: VecDeque<f32>,
    /// It adds much more than a second ago.
    pub jumped: bool,
}

impl Load {
    fn new(name: Arc<str>) -> Self {
        Self {
            name,
            share: 0.0,
            held: Held::default(),
            traffic: None,
            count: 0,
            busy: Vec::new(),
            parts: Vec::new(),
            trend: VecDeque::new(),
            jumped: false,
        }
    }

    pub fn beats(&self) -> f32 {
        beats(self.share)
    }

    /// Whether all of it that may be is stopped where it was.
    pub fn is_paused(&self) -> bool {
        let mut mine = self.parts.iter().filter(|part| part.mine).peekable();
        mine.peek().is_some() && mine.all(|part| part.paused)
    }

    /// What pulse lets it have at most, in hundredths of a thread.
    pub fn limit(&self) -> Option<u32> {
        self.parts.iter().filter_map(|part| part.limit).min()
    }

    /// Whether it can be ended at all: the kernel can't, and what is gone is gone.
    pub fn is_program(&self) -> bool {
        !self.parts.is_empty() && &*self.name != KERNEL
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cause {
    pub name: Arc<str>,
    pub beats: f32,
}

/// One second of the past.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    /// By the clock on the wall, in seconds since 1970.
    pub at: f64,
    pub rate: f32,
    /// How busy the busiest thread was, and the share of the time something waited.
    pub tall: f32,
    pub uneven: f32,
    /// What raised it most, the most first.
    pub causes: Vec<Cause>,
    /// The games that were played, each with its longest stutter then, in seconds, 0 if it had
    /// none.
    pub games: Vec<(Arc<str>, f32)>,
}

/// Notes how long a game stuttered among those that were played, if it is the longest so far.
pub fn worst(games: &mut Vec<(Arc<str>, f32)>, name: &Arc<str>, wait: f32) {
    match games.iter_mut().find(|(known, _)| known == name) {
        Some((_, longest)) => *longest = longest.max(wait),
        None => games.push((name.clone(), wait)),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Beats,
    Memory,
    Name,
}

impl Order {
    pub fn next(self) -> Self {
        match self {
            Self::Beats => Self::Memory,
            Self::Memory => Self::Name,
            Self::Name => Self::Beats,
        }
    }
}

/// The share of the time that something waited, 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Waiting {
    pub cpu: f32,
    pub memory: f32,
    pub disk: f32,
}

impl Waiting {
    /// The worst of them, and what for.
    pub fn worst(self) -> (f32, &'static str) {
        let all = [(self.disk, "the disk"), (self.memory, "memory"), (self.cpu, "a free thread")];
        all.into_iter().fold((0.0, ""), |worst, of| if of.0 > worst.0 { of } else { worst })
    }
}

/// One vital sign: what it is now, and what it was at each of the last looks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sign<T> {
    pub now: T,
    /// The newest last.
    pub trend: VecDeque<f32>,
}

impl<T> Sign<T> {
    fn set(&mut self, now: T, height: f32) {
        self.now = now;
        self.trend.push_back(height);
        if self.trend.len() > TREND {
            self.trend.pop_front();
        }
    }
}

/// Bytes a second, one way and the other.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pace {
    pub into: f32,
    pub out: f32,
}

/// A graphics card. `now` is `None` while it sleeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub maker: &'static str,
    pub sign: Sign<Option<Doing>>,
}

/// All but the pulse. What is a share goes from 0 to 1, a pace is in bytes a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signs {
    /// The share of the processor in use, and its temperature in degrees.
    pub cpu: Sign<f32>,
    pub heat: Option<f32>,
    pub memory: Sign<f32>,
    pub network: Sign<Pace>,
    pub disk: Sign<Pace>,
    pub cards: Vec<Card>,
    pub battery: Option<Battery>,
}

impl Signs {
    fn take(&mut self, last: &Sample, now: &Sample, seconds: f32, ease: f32) {
        let pace = |was: Pace, before: Flow, now: Flow| {
            // a card that was taken out takes its count with it
            let of = |was: f32, before: u64, now: u64| {
                let pace = was + (now.saturating_sub(before) as f32 / seconds - was) * ease;
                // it would else fall for ever and never be nothing
                if pace < 50.0 { 0.0 } else { pace }
            };
            Pace {
                into: of(was.into, before.into, now.into),
                out: of(was.out, before.out, now.out),
            }
        };
        let (before, vitals) = (&last.vitals, &now.vitals);
        let network = pace(self.network.now, before.network, vitals.network);
        self.network.set(network, network.into + network.out);
        let disk = pace(self.disk.now, before.disk, vitals.disk);
        self.disk.set(disk, disk.into + disk.out);
        self.memory.set(now.memory.part(), now.memory.part());

        let mut known = std::mem::take(&mut self.cards);
        self.cards = vitals
            .cards
            .iter()
            .map(|card| {
                // of two by one maker the first seen is the first again
                let known_at = known.iter().position(|known| known.maker == card.maker);
                let sign = known_at.map_or_else(Sign::default, |at| known.remove(at).sign);
                let mut card = Card { maker: card.maker, sign: Sign { now: card.doing, ..sign } };
                let busy = card.sign.now.and_then(|doing| doing.busy).unwrap_or(0);
                card.sign.set(card.sign.now, f32::from(busy) / 100.0);
                card
            })
            .collect();
        self.heat = vitals.heat.map(|heat| heat as f32 / 1000.0);
        self.battery = vitals.battery;
    }
}

/// What a program or one process reads and writes, receives and sends.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Traffic {
    /// Nothing where only the system may know.
    pub disk: Option<Pace>,
    pub links: Pace,
}

/// What it did at a look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Did {
    pub beats: f32,
    pub held: f32,
    /// Nothing where nobody looked for it.
    pub traffic: Option<Traffic>,
}

/// What one did at some moments, by the clock on the wall. Where nobody recorded there is nothing.
pub type Trace = Vec<(f64, Option<Did>)>;

/// What it did in each look of the last minute, the newest last.
pub type Past = VecDeque<Did>;

impl Traffic {
    /// Between two looks that were so many seconds apart.
    fn of(before: Moved, now: Moved, seconds: f32) -> Self {
        let pace = |before: Flow, now: Flow| Pace {
            into: now.into.saturating_sub(before.into) as f32 / seconds,
            out: now.out.saturating_sub(before.out) as f32 / seconds,
        };
        Self {
            disk: now.disk.map(|now| pace(before.disk.unwrap_or_default(), now)),
            links: pace(before.links, now.links),
        }
    }

    fn and(self, other: Self) -> Self {
        let both = |a: Pace, b: Pace| Pace { into: a.into + b.into, out: a.out + b.out };
        let disks = self.disk.zip(other.disk).map(|(a, b)| both(a, b));
        Self { disk: disks.or(self.disk).or(other.disk), links: both(self.links, other.links) }
    }
}

fn note(past: &mut Past, did: Did) {
    past.push_back(did);
    if past.len() > TREND {
        past.pop_front();
    }
}

#[derive(Default)]
pub struct Body {
    last: Option<Sample>,
    shares: HashMap<(i32, u64), f32>,
    /// What the programs did, and each of their processes.
    pasts: HashMap<Arc<str>, Past>,
    own: HashMap<(i32, u64), Past>,
    pub share: f32,
    /// How busy each thread of the CPU is, 0 to 1.
    pub threads: Vec<f32>,
    pub waiting: Waiting,
    pub memory: Memory,
    pub signs: Signs,
    /// The games that are played.
    pub games: Vec<Play>,
    /// In the order they are shown.
    pub loads: Vec<Load>,
    pub history: VecDeque<Moment>,
    /// What the history follows, and how far it has: it is told more often than the rest.
    glanced: Option<(Duration, Ticks)>,
    line: f32,
    order: Order,
    /// It takes what it is given as it is, and follows nothing.
    exact: bool,
}

impl Body {
    /// One for a record: it shows no figure on its way to another.
    pub fn exact() -> Self {
        Self { exact: true, ..Self::default() }
    }

    pub fn rate(&self) -> f32 {
        rate(self.share)
    }

    pub fn zone(&self) -> Zone {
        Zone::of(self.rate())
    }

    pub fn order(&self) -> Order {
        self.order
    }

    pub fn set_order(&mut self, order: Order) {
        self.order = order;
        self.sort();
    }

    /// How busy the busiest thread is.
    fn tall(&self) -> f32 {
        self.threads.iter().copied().fold(0.0, f32::max)
    }

    /// How the heart is to beat.
    pub fn drive(&self) -> Drive {
        let tall = self.tall();
        // a wait of one part in a hundred can be felt, and of a quarter is plain to see
        Drive { rate: self.rate(), tall, uneven: self.waiting.worst().0.sqrt() }
    }

    /// What raises the rate most, the most first, down to `least` beats.
    pub fn causes(&self, most: usize, least: f32) -> Vec<Cause> {
        let all = self.loads.iter().filter(|load| load.beats() >= least && &*load.name != UNKNOWN);
        let mut all: Vec<_> =
            all.map(|load| Cause { name: load.name.clone(), beats: load.beats() }).collect();
        all.sort_by(|a, b| b.beats.total_cmp(&a.beats));
        all.truncate(most);
        all
    }

    /// Takes in what was read now.
    pub fn take(&mut self, sample: Sample) {
        self.memory = sample.memory;
        let games = std::mem::take(&mut self.games);
        self.games = Play::follow_all(games, sample.games.clone(), sample.wall);
        let Some(last) = self.last.take() else {
            self.threads = vec![0.0; sample.threads.len()];
            self.group(&sample.procs, 1.0, |_| (0.0, None), 0.0);
            self.sort();
            // what anybody does is not known before there are two looks
            (self.pasts, self.own) = Default::default();
            self.loads.iter_mut().for_each(|load| load.trend.clear());
            self.glanced = Some((sample.at, sample.all));
            self.last = Some(sample);
            return;
        };
        let seconds = sample.at.saturating_sub(last.at).as_secs_f32();
        let ticks = sample.all.total.saturating_sub(last.all.total);
        if ticks == 0 || seconds <= 0.0 {
            self.last = Some(last);
            return;
        }
        // the first figures are taken as they are: there is nothing to follow from
        let first = self.history.is_empty() || self.exact;
        let ease = if first { 1.0 } else { 1.0 - (-seconds / FOLLOW).exp() };
        let follow = |was: f32, now: f32| was + (now - was) * ease;

        let busy = sample.all.share_since(last.all);
        self.share = follow(self.share, busy);
        self.signs.cpu.set(self.share, self.share);
        self.signs.take(&last, &sample, seconds, ease);
        self.threads.resize(sample.threads.len(), 0.0);
        for (at, share) in self.threads.iter_mut().enumerate() {
            let before = last.threads.get(at).copied().unwrap_or_default();
            *share = follow(*share, sample.threads[at].share_since(before));
        }
        let waited = |now: u64, before: u64| {
            (now.saturating_sub(before) as f32 / 1e6 / seconds).clamp(0.0, 1.0)
        };
        let (now, before) = (sample.waits, last.waits);
        self.waiting = Waiting {
            cpu: follow(self.waiting.cpu, waited(now.cpu, before.cpu)),
            memory: follow(self.waiting.memory, waited(now.memory, before.memory)),
            disk: follow(self.waiting.disk, waited(now.disk, before.disk)),
        };

        let before: HashMap<_, _> =
            last.procs.iter().map(|p| ((p.pid, p.started), (p.ticks, p.moved))).collect();
        let spent = |proc: &Proc| {
            // one that was not there before began since
            let before = before.get(&(proc.pid, proc.started)).copied().unwrap_or_default();
            let share = proc.ticks.saturating_sub(before.0) as f32 / ticks as f32;
            let moved =
                proc.moved.map(|now| Traffic::of(before.1.unwrap_or_default(), now, seconds));
            (share, moved)
        };
        self.group(&sample.procs, ease, spent, self.share);
        self.settle();
        self.glance(Glance { at: sample.at, wall: sample.wall, all: sample.all });
        self.mark(last.wall);
        self.last = Some(sample);
    }

    /// What a program did in the last minute, or one process of it.
    pub fn past(&self, name: &str, pid: Option<i32>) -> Option<&Past> {
        let Some(pid) = pid else { return self.pasts.get(name) };
        let load = self.loads.iter().find(|load| &*load.name == name)?;
        let part = load.parts.iter().find(|part| part.pid == pid)?;
        self.own.get(&(pid, part.started))
    }

    /// Sums the processes up by name. What is left of `whole` is nobody's.
    fn group(
        &mut self,
        procs: &[Proc],
        ease: f32,
        spent: impl Fn(&Proc) -> (f32, Option<Traffic>),
        whole: f32,
    ) {
        let mut shares = HashMap::with_capacity(procs.len());
        let mut at: HashMap<Arc<str>, usize> = HashMap::with_capacity(self.loads.len());
        for (index, load) in self.loads.iter_mut().enumerate() {
            at.insert(load.name.clone(), index);
            (load.share, load.held, load.traffic) = (0.0, Held::default(), None);
            load.parts.clear();
        }
        let kernel: Arc<str> = KERNEL.into();
        let mut own = std::mem::take(&mut self.own);
        for proc in procs {
            let id = (proc.pid, proc.started);
            let was = self.shares.get(&id).copied().unwrap_or(0.0);
            let (now, traffic) = spent(proc);
            let share = was + (now - was) * ease;
            shares.insert(id, share);
            let name = if proc.pid == 2 || proc.parent == 2 { &kernel } else { &proc.name };
            let index = *at.entry(name.clone()).or_insert_with(|| {
                self.loads.push(Load::new(name.clone()));
                self.loads.len() - 1
            });
            let load = &mut self.loads[index];
            load.share += share;
            load.held += proc.held;
            load.traffic = match (load.traffic, traffic) {
                (Some(a), Some(b)) => Some(a.and(b)),
                (a, b) => a.or(b),
            };
            // the kernel's threads hold nothing, and are many
            if !self.exact && proc.held.all() > 0 {
                let mut past = own.remove(&id).unwrap_or_default();
                let did = Did { beats: beats(share), held: proc.held.all() as f32, traffic };
                note(&mut past, did);
                self.own.insert(id, past);
            }
            load.parts.push(Part {
                pid: proc.pid,
                started: proc.started,
                mine: proc.mine,
                share,
                held: proc.held,
                threads: proc.threads,
                paused: proc.paused,
                limit: proc.limit,
            });
        }
        self.shares = shares;
        let told: f32 = self.loads.iter().map(|load| load.share).sum();
        let left = (whole - told).max(0.0);
        if beats(left) >= 0.5 {
            let index = at.get(UNKNOWN).copied().unwrap_or_else(|| {
                self.loads.push(Load::new(UNKNOWN.into()));
                self.loads.len() - 1
            });
            self.loads[index].share = left;
        }
        self.loads.retain(|load| !load.parts.is_empty() || load.share > 0.0);
        if !self.exact {
            let mut pasts = std::mem::take(&mut self.pasts);
            for Load { name, share, held, traffic, .. } in &self.loads {
                let mut past = pasts.remove(name).unwrap_or_default();
                let (beats, held) = (beats(*share), held.all() as f32);
                note(&mut past, Did { beats, held, traffic: *traffic });
                self.pasts.insert(name.clone(), past);
            }
        }
        for load in &mut self.loads {
            load.parts
                .sort_by(|a, b| b.share.total_cmp(&a.share).then(b.held.all().cmp(&a.held.all())));
            load.count = load.parts.len();
            let busy = load.parts.iter().map(|part| part.share).filter(|share| *share > 0.0002);
            load.busy = busy.take(BUSY).collect();
            let beats = load.beats();
            let before = load.trend.iter().nth_back(A_SECOND - 1).or(load.trend.front());
            load.jumped = before.is_some_and(|was| beats - was >= JUMP);
            load.trend.push_back(beats);
            if load.trend.len() > TREND {
                load.trend.pop_front();
            }
        }
    }

    fn sort(&mut self) {
        match self.order {
            Order::Beats => self.loads.sort_by(|a, b| {
                b.share.total_cmp(&a.share).then_with(|| b.held.all().cmp(&a.held.all()))
            }),
            Order::Memory => self.loads.sort_by_key(|load| std::cmp::Reverse(load.held.all())),
            Order::Name => self.loads.sort_by_key(|load| load.name.to_lowercase()),
        }
    }

    /// Puts in order what has clearly passed its neighbour, and leaves the rest where it is: a
    /// list whose rows change places all the time can't be read.
    fn settle(&mut self) {
        let passes = |a: &Load, b: &Load| match self.order {
            Order::Beats => a.share > b.share * 1.15 + 0.002,
            Order::Memory => a.held.all() as f64 > b.held.all() as f64 * 1.02 + 1e6,
            Order::Name => a.name.to_lowercase() < b.name.to_lowercase(),
        };
        for at in 1..self.loads.len() {
            let mut at = at;
            while at > 0 && passes(&self.loads[at], &self.loads[at - 1]) {
                self.loads.swap(at, at - 1);
                at -= 1;
            }
        }
    }

    /// Goes on with the history, which wants more points than the looks give it.
    pub fn glance(&mut self, now: Glance) {
        let Some((at, all)) = self.glanced else { return };
        let seconds = now.at.saturating_sub(at).as_secs_f32();
        if seconds <= 0.0 || now.all.total <= all.total {
            return;
        }
        self.glanced = Some((now.at, now.all));
        let first = self.history.is_empty() || self.exact;
        let ease = if first { 1.0 } else { 1.0 - (-seconds / FOLLOW).exp() };
        self.line += (now.all.share_since(all) - self.line) * ease;
        let (tall, uneven) = (self.tall(), self.waiting.worst().0);
        let causes = self.causes(3, 1.0);
        // where somebody set the clock back it begins again
        let kept = now.wall - HISTORY as f64..now.wall;
        self.history.retain(|moment| moment.at > kept.start && moment.at < kept.end);
        let played = self.games.iter().filter(|play| !play.away);
        self.history.push_back(Moment {
            at: now.wall,
            rate: rate(self.line),
            tall,
            uneven,
            causes,
            games: played.map(|play| (play.name.clone(), 0.0)).collect(),
        });
    }

    /// Notes the stutters since a time in the history: one hears of them a little later.
    fn mark(&mut self, since: f64) {
        for play in &self.games {
            for (at, wait) in play.stutters(since) {
                let then = self.history.partition_point(|moment| moment.at < at);
                let then = then.min(self.history.len().saturating_sub(1));
                if let Some(moment) = self.history.get_mut(then) {
                    worst(&mut moment.games, &play.name, wait);
                }
            }
        }
    }
}

mod recall;
#[cfg(test)]
mod tests;
