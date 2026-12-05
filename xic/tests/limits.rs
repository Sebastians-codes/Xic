//! xic raises its own descriptor limit, and the programs it starts are given
//! the one it was started with.

mod client;

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use xic::backend::child::Child;
use xic::backend::limits;
use xic::backend::spawn::Spawner;

fn soft() -> u64 {
    let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
    let line = limits.lines().find(|l| l.starts_with("Max open files"));
    let word = line.unwrap().split_whitespace().nth(3).unwrap();
    word.parse().unwrap()
}

/// What the file at `path` says, once it is there.
fn once_said(path: &Path) -> String {
    let start = Instant::now();
    while !path.exists() {
        assert!(start.elapsed().as_secs() < 2, "never said");
        std::thread::yield_now();
    }
    std::fs::read_to_string(path).unwrap().trim().to_owned()
}

#[test]
fn accepts_more_descriptors_for_ourselves_and_rejects_them_for_what_we_start() {
    let started_with = soft();
    limits::raise_descriptors().unwrap();
    assert!(soft() >= started_with);
    let scratch = client::scratch("limits");
    // Asked at once, and of what it starts in turn: neither may see ours.
    let script = "sh -c 'ulimit -n' >\"$0.part\" && mv \"$0.part\" \"$0\"";

    let watched = scratch.join("watched");
    let mut command = Command::new("sh");
    command.args(["-c", script]).arg(&watched);
    assert!(Child::spawn(command).unwrap().reap().unwrap().success());
    assert_eq!(once_said(&watched), started_with.to_string());

    let detached = scratch.join("detached");
    let argv = ["sh", "-c", script, detached.to_str().unwrap()];
    let shell = Spawner::Run.start(&argv, |_| {}).unwrap();
    assert!(shell.expect("a shell").reap().unwrap().success());
    assert_eq!(once_said(&detached), started_with.to_string());
}
