//! What the kernel says of the machine and its programs, from a folder laid out as `/proc`.

pub mod vitals;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::flows::{Flows, Moved};
use crate::game::{Asker, Game};
use crate::slow;
use crate::xic;
use vitals::{Teller, Vitals};

/// Time since the start in the kernel's ticks, of one thread of the CPU or all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ticks {
    pub busy: u64,
    pub total: u64,
}

impl Ticks {
    /// The share that was busy since `before`, 0 to 1.
    pub fn share_since(self, before: Ticks) -> f32 {
        let total = self.total.saturating_sub(before.total);
        if total == 0 {
            return 0.0;
        }
        (self.busy.saturating_sub(before.busy) as f32 / total as f32).min(1.0)
    }
}

/// In bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What programs could still be given without swapping.
    pub available: u64,
    pub free: u64,
    pub swap_total: u64,
    pub swap_free: u64,
    /// What swap that is kept compressed in memory takes there.
    pub packed: u64,
}

impl Memory {
    pub fn used(self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    /// How much of all of it that is.
    pub fn part(self) -> f32 {
        self.used() as f32 / self.total.max(1) as f32
    }

    /// Kept to be quick, and given up as soon as a program needs it.
    pub fn cache(self) -> u64 {
        self.available.saturating_sub(self.free)
    }

    pub fn swapped(self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }
}

/// How long some program had to wait since the start, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waits {
    pub cpu: u64,
    pub memory: u64,
    pub disk: u64,
}

/// The memory of a process, in bytes. What several share is split between them, so that all of
/// them together hold no more than there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ram: u64,
    pub swapped: u64,
}

impl Held {
    pub fn all(self) -> u64 {
        self.ram + self.swapped
    }
}

impl std::ops::AddAssign for Held {
    fn add_assign(&mut self, other: Self) {
        self.ram += other.ram;
        self.swapped += other.swapped;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proc {
    pub pid: i32,
    pub parent: i32,
    /// In ticks since the machine started: with the pid it names one process for good.
    pub started: u64,
    pub name: Arc<str>,
    /// It is the user's own.
    pub mine: bool,
    pub ticks: u64,
    pub held: Held,
    pub threads: u32,
    /// Somebody had it stop where it was.
    pub paused: bool,
    /// What pulse lets it have of the processor at most, in hundredths of a thread.
    pub limit: Option<u32>,
    /// What it read and sent, for who asked for it.
    pub moved: Option<Moved>,
}

/// Only how much the CPU did: quick to read, for a line that is to be fine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glance {
    pub at: Duration,
    pub wall: f64,
    pub all: Ticks,
}

/// The machine at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// Since the reader was made.
    pub at: Duration,
    /// What the clock on the wall says, in seconds since 1970.
    pub wall: f64,
    pub all: Ticks,
    pub threads: Vec<Ticks>,
    pub memory: Memory,
    pub waits: Waits,
    pub vitals: Vitals,
    /// Those xic knows.
    pub games: Vec<Game>,
    pub procs: Vec<Proc>,
}

/// What is kept of a process from one look to the next.
struct Known {
    name: Arc<str>,
    mine: bool,
    seen: bool,
    held: Held,
    /// The pages it had in memory when `held` was read, and how many looks ago that was.
    pages: Option<u64>,
    age: u32,
}

/// Looks after which a process's memory is read again though it seems the same: the kernel
/// walks all of it for that, which takes milliseconds for a large one.
const STALE: u32 = 20;

pub struct Reader {
    root: PathBuf,
    /// The folder laid out as `/sys`.
    sys: PathBuf,
    began: Instant,
    user: u32,
    known: HashMap<(i32, u64), Known>,
    teller: Teller,
    asker: Asker,
    flows: Option<Flows>,
}

impl Reader {
    /// Of this machine, for somebody who looks `every` so often.
    pub fn here(every: Duration) -> Self {
        let user = rustix::process::getuid().as_raw();
        let asker = Asker::new(xic::socket(|name| std::env::var(name).ok()));
        let reader = Self::new("/proc", "/sys", user).asking("nvidia-smi", every);
        Self { asker, ..reader }
    }

    /// `user` is whose processes count as one's own.
    pub fn new(proc: impl Into<PathBuf>, sys: impl Into<PathBuf>, user: u32) -> Self {
        let (root, sys) = (proc.into(), sys.into());
        Self {
            root,
            sys,
            began: Instant::now(),
            user,
            known: HashMap::new(),
            teller: Teller::default(),
            asker: Asker::default(),
            flows: None,
        }
    }

    /// Has it look at what each process reads, writes, receives and sends as well.
    pub fn with_flows(self) -> Self {
        Self { flows: Some(Flows::default()), ..self }
    }

    /// Lets it ask `tool`, that of NVIDIA's driver, about cards which tell nothing in files.
    pub fn asking(self, tool: impl Into<PathBuf>, every: Duration) -> Self {
        Self { teller: Teller::new(tool.into(), every), ..self }
    }

    /// Reads all of it. What can't be read counts as nothing: a process may end meanwhile, and
    /// a kernel may be built without the pressure figures.
    pub fn read(&mut self) -> Sample {
        let text = |name: &str| fs::read_to_string(self.root.join(name)).unwrap_or_default();
        let (all, threads) = cpu(&text("stat"));
        let waited = |name: &str| waited(&text(&format!("pressure/{name}")));
        let waits = Waits { cpu: waited("cpu"), memory: waited("memory"), disk: waited("io") };
        let memory = Memory { packed: self.packed(), ..memory(&text("meminfo")) };
        let vitals = vitals::read(&self.root, &self.sys, &mut self.teller);
        let limits = slow::limits(&self.sys, self.user);
        let mut procs = self.procs(&limits);
        if let Some(flows) = &mut self.flows {
            flows.look(&self.root, &mut procs);
        }
        let games = self.asker.ask(wall);
        let (at, wall) = (self.began.elapsed(), wall());
        Sample { at, wall, all, threads, memory, waits, vitals, games, procs }
    }

    pub fn glance(&self) -> Glance {
        let stat = fs::read_to_string(self.root.join("stat")).unwrap_or_default();
        Glance { at: self.began.elapsed(), wall: wall(), all: cpu(&stat).0 }
    }

    fn packed(&self) -> u64 {
        let disks = fs::read_dir(self.sys.join("block")).into_iter().flatten().flatten();
        let packed = disks.filter(|disk| disk.file_name().as_encoded_bytes().starts_with(b"zram"));
        let taken = packed.filter_map(|disk| {
            let text = fs::read_to_string(disk.path().join("mm_stat")).ok()?;
            text.split_ascii_whitespace().nth(2)?.parse::<u64>().ok()
        });
        taken.sum()
    }

    fn procs(&mut self, limits: &HashMap<i32, u32>) -> Vec<Proc> {
        let entries = fs::read_dir(&self.root).into_iter().flatten().flatten();
        let pids = entries.filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok());
        let pids: Vec<i32> = pids.collect();
        let procs = pids.into_iter().filter_map(|pid| self.proc(pid));
        let procs =
            procs.map(|proc| Proc { limit: limits.get(&proc.pid).copied(), ..proc }).collect();
        self.known.retain(|_, known| std::mem::take(&mut known.seen));
        procs
    }

    fn proc(&mut self, pid: i32) -> Option<Proc> {
        let folder = self.root.join(pid.to_string());
        // the name is whatever a program calls itself, and need not be text
        let stat = fs::read(folder.join("stat")).ok()?;
        let stat = stat_of(&String::from_utf8_lossy(&stat))?;
        let known = self.known.entry((pid, stat.started)).or_insert_with(|| Known {
            name: full_name(&stat.name, &folder).into(),
            mine: owner(&folder) == Some(self.user),
            seen: true,
            held: Held::default(),
            pages: None,
            age: 0,
        });
        known.seen = true;
        known.age += 1;
        let grown = known.pages.is_none_or(|was| stat.pages.abs_diff(was) * 50 > was);
        if grown || known.age > STALE {
            known.held = held(&folder);
            // not all of them in the same look the next time
            (known.pages, known.age) = (Some(stat.pages), pid.unsigned_abs() % 8);
        }
        Some(Proc {
            pid,
            parent: stat.parent,
            started: stat.started,
            name: known.name.clone(),
            mine: known.mine,
            ticks: stat.ticks,
            held: known.held,
            threads: stat.threads,
            paused: stat.paused,
            limit: None,
            moved: None,
        })
    }
}

/// The clock on the wall, in seconds since 1970.
fn wall() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

/// When a process started, to tell whether a pid still names the same one.
pub fn started(root: &Path, pid: i32) -> Option<u64> {
    let stat = fs::read(root.join(pid.to_string()).join("stat")).ok()?;
    Some(stat_of(&String::from_utf8_lossy(&stat))?.started)
}

/// Whether it was stopped where it was.
pub fn paused(root: &Path, pid: i32) -> bool {
    let stat = fs::read(root.join(pid.to_string()).join("stat")).ok();
    stat.and_then(|stat| stat_of(&String::from_utf8_lossy(&stat))).is_some_and(|stat| stat.paused)
}

/// What a process is called.
pub fn name(root: &Path, pid: i32) -> Option<String> {
    let folder = root.join(pid.to_string());
    let stat = fs::read(folder.join("stat")).ok()?;
    Some(full_name(&stat_of(&String::from_utf8_lossy(&stat))?.name, &folder))
}

/// The process that started it, or that took it over since.
pub fn parent(root: &Path, pid: u32) -> Option<u32> {
    let stat = fs::read(root.join(pid.to_string()).join("stat")).ok()?;
    stat_of(&String::from_utf8_lossy(&stat))?.parent.try_into().ok()
}

fn owner(folder: &Path) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    Some(fs::metadata(folder).ok()?.uid())
}

/// Without the number a build puts behind a name: each build of it is the same program.
fn without_hash(name: &str) -> &str {
    let is_hash = |tail: &str| tail.len() == 16 && tail.bytes().all(|b| b.is_ascii_hexdigit());
    name.rsplit_once('-').filter(|(_, tail)| is_hash(tail)).map_or(name, |(name, _)| name)
}

/// The kernel keeps 15 letters of a name; the rest is in what the program was started with.
fn full_name(name: &str, folder: &Path) -> String {
    if name.len() == 15
        && let Ok(line) = fs::read(folder.join("cmdline"))
    {
        let line = String::from_utf8_lossy(&line);
        let first = line.split(['\0', ' ']).next().unwrap_or_default();
        let file = first.rsplit('/').next().unwrap_or_default();
        if file.starts_with(name) {
            return without_hash(file).to_owned();
        }
    }
    name.to_owned()
}

struct Stat {
    name: String,
    parent: i32,
    ticks: u64,
    threads: u32,
    started: u64,
    /// Those it has in memory, shared or not.
    pages: u64,
    paused: bool,
}

/// A process's `stat`. The name stands in brackets and may hold blanks and brackets itself.
fn stat_of(text: &str) -> Option<Stat> {
    let (open, close) = (text.find('(')?, text.rfind(')')?);
    let name = text.get(open + 1..close)?.to_owned();
    let fields: Vec<&str> = text.get(close + 1..)?.split_ascii_whitespace().collect();
    // proc(5) counts from 1 and the state, the first one here, is its third
    let field = |number: usize| fields.get(number - 3)?.parse::<u64>().ok();
    Some(Stat {
        name,
        parent: fields.get(1)?.parse().ok()?,
        ticks: field(14)? + field(15)?,
        threads: field(20)? as u32,
        started: field(22)?,
        pages: field(24).unwrap_or(0),
        paused: fields.first() == Some(&"T"),
    })
}

/// The memory a process holds. Only its owner may ask for its fair share of what it has
/// together with others; for a process of somebody else it is what it alone has.
fn held(folder: &Path) -> Held {
    let of = |text: &str, name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
        let number = line.and_then(|line| line.split_ascii_whitespace().next()?.parse().ok());
        number.unwrap_or(0u64) * 1024
    };
    if let Ok(text) = fs::read_to_string(folder.join("smaps_rollup"))
        && !text.is_empty()
    {
        return Held { ram: of(&text, "Pss"), swapped: of(&text, "SwapPss") };
    }
    let text = fs::read(folder.join("status")).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    Held { ram: of(&text, "RssAnon"), swapped: of(&text, "VmSwap") }
}

fn cpu(stat: &str) -> (Ticks, Vec<Ticks>) {
    let mut all = Ticks::default();
    let mut threads = Vec::new();
    for line in stat.lines().take_while(|line| line.starts_with("cpu")) {
        let mut words = line.split_ascii_whitespace();
        let name = words.next().unwrap_or_default();
        // time given to guests, from the ninth on, is in the first ones already
        let times: Vec<u64> = words.take(8).map(|n| n.parse().unwrap_or(0)).collect();
        let total = times.iter().sum();
        let idle: u64 = times.iter().skip(3).take(2).sum();
        let ticks = Ticks { busy: total - idle, total };
        if name == "cpu" { all = ticks } else { threads.push(ticks) }
    }
    (all, threads)
}

fn memory(meminfo: &str) -> Memory {
    let of = |name: &str| {
        let line = meminfo.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
        let number = line.and_then(|line| line.split_ascii_whitespace().next()?.parse().ok());
        number.unwrap_or(0u64) * 1024
    };
    Memory {
        total: of("MemTotal"),
        available: of("MemAvailable"),
        free: of("MemFree"),
        swap_total: of("SwapTotal"),
        swap_free: of("SwapFree"),
        packed: 0,
    }
}

fn waited(pressure: &str) -> u64 {
    let some = pressure.lines().find(|line| line.starts_with("some"));
    some.and_then(|line| line.rsplit_once("total=")?.1.trim().parse().ok()).unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod tests;
