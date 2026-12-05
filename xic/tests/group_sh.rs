//! `in_group` of `scripts/lib.sh`, which the checks that start compositors
//! run them with: nothing of a run outlives it, whether or not its processes
//! can be told by their environment. It starts processes, and so has a file
//! of its own.

#[path = "../src/scratch.rs"]
mod scratch;

use std::path::Path;
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

use scratch::Scratch;

const LIBRARY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/lib.sh");

/// A driver that dies leaving a program behind which ignores `TERM` and
/// carries no environment, as a compositor does one nobody can read.
const DRIVER: &str = r#"env -i sh -c 'trap "" TERM; echo $$ >"$0.part"; mv "$0.part" "$0"
    exec sleep 600' "$1" &
while [ ! -e "$1" ]; do sleep 0.01; done
exit "$2""#;

fn alive(pid: &str) -> bool {
    let state = std::fs::read_to_string(format!("/proc/{pid}/stat"));
    state.is_ok_and(|s| {
        !s.rsplit(')')
            .next()
            .unwrap_or("")
            .trim_start()
            .starts_with('Z')
    })
}

/// Runs the driver, ending with `status`, as a check does.
fn run(name: &str, status: &str) -> (ExitStatus, String) {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name);
    let left = dir.join("left");
    let script = format!("set -euo pipefail; source {LIBRARY}; in_group 20 bash -c \"$@\"");
    let ended = Command::new("bash")
        .args(["-c", &script, "check", DRIVER, "driver"])
        .arg(&left)
        .arg(status)
        .status()
        .unwrap();
    (ended, std::fs::read_to_string(left).unwrap())
}

#[test]
fn what_a_dead_driver_leaves_is_killed_though_it_ignores_asking() {
    let (ended, left) = run("group-left", "3");
    assert_eq!(ended.code(), Some(3), "the driver's own status");
    let start = Instant::now();
    while alive(left.trim()) {
        assert!(start.elapsed() < Duration::from_secs(1), "still there");
        std::thread::yield_now();
    }
}

#[test]
fn an_interrupted_check_takes_its_group_with_it() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "group-stopped");
    let left = dir.join("left");
    let script = format!(
        "set -euo pipefail; source {LIBRARY}; trap end_group EXIT; trap 'exit 130' INT TERM
        in_group 20 bash -c \"$@\""
    );
    // The same driver, but one that goes on.
    let driver = DRIVER.replace("exit \"$2\"", "exec sleep 600");
    let mut check = Command::new("bash")
        .args(["-c", &script, "check", &driver, "driver"])
        .arg(&left)
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !left.exists() {
        assert!(start.elapsed() < Duration::from_secs(2), "never started");
        std::thread::yield_now();
    }
    let asked = Command::new("kill").arg(check.id().to_string()).status();
    assert!(asked.unwrap().success());
    while check.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(6), "the check hangs");
        std::thread::yield_now();
    }
    let left = std::fs::read_to_string(left).unwrap();
    while alive(left.trim()) {
        assert!(start.elapsed() < Duration::from_secs(6), "still there");
        std::thread::yield_now();
    }
}
