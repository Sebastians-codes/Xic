//! What there is to know of a program beside its figures: what it was started with and by whom,
//! what it holds open, and what it did on the disk and on the cards. Asked for one at a time, as
//! it takes longer than a look.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::end::Target;
use crate::home::{self, Open};
use crate::read::vitals::Flow;
use crate::{live, read};

/// The kernel tells programs of time in hundredths of a second.
const TICKS: f64 = 100.0;
/// Those that started each other that are told.
const LINE: usize = 6;

/// Which program is asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub name: Arc<str>,
    pub targets: Vec<Target>,
    /// Only this process of it is meant.
    pub only: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub name: Arc<str>,
    /// What its first process was started with.
    pub line: String,
    /// And where that one is at work.
    pub folder: String,
    /// When it began, by the clock on the wall.
    pub began: f64,
    /// Who started it, the nearest first.
    pub parents: Vec<String>,
    /// The service of systemd it is.
    pub unit: Option<String>,
    /// What it holds open: files, and connections to others.
    pub files: usize,
    pub links: usize,
    /// What it read from the disks and wrote to them since it began.
    pub disk: Option<Flow>,
    /// The memory it has on each graphics card, by the name of its driver.
    pub cards: Vec<(String, u64)>,
    pub windows: Vec<Open>,
    /// What tells its processes from each other, where there are several.
    pub kinds: Vec<(i32, String)>,
}

/// Answers by the `proc` folder, and by what xic `said` of its windows. `None` where nothing of it
/// runs any more.
pub fn read(proc: &Path, question: &Question, said: &str) -> Option<About> {
    let there = question.targets.iter();
    let there = there.filter(|(pid, began)| read::started(proc, *pid) == Some(*began));
    let mut there: Vec<Target> = there.copied().collect();
    there.sort_by_key(|(pid, began)| (*began, *pid));
    let &(first, began) = there.first()?;
    let pids: Vec<i32> = there.iter().map(|(pid, _)| *pid).collect();
    let folder = proc.join(first.to_string());
    let line = fs::read(folder.join("cmdline")).unwrap_or_default();
    let line = String::from_utf8_lossy(&line).trim_end_matches('\0').replace('\0', " ");
    let at = fs::read_link(folder.join("cwd"));
    let (files, links, cards) = open(proc, &pids);
    let several = pids.iter().filter(|_| pids.len() > 1);
    let kinds = several.map(|pid| (*pid, kind(&arguments(proc, *pid)))).collect();
    Some(About {
        name: question.name.clone(),
        line,
        folder: at.map(|at| at.to_string_lossy().into_owned()).unwrap_or_default(),
        began: booted(proc) + began as f64 / TICKS,
        parents: parents(proc, first, &question.name),
        unit: unit(&fs::read_to_string(folder.join("cgroup")).unwrap_or_default()),
        files,
        links,
        disk: disk(proc, &pids),
        cards,
        windows: home::windows(proc, &pids, &question.name, said),
        kinds,
    })
}

/// What a process was started with, after its name.
fn arguments(proc: &Path, pid: i32) -> Vec<String> {
    let line = fs::read(proc.join(pid.to_string()).join("cmdline")).unwrap_or_default();
    let line = String::from_utf8_lossy(&line);
    // some write all of it in one piece
    let parts: Vec<&str> = match line.trim_end_matches('\0') {
        all if all.contains('\0') => all.split('\0').collect(),
        all => all.split_whitespace().collect(),
    };
    parts.into_iter().skip(1).filter(|part| !part.is_empty()).map(str::to_owned).collect()
}

/// What a process is for, by what it was started with. Browsers, and all that is made of one, say
/// it in an argument of its own.
fn kind(arguments: &[String]) -> String {
    let value = |name: &str| arguments.iter().find_map(|part| part.strip_prefix(name));
    match value("--type=") {
        Some("utility") => {
            let service = value("--utility-sub-type=").and_then(|of| of.rsplit('.').next());
            service.unwrap_or("utility").to_owned()
        }
        Some("renderer") if arguments.iter().any(|part| part == "--extension-process") => {
            "extension".to_owned()
        }
        Some(kind) => kind.replace('-', " "),
        None => arguments.join(" "),
    }
}

/// When the machine was started, by the clock on the wall.
fn booted(proc: &Path) -> f64 {
    let stat = fs::read_to_string(proc.join("stat")).unwrap_or_default();
    let line = stat.lines().find_map(|line| line.strip_prefix("btime "));
    line.and_then(|at| at.trim().parse().ok()).unwrap_or(0.0)
}

fn parents(proc: &Path, first: i32, name: &str) -> Vec<String> {
    let up = |pid: &u32| read::parent(proc, *pid).filter(|parent| *parent > 0);
    let line = std::iter::successors(u32::try_from(first).ok(), up).skip(1).take(32);
    let mut names: Vec<String> = Vec::new();
    for pid in line {
        let Some(other) = i32::try_from(pid).ok().and_then(|pid| read::name(proc, pid)) else {
            continue;
        };
        // one that starts itself again is one
        if other != name && names.last() != Some(&other) {
            names.push(other);
        }
    }
    names.truncate(LINE);
    names
}

/// The service that a control group is, if it is one.
fn unit(cgroup: &str) -> Option<String> {
    let last = cgroup.lines().find_map(|line| line.strip_prefix("0::"))?.rsplit('/').next()?;
    let name = last.strip_suffix(".service")?;
    // systemd writes what means something to it in this way
    Some(name.replace("\\x2d", "-"))
}

fn disk(proc: &Path, pids: &[i32]) -> Option<Flow> {
    let all = pids.iter().filter_map(|pid| live::flow(&proc.join(pid.to_string())));
    all.reduce(|all, one| Flow { into: all.into + one.into, out: all.out + one.out })
}

/// The files and the connections they hold, and the memory on each graphics card.
fn open(proc: &Path, pids: &[i32]) -> (usize, usize, Vec<(String, u64)>) {
    let (mut files, mut links) = (0, 0);
    let (mut seen, mut cards) = (HashSet::new(), HashMap::<String, u64>::new());
    for pid in pids {
        let folder = proc.join(pid.to_string());
        for entry in fs::read_dir(folder.join("fd")).into_iter().flatten().flatten() {
            let Ok(to) = fs::read_link(entry.path()) else { continue };
            let to = to.to_string_lossy();
            match &*to {
                to if to.starts_with("socket:") => links += 1,
                to if to.starts_with('/') => files += 1,
                _ => {}
            }
            if !to.starts_with("/dev/dri/") {
                continue;
            }
            let text = fs::read_to_string(folder.join("fdinfo").join(entry.file_name()));
            if let Some((client, driver, held)) = text.ok().as_deref().and_then(client)
                && seen.insert(client)
            {
                *cards.entry(driver).or_default() += held;
            }
        }
    }
    let mut cards: Vec<_> = cards.into_iter().filter(|(_, held)| *held > 0).collect();
    cards.sort();
    (files, links, cards)
}

/// What a driver says of somebody who draws: one may hold it open more than once, and is then
/// told by the same number.
fn client(text: &str) -> Option<(String, String, u64)> {
    let of = |name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
        line.map(str::trim)
    };
    let held = |kind: &str| {
        let lines = text.lines().filter_map(|line| line.strip_prefix(kind)?.split_once(':'));
        let sizes: Vec<u64> = lines.filter_map(|(_, size)| size_of(size)).collect();
        (!sizes.is_empty()).then(|| sizes.iter().sum::<u64>())
    };
    let (driver, client) = (of("drm-driver")?, of("drm-client-id")?);
    let pdev = of("drm-pdev").unwrap_or_default();
    // the older name of it, which some have beside the other one
    let held = held("drm-resident-").or_else(|| held("drm-memory-")).unwrap_or(0);
    Some((format!("{pdev} {client}"), driver.to_owned(), held))
}

fn size_of(text: &str) -> Option<u64> {
    let mut words = text.split_ascii_whitespace();
    let number: u64 = words.next()?.parse().ok()?;
    Some(
        number
            * match words.next() {
                Some("KiB") => 1 << 10,
                Some("MiB") => 1 << 20,
                _ => 1,
            },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::tests::Folder;

    #[test]
    fn what_a_process_is_for_is_known_by_its_arguments() {
        let kind =
            |line: &str| kind(&line.split_whitespace().map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(kind("--type=renderer --lang=en"), "renderer");
        assert_eq!(kind("--type=renderer --extension-process"), "extension");
        assert_eq!(kind("--type=gpu-process"), "gpu process");
        let network = "--type=utility --utility-sub-type=network.mojom.NetworkService";
        assert_eq!(kind(network), "NetworkService");
        assert_eq!(kind("serve --port 80"), "serve --port 80");
        assert_eq!(kind(""), "");
    }

    #[test]
    fn a_program_is_told_of_by_its_first_process() {
        let folder = Folder::new("about");
        folder.write("stat", "cpu 1 2 3\nbtime 5000\n");
        let stat = |pid: i32, name: &str, parent: i32, began: u64| {
            let stat = format!(
                "{pid} ({name}) S {parent} 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 {began} 99 8 7"
            );
            folder.write(&format!("{pid}/stat"), &stat);
        };
        stat(1, "systemd", 0, 1);
        stat(5, "zsh", 1, 100);
        stat(6, "zsh", 5, 200);
        stat(9, "web", 6, 1000);
        stat(8, "web", 9, 1200);
        folder.write("9/cmdline", "/opt/web\0--new\0a b\0");
        folder.write("9/cgroup", "0::/user.slice/app.slice/my\\x2dweb.service\n");
        folder
            .write("9/io", "rchar: 9\nread_bytes: 100\nwrite_bytes: 7\ncancelled_write_bytes: 0\n");
        folder.write("8/io", "read_bytes: 11\nwrite_bytes: 0\n");
        let links =
            [("9/fd/3", "/home/x"), ("9/fd/4", "socket:[77]"), ("8/fd/5", "/dev/dri/card1")];
        for (at, to) in links.into_iter().chain([("8/fd/6", "/dev/dri/card1"), ("9/cwd", "/home")])
        {
            fs::create_dir_all(folder.0.join(at).parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(to, folder.0.join(at)).unwrap();
        }
        // the same one twice
        let drm = "drm-driver:\tamdgpu\ndrm-client-id:\t7\ndrm-memory-vram:\t100 KiB\n\
                   drm-resident-vram:\t80 KiB\ndrm-resident-gtt:\t1 MiB\n";
        folder.write("8/fdinfo/5", drm);
        folder.write("8/fdinfo/6", drm);

        let name: Arc<str> = "web".into();
        let ask = |targets: &[Target]| {
            read(
                &folder.0,
                &Question { name: name.clone(), targets: targets.to_vec(), only: None },
                "",
            )
        };
        let about = ask(&[(8, 1200), (9, 1000), (7, 1)]).unwrap();
        assert_eq!((&*about.line, &*about.folder), ("/opt/web --new a b", "/home"));
        assert_eq!(
            (about.began, &about.parents[..]),
            (5010.0, &["zsh".into(), "systemd".into()][..])
        );
        assert_eq!((about.unit.as_deref(), about.files, about.links), (Some("my-web"), 3, 1));
        assert_eq!(about.disk, Some(Flow { into: 111, out: 7 }));
        assert_eq!(about.cards, [("amdgpu".to_owned(), (80 << 10) + (1 << 20))]);
        // its pid is another one's by now
        assert_eq!(ask(&[(9, 999)]), None);
    }

    #[test]
    fn only_a_service_is_a_unit_worth_a_word() {
        assert_eq!(unit("0::/user.slice/session-1.scope\n"), None);
        assert_eq!(unit("0::/init.scope"), None);
        assert_eq!(unit(""), None);
    }
}
