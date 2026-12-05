//! `scripts/soak.sh`'s verdict on made-up runs, and what it will not start.

#[path = "../src/scratch.rs"]
mod scratch;

use std::path::Path;
use std::process::{Command, Output};

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/soak.sh");
const HEADER: &str = "seconds,phase,private_mib,fds,gpu_mib,dump_ms,errors,died,\
                      pace_shown,pace_widest_ms";

fn soak(arguments: &[&str]) -> Output {
    Command::new(SCRIPT).args(arguments).output().unwrap()
}

/// A sample at `seconds`: private memory, descriptors, and the widest gap of
/// its pacing.
fn sample(seconds: u32, phase: &str, private: u32, fds: u32, widest: u32) -> String {
    format!("{seconds},{phase},{private},{fds},80,5,0,0,300,{widest}")
}

fn row(phase: &str, private: u32, fds: u32, widest: u32) -> String {
    sample(0, phase, private, fds, widest)
}

/// The verdict on a run of twelve samples under load, `every` seconds apart,
/// the one at `at` made by `load`, between two idle ones.
fn judged(name: &str, end: String, load: impl Fn(u32) -> String) -> (bool, String) {
    spaced(name, 40, end, load)
}

fn spaced(name: &str, every: u32, end: String, load: impl Fn(u32) -> String) -> (bool, String) {
    let kept = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name);
    let mut rows = vec![HEADER.to_owned(), row("idle-start", 20, 30, 17)];
    // Each row names no time of its own: it is given one here.
    let timed = |at: u32| {
        let made = load(at);
        let rest = made.split_once(',').map_or("", |r| r.1);
        format!("{},{rest}", every * (at + 1))
    };
    rows.extend((0..12).map(timed));
    rows.push(end);
    let file = kept.join("soak.csv");
    std::fs::write(&file, rows.join("\n") + "\n").unwrap();
    let output = soak(&["--judge", file.to_str().unwrap()]);
    let text = String::from_utf8(output.stdout).unwrap();
    (output.status.success(), text)
}

fn calm() -> String {
    row("idle-end", 24, 31, 17)
}

#[test]
fn accepts_a_run_that_neither_grows_nor_stalls() {
    // Warming up in the first samples, and noise after.
    let load = |at: u32| row("load", 60 - 20 / (at + 1) + at % 3, 90 + at % 4, 34);
    let (passed, text) = judged("soak-flat", calm(), load);
    assert!(passed, "{text}");
    assert!(text.contains("soak: PASS, 12 samples"), "{text}");
}

#[test]
fn rejects_memory_or_descriptors_that_keep_growing() {
    let (passed, text) = judged("soak-memory", calm(), |at| row("load", 50 + 8 * at, 90, 17));
    assert!(!passed && text.contains("private_mib grew"), "{text}");
    let (passed, text) = judged("soak-fds", calm(), |at| row("load", 50, 90 + 3 * at, 17));
    assert!(!passed && text.contains("fds grew"), "{text}");
}

#[test]
fn the_same_rise_is_a_leak_in_minutes_and_none_over_many_hours() {
    // A MiB a sample: in eight minutes far faster than may be.
    let load = |at: u32| row("load", 50 + at, 90, 17);
    let (passed, text) = spaced("soak-fast", 40, calm(), load);
    assert!(!passed && text.contains("private_mib grew"), "{text}");
    let (passed, text) = spaced("soak-slow", 3600, calm(), load);
    assert!(passed, "{text}");
}

#[test]
fn rejects_what_is_still_held_once_all_is_closed_and_a_run_without_its_end() {
    let held = row("idle-end", 24, 44, 17);
    let (passed, text) = judged("soak-held", held, |_| row("load", 50, 90, 17));
    assert!(
        !passed && text.contains("fds idle: 30.0 at the start"),
        "{text}"
    );
    let cut = row("load", 50, 90, 17);
    let (passed, text) = judged("soak-cut", cut, |_| row("load", 50, 90, 17));
    assert!(
        !passed && text.contains("did not reach its idle end"),
        "{text}"
    );
}

#[test]
fn rejects_a_stall() {
    let load = |at: u32| row("load", 50, 90, if at == 7 { 900 } else { 17 });
    let (passed, text) = judged("soak-stall", calm(), load);
    assert!(!passed && text.contains("stalled for 900 ms"), "{text}");
}

#[test]
fn rejects_a_length_that_is_none() {
    for hours in ["0", "0.0", "two", "-1"] {
        let output = soak(&[hours]);
        assert_eq!(output.status.code(), Some(2), "{hours}");
    }
}
