//! `scripts/mem.sh` against a made-up `/proc` and the real one.

#[path = "../src/scratch.rs"]
mod scratch;

use std::path::Path;
use std::process::{Command, Output};

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/mem.sh");

fn run(proc: &Path, pid: &str) -> Output {
    Command::new(SCRIPT)
        .arg(pid)
        .env("XIC_PROC", proc)
        .output()
        .unwrap()
}

/// A `/proc` holding one process, 123, with this rollup.
fn fake(name: &str, rollup: &str) -> Scratch {
    let proc = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name);
    std::fs::create_dir_all(proc.join("123")).unwrap();
    std::fs::write(proc.join("123/smaps_rollup"), rollup).unwrap();
    proc
}

#[test]
fn accepts_a_process_and_adds_up_only_private_lines() {
    let proc = fake(
        "mem-sum",
        "00400000-7fff [rollup]\nRss: 90000 kB\nShared_Clean: 50000 kB\n\
         Private_Clean: 1000 kB\nPrivate_Dirty: 2072 kB\nPrivate_Hugetlb: 0 kB\n",
    );
    let output = run(&proc, "123");
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Private total: 3072 kB (3.0 MiB)"), "{text}");
    assert!(!text.contains("Rss"));
}

#[test]
fn rejects_a_missing_process_a_non_pid_and_an_empty_rollup() {
    let proc = fake("mem-empty", "Rss: 4 kB\n");
    let around = proc.file_name().unwrap().to_str().unwrap();
    let around = format!("../{around}/123");
    for pid in ["999", &around, "123"] {
        assert!(!run(&proc, pid).status.success(), "{pid}");
    }
}

#[test]
fn reads_the_real_proc() {
    let output = run(Path::new("/proc"), &std::process::id().to_string());
    assert!(output.status.success());
}
