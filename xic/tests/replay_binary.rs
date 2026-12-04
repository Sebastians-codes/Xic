//! `xic replay` as a program. It has a test binary of its own: while a child
//! is being started it holds a copy of every descriptor, so beside tests that
//! wait for a socket to close it would keep their sockets open.

use std::process::Command;

const RECORDINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/recordings");

/// `xic replay --dump` prints what the library computes for the kept
/// recording (see `replay.rs`).
#[test]
fn the_binary_replays_and_dumps() {
    let output = Command::new(env!("CARGO_BIN_EXE_xic"))
        .args(["replay", &format!("{RECORDINGS}/session.xicrec"), "--dump"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let wanted = std::fs::read_to_string(format!("{RECORDINGS}/session.txt")).unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), wanted);
}
