//! What a program does right now, beyond what is read of all: each of its threads, what it
//! reads and writes, and how far it is in its files. Only for the one that somebody looks at, as
//! there is much to read for it. Two looks make the figures.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::about::Question;
use crate::body::Pace;
use crate::links::Carried;
use crate::read::vitals::Flow;

/// Files that are told of at most.
const FILES: usize = 2;

/// All threads of one name.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub name: Arc<str>,
    pub count: u32,
    /// How much they ran, where 1 is one core all of the time.
    pub share: f32,
}

/// Everything that goes to one address, and comes from there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Talk {
    pub peer: IpAddr,
    /// How many connections that are.
    pub count: u32,
    pub pace: Pace,
}

/// A file it goes through: how far it is, and how long the file is.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: String,
    pub at: u64,
    pub long: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    /// The busiest first.
    pub threads: Vec<Thread>,
    /// The part of the time in which it could have run and no core was free for it.
    pub waits: f32,
    /// How often one of its threads began to run, in a second.
    pub wakes: f32,
    /// Nothing where only the system may know.
    pub disk: Option<Pace>,
    /// What its TCP connections carry, how many there are, and who is at the other end: where the
    /// most goes first.
    pub links: Pace,
    pub connections: u32,
    pub talks: Vec<Talk>,
    /// How busy it keeps the graphics card, 0 to 1, if the driver tells.
    pub card: Option<f32>,
    /// Those it is in, the one it does most in first.
    pub files: Vec<File>,
}

#[derive(Clone, Default)]
struct Ran {
    name: Arc<str>,
    /// In nanoseconds: ran, and waited to.
    run: u64,
    waited: u64,
    times: u64,
}

/// All counts at a moment.
#[derive(Default)]
struct Counts {
    at: f64,
    threads: HashMap<i32, Ran>,
    disk: HashMap<i32, Flow>,
    links: HashMap<u64, Carried>,
    /// Nanoseconds each part of a card worked, by who asked for it.
    engines: HashMap<(String, String), u64>,
    /// How long any program had to wait for a core, in nanoseconds, if the kernel tells.
    stalled: Option<u64>,
    /// How far it is in each open file.
    files: HashMap<(i32, i32), u64>,
}

/// Looks at one program, again and again.
pub struct Watch {
    proc: PathBuf,
    of: Option<(Arc<str>, Option<i32>)>,
    before: Option<Counts>,
}

impl Watch {
    pub fn new(proc: PathBuf) -> Self {
        Self { proc, of: None, before: None }
    }

    /// What it did since the last look, `at` being the time in seconds by any even clock and
    /// `links` all connections there are. Nothing at the first look at a program.
    pub fn look(&mut self, question: &Question, at: f64, links: &[Carried]) -> Option<Live> {
        let of = Some((question.name.clone(), question.only));
        if self.of != of {
            (self.of, self.before) = (of, None);
        }
        let before = self.before.take().unwrap_or_default();
        let (now, files) = self.count(question, at, links, &before);
        let seconds = now.at - before.at;
        let live = (before.at > 0.0 && seconds > 0.01).then(|| told(&before, &now, seconds));
        self.before = Some(now);
        live.map(|live| Live { files, ..live })
    }

    fn count(
        &self,
        question: &Question,
        at: f64,
        links: &[Carried],
        before: &Counts,
    ) -> (Counts, Vec<File>) {
        let stalled = stalled(&self.proc);
        let mut now = Counts { at, stalled, ..Counts::default() };
        let mut sockets = HashSet::new();
        let mut moved: Vec<(u64, File)> = Vec::new();
        for &(pid, _) in &question.targets {
            let folder = self.proc.join(pid.to_string());
            threads(&folder, &before.threads, &mut now.threads);
            if let Some(flow) = flow(&folder) {
                now.disk.insert(pid, flow);
            }
            for entry in fs::read_dir(folder.join("fd")).into_iter().flatten().flatten() {
                let Ok(to) = fs::read_link(entry.path()) else { continue };
                let to = to.to_string_lossy();
                if to.starts_with("socket:") {
                    sockets.extend(socket(&to));
                    continue;
                }
                let info = || fs::read_to_string(folder.join("fdinfo").join(entry.file_name()));
                if to.starts_with("/dev/dri/") {
                    engines(&info().unwrap_or_default(), &mut now.engines);
                    continue;
                }
                let real = to.starts_with('/') && !to.ends_with(" (deleted)");
                let real =
                    real && !["/dev/", "/proc/", "/sys/"].iter().any(|at| to.starts_with(at));
                let Some(fd) = entry.file_name().to_str().and_then(|fd| fd.parse().ok()) else {
                    continue;
                };
                let Some(place) = info().ok().filter(|_| real).as_deref().and_then(place) else {
                    continue;
                };
                now.files.insert((pid, fd), place);
                let was = before.files.get(&(pid, fd));
                if let Some(by) = was.map(|was| was.abs_diff(place)).filter(|by| *by > 0) {
                    let long = fs::metadata(entry.path()).map_or(0, |file| file.len());
                    moved.push((by, File { path: to.into_owned(), at: place, long }));
                }
            }
        }
        let own = links.iter().filter(|link| sockets.contains(&link.inode));
        now.links = own.map(|link| (link.inode, *link)).collect();
        moved.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        (now, moved.into_iter().take(FILES).map(|(_, file)| file).collect())
    }
}

fn stalled(proc: &Path) -> Option<u64> {
    let text = fs::read_to_string(proc.join("pressure/cpu")).ok()?;
    let line = text.lines().find(|line| line.starts_with("some"))?;
    Some(line.rsplit_once("total=")?.1.trim().parse::<u64>().ok()? * 1000)
}

/// The threads of a process. A name is read again only of one that ran: nobody else can have
/// changed it.
fn threads(folder: &Path, before: &HashMap<i32, Ran>, all: &mut HashMap<i32, Ran>) {
    for entry in fs::read_dir(folder.join("task")).into_iter().flatten().flatten() {
        let Some(tid) = entry.file_name().to_str().and_then(|tid| tid.parse().ok()) else {
            continue;
        };
        let text = fs::read_to_string(entry.path().join("schedstat")).unwrap_or_default();
        let mut numbers = text.split_ascii_whitespace().map(|n| n.parse::<u64>().unwrap_or(0));
        let mut next = || numbers.next().unwrap_or(0);
        let (run, waited, times) = (next(), next(), next());
        let name = match before.get(&tid).filter(|was| was.run == run) {
            Some(was) => was.name.clone(),
            None => {
                let name = fs::read(entry.path().join("comm")).unwrap_or_default();
                String::from_utf8_lossy(&name).trim().into()
            }
        };
        all.insert(tid, Ran { name, run, waited, times });
    }
}

/// The number of the socket an open file is.
pub fn socket(file: &str) -> Option<u64> {
    file.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
}

/// What a process read from the disks and wrote to them since it began.
pub fn flow(folder: &Path) -> Option<Flow> {
    let text = fs::read_to_string(folder.join("io")).ok()?;
    let of = |name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name));
        line.and_then(|line| line.trim().parse::<u64>().ok()).unwrap_or(0)
    };
    Some(Flow { into: of("read_bytes:"), out: of("write_bytes:") })
}

fn line<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| line.strip_prefix(name)).map(str::trim)
}

fn place(info: &str) -> Option<u64> {
    line(info, "pos:")?.parse().ok()
}

/// How long each part of a card worked for somebody. One may hold it open more than once, and is
/// told by the same number then.
fn engines(info: &str, all: &mut HashMap<(String, String), u64>) {
    let Some(client) = line(info, "drm-client-id:") else { return };
    let card = line(info, "drm-pdev:").unwrap_or_default();
    for line in info.lines() {
        let Some((engine, time)) =
            line.strip_prefix("drm-engine-").and_then(|line| line.split_once(':'))
        else {
            continue;
        };
        if let Some(time) = time.trim().strip_suffix(" ns").and_then(|time| time.parse().ok()) {
            all.insert((format!("{card} {client}"), format!("{card} {engine}")), time);
        }
    }
}

fn told(before: &Counts, now: &Counts, seconds: f64) -> Live {
    let nanos = seconds * 1e9;
    // Now and then the kernel books as waiting what a thread slept, half a second at once. Of all
    // programs it says rightly how long they waited, as a mean of the cores in use: none waited
    // longer than that on every core.
    let cores = std::thread::available_parallelism().map_or(1, |count| count.get() as u64);
    let most = now.stalled.zip(before.stalled);
    let most = most.map_or(u64::MAX, |(now, was)| now.saturating_sub(was).saturating_mul(cores));
    let (mut run, mut waited, mut times) = (0u64, 0u64, 0u64);
    let mut names: HashMap<&Arc<str>, (u32, u64)> = HashMap::new();
    for (tid, ran) in &now.threads {
        // all that a new one did it did since, and one that did more than that is none
        let none = Ran::default();
        let new = if (ran.run + ran.waited) as f64 > nanos { ran } else { &none };
        let was = before.threads.get(tid).unwrap_or(new);
        let own = ran.run.saturating_sub(was.run);
        run += own;
        waited += ran.waited.saturating_sub(was.waited).min(most);
        times += ran.times.saturating_sub(was.times);
        let (count, all) = names.entry(&ran.name).or_default();
        (*count, *all) = (*count + 1, *all + own);
    }
    let mut threads: Vec<Thread> = names
        .into_iter()
        .map(|(name, (count, run))| {
            let share = ((run as f64 / nanos) as f32).min(count as f32);
            Thread { name: name.clone(), count, share }
        })
        .collect();
    threads.sort_by(|a, b| b.share.total_cmp(&a.share).then_with(|| a.name.cmp(&b.name)));

    let pace = |bytes: u64| (bytes as f64 / seconds) as f32;
    let since =
        |was: Flow, now: Flow| [now.into.saturating_sub(was.into), now.out.saturating_sub(was.out)];
    let mut disk = [0; 2];
    for (pid, flow) in &now.disk {
        // one that only now came into sight may be old
        let by = before.disk.get(pid).map_or([0; 2], |was| since(*was, *flow));
        disk = [disk[0] + by[0], disk[1] + by[1]];
    }
    let (mut links, mut peers) = ([0; 2], HashMap::<IpAddr, (u32, [u64; 2])>::new());
    for (inode, link) in &now.links {
        let by = before.links.get(inode).map_or([0; 2], |was| since(was.flow, link.flow));
        links = [links[0] + by[0], links[1] + by[1]];
        let (count, all) = peers.entry(link.peer).or_default();
        (*count, *all) = (*count + 1, [all[0] + by[0], all[1] + by[1]]);
    }
    let talk = |(peer, (count, [into, out])): (IpAddr, (u32, [u64; 2]))| {
        let pace = Pace { into: pace(into), out: pace(out) };
        Talk { peer, count, pace }
    };
    let mut talks: Vec<Talk> = peers.into_iter().map(talk).collect();
    let all = |talk: &Talk| talk.pace.into + talk.pace.out;
    talks.sort_by(|a, b| all(b).total_cmp(&all(a)).then_with(|| a.peer.cmp(&b.peer)));
    let mut engines: HashMap<&str, u64> = HashMap::new();
    for (key, time) in &now.engines {
        let by = before.engines.get(key).map_or(0, |was| time.saturating_sub(*was));
        *engines.entry(&key.1).or_default() += by;
    }
    Live {
        threads,
        waits: waited as f32 / (run + waited).max(1) as f32,
        wakes: pace(times),
        disk: (!now.disk.is_empty()).then(|| Pace { into: pace(disk[0]), out: pace(disk[1]) }),
        links: Pace { into: pace(links[0]), out: pace(links[1]) },
        connections: now.links.len() as u32,
        talks,
        card: engines.values().max().map(|time| ((*time as f64 / nanos) as f32).min(1.0)),
        files: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::tests::Folder;

    fn write(folder: &Folder, tid: &str, name: &str, [run, waited, times]: [u64; 3]) {
        folder.write(&format!("9/task/{tid}/comm"), &format!("{name}\n"));
        folder.write(&format!("9/task/{tid}/schedstat"), &format!("{run} {waited} {times}\n"));
    }

    #[test]
    fn two_looks_say_what_it_does() {
        let folder = Folder::new("live");
        let film = folder.0.join("film");
        folder.write("film", &"x".repeat(400));
        fs::create_dir_all(folder.0.join("9/fd")).unwrap();
        for (fd, to) in [(3, film.to_str().unwrap()), (4, "socket:[77]"), (5, "/dev/dri/card1")] {
            std::os::unix::fs::symlink(to, folder.0.join(format!("9/fd/{fd}"))).unwrap();
        }
        let drm = |time: u64| {
            format!(
                "drm-client-id:\t7\ndrm-pdev:\t0000:65\ndrm-engine-gfx:\t{time} ns\ndrm-engine-dec:\t5 ns\n"
            )
        };
        write(&folder, "9", "main", [1_000, 0, 5]);
        write(&folder, "10", "pool", [0, 0, 0]);
        write(&folder, "11", "pool", [0, 0, 0]);
        folder.write("9/io", "read_bytes: 1000\nwrite_bytes: 50\n");
        folder.write("9/fdinfo/3", "pos:\t100\nflags:\t0\n");
        folder.write("9/fdinfo/5", &drm(1_000));
        let question =
            |name: &str| Question { name: name.into(), targets: vec![(9, 1)], only: None };
        let link = |into: u64| {
            let peer = IpAddr::from([1, 2, 3, 4]);
            let other = Carried { inode: 5, flow: Flow { into: into * 9, out: 0 }, peer };
            [Carried { inode: 77, flow: Flow { into, out: 0 }, peer }, other]
        };
        let mut watch = Watch::new(folder.0.clone());
        assert_eq!(watch.look(&question("film"), 50.0, &link(100)), None);

        // half a second later
        write(&folder, "9", "main", [400_001_000, 50_000_000, 25]);
        write(&folder, "10", "pool", [25_000_000, 0, 5]);
        write(&folder, "11", "pool", [25_000_000, 0, 5]);
        folder.write("9/io", "read_bytes: 6000\nwrite_bytes: 50\n");
        folder.write("9/fdinfo/3", "pos:\t300\nflags:\t0\n");
        folder.write("9/fdinfo/5", &drm(250_001_000));
        let live = watch.look(&question("film"), 50.5, &link(1100)).unwrap();
        let threads: Vec<_> = live
            .threads
            .iter()
            .map(|of| (&*of.name, of.count, (of.share * 100.0).round()))
            .collect();
        assert_eq!(threads, [("main", 1, 80.0), ("pool", 2, 10.0)]);
        assert!((live.waits - 0.1).abs() < 1e-3 && live.wakes == 60.0, "{live:?}");
        assert_eq!(live.disk, Some(Pace { into: 10_000.0, out: 0.0 }));
        assert_eq!((live.links.into, live.connections), (2000.0, 1), "only its own");
        let pace = Pace { into: 2000.0, out: 0.0 };
        assert_eq!(live.talks, [Talk { peer: IpAddr::from([1, 2, 3, 4]), count: 1, pace }]);
        assert_eq!(live.card, Some(0.5));
        let path = film.to_string_lossy().into_owned();
        assert_eq!(live.files, [File { path, at: 300, long: 400 }]);
        // half a second of waiting of which the machine as a whole knows nothing was sleep
        folder.write("pressure/cpu", "some avg10=0.07 avg60=0.76 avg300=0.58 total=41\n");
        watch.look(&question("film"), 51.0, &link(1100));
        write(&folder, "9", "main", [600_001_000, 50_000_000, 30]);
        write(&folder, "10", "pool", [25_024_000, 512_000_000, 6]);
        let live = watch.look(&question("film"), 51.5, &link(1100)).unwrap();
        assert_eq!(live.waits, 0.0);
        // another one is looked at for the first time
        assert_eq!(watch.look(&question("other"), 51.0, &[]), None);
        assert_eq!(watch.look(&question("other"), 51.5, &[]).unwrap().files, []);
    }
}
