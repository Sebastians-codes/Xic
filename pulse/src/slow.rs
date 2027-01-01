//! Holding a program back: it gets no more than some of the processor, until it is let go.
//!
//! systemd does that for us. The processes are put into a scope of their own, which has a limit;
//! their children stay in it. What is held back is read from there again, never remembered: so
//! every pulse knows it, also one that was opened later.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::end::Target;
use crate::read;

const SCOPE: &str = "pulse-slow-";

/// Each process that is held back, with what it may have at most in hundredths of a thread, by a
/// folder laid out as `/sys`.
pub fn limits(sys: &Path, user: u32) -> HashMap<i32, u32> {
    let all = format!("fs/cgroup/user.slice/user-{user}.slice/user@{user}.service/app.slice");
    let scopes = fs::read_dir(sys.join(all)).into_iter().flatten().flatten();
    let ours =
        scopes.filter(|scope| scope.file_name().as_encoded_bytes().starts_with(SCOPE.as_bytes()));
    let of = |scope: fs::DirEntry| {
        let text = |name: &str| fs::read_to_string(scope.path().join(name)).ok();
        let limit = limit(&text("cpu.max")?)?;
        let pids = text("cgroup.procs")?;
        let pids: Vec<i32> = pids.lines().filter_map(|pid| pid.parse().ok()).collect();
        Some(pids.into_iter().map(move |pid| (pid, limit)))
    };
    ours.filter_map(of).flatten().collect()
}

/// So many microseconds in each of so many, or `max`.
fn limit(text: &str) -> Option<u32> {
    let (most, each) = text.trim().split_once(' ')?;
    let (most, each) = (most.parse::<u64>().ok()?, each.parse::<u64>().ok()?);
    u32::try_from(most * 100 / each.max(1)).ok()
}

/// Lets the processes have `limit` hundredths of a thread at most, all of them together, or as
/// much as they like. `proc` is where the kernel tells of them.
pub fn hold(proc: &Path, targets: &[Target], limit: Option<u32>) -> io::Result<()> {
    let there = targets.iter().filter(|(pid, began)| read::started(proc, *pid) == Some(*began));
    let pids: Vec<i32> = there.map(|(pid, _)| *pid).collect();
    match limit {
        Some(_) if pids.is_empty() => Err(io::Error::other("none of it is there any more")),
        Some(limit) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            run("busctl", &wish(&format!("{SCOPE}{}.scope", now.as_millis()), &pids, limit))
        }
        None => {
            let mut scopes: Vec<String> = pids.iter().filter_map(|pid| scope(proc, *pid)).collect();
            scopes.sort();
            scopes.dedup();
            scopes.iter().try_for_each(|scope| {
                run(
                    "systemctl",
                    &["--user", "set-property", "--runtime", scope, "CPUQuota="].map(String::from),
                )
            })
        }
    }
}

/// The scope of ours a process is in.
fn scope(proc: &Path, pid: i32) -> Option<String> {
    let text = fs::read_to_string(proc.join(pid.to_string()).join("cgroup")).ok()?;
    let name = text.trim().rsplit('/').next()?;
    (name.starts_with(SCOPE) && name.ends_with(".scope")).then(|| name.to_owned())
}

/// What the systemd of the session is asked for, in the words of `busctl`.
fn wish(scope: &str, pids: &[i32], limit: u32) -> Vec<String> {
    let manager = "org.freedesktop.systemd1.Manager";
    let call = ["--user", "call", "org.freedesktop.systemd1", "/org/freedesktop/systemd1", manager];
    let mut words: Vec<String> = call.map(String::from).to_vec();
    words.extend(["StartTransientUnit", "ssa(sv)a(sa(sv))", scope, "fail", "3"].map(String::from));
    words.extend(["Description", "s", "held back by pulse", "PIDs", "au"].map(String::from));
    words.push(pids.len().to_string());
    words.extend(pids.iter().map(i32::to_string));
    words.extend(["CPUQuotaPerSecUSec", "t"].map(String::from));
    words.extend([(u64::from(limit) * 10_000).to_string(), "0".to_owned()]);
    words
}

fn run(program: &str, words: &[String]) -> io::Result<()> {
    let said = Command::new(program).args(words).stdin(Stdio::null()).output();
    let said = said.map_err(|why| match why.kind() {
        io::ErrorKind::NotFound => io::Error::other("that takes systemd, which is not there"),
        _ => why,
    })?;
    if said.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&said.stderr);
    Err(io::Error::other(why.lines().next().unwrap_or("systemd would not").to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::tests::Folder;

    #[test]
    fn what_is_held_back_is_read_from_its_scope() {
        let folder = Folder::new("slow");
        let all = "fs/cgroup/user.slice/user-7.slice/user@7.service/app.slice";
        let write = |scope: &str, most: &str, pids: &str| {
            folder.write(&format!("{all}/{scope}/cpu.max"), most);
            folder.write(&format!("{all}/{scope}/cgroup.procs"), pids);
        };
        write("pulse-slow-1.scope", "25000 100000\n", "11\n12\n");
        write("pulse-slow-2.scope", "max 100000\n", "13\n");
        write("app-web.scope", "50000 100000\n", "14\n");
        let limits = limits(&folder.0, 7);
        assert_eq!((limits.len(), limits.get(&11), limits.get(&12)), (2, Some(&25), Some(&25)));
        assert!(super::limits(&folder.0, 8).is_empty());
    }

    #[test]
    fn a_process_is_let_go_only_from_a_scope_of_ours() {
        let folder = Folder::new("scope");
        folder.write("5/cgroup", "0::/user.slice/app.slice/pulse-slow-9.scope\n");
        folder.write("6/cgroup", "0::/user.slice/app.slice/app-web.scope\n");
        assert_eq!(scope(&folder.0, 5).as_deref(), Some("pulse-slow-9.scope"));
        assert_eq!((scope(&folder.0, 6), scope(&folder.0, 7)), (None, None));
    }

    #[test]
    fn systemd_is_asked_for_a_scope_with_a_limit() {
        let words = wish("pulse-slow-9.scope", &[11, 12], 50).join(" ");
        let asked = "pulse-slow-9.scope fail 3 Description s held back by pulse \
                     PIDs au 2 11 12 CPUQuotaPerSecUSec t 500000 0";
        assert!(words.ends_with(asked), "{words}");
    }

    #[test]
    fn nobody_is_held_back_in_the_place_of_one_that_is_gone() {
        let folder = Folder::new("gone");
        assert!(hold(&folder.0, &[(5, 7)], Some(50)).is_err());
        assert!(hold(&folder.0, &[(5, 7)], None).is_ok());
    }
}
