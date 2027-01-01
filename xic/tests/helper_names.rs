//! What xic's own helpers are called where programs are listed: each is the
//! same binary run again through a path that is no name. Alone in its file,
//! since a started process shares the test's descriptors until it is running.

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// What the kernel calls a helper that waits for its input.
#[test]
fn a_helper_is_called_after_what_it_does_and_not_after_the_path_it_was_started_by() {
    // `xic shot` reads its pixels before anything else.
    let words = ["shot", "8", "4", "0", "0", "8", "4"];
    let mut child = Command::new(env!("CARGO_BIN_EXE_xic"))
        .args(words)
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let comm = format!("/proc/{}/comm", child.id());
    let called = loop {
        let called = fs::read_to_string(&comm).unwrap();
        if called == "xic-shot\n" || start.elapsed() > Duration::from_secs(2) {
            break called;
        }
        std::thread::yield_now();
    };
    let mut input = child.stdin.take().unwrap();
    let _ = input.write_all(&[0]);
    drop(input);
    let _ = child.wait();
    assert_eq!(called, "xic-shot\n");
}
