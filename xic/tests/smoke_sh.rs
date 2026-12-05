//! The verdict `scripts/smoke.sh` draws from a protocol trace.

#[path = "../src/scratch.rs"]
mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/smoke.sh");

fn verdict(name: &str, requests: &[&str]) -> String {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name);
    let log = dir.join("smoke.log");
    let lines: String = requests
        .iter()
        .map(|r| format!("[debug] protocol: {r}\n"))
        .collect();
    std::fs::write(&log, lines).unwrap();
    let output = Command::new(SCRIPT)
        .arg("--classify")
        .arg(log)
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

const MAPPED: [&str; 5] = [
    "wl_display@1.get_registry(new @2)",
    "xdg_surface@7.get_toplevel(new @8)",
    "xdg_surface@7.ack_configure(3)",
    "wl_surface@6.attach(@9, 0, 0)",
    "wl_surface@6.commit()",
];

#[test]
fn accepts_a_toplevel_that_committed_a_buffer_as_mapped() {
    assert_eq!(verdict("mapped", &MAPPED), "mapped");
}

#[test]
fn rejects_as_mapped_whatever_stops_short_of_it() {
    for (steps, name) in [
        (1, "registry"),
        (2, "toplevel"),
        (3, "acked"),
        (4, "attached"),
    ] {
        assert_eq!(verdict(name, &MAPPED[..steps]), "connected, not mapped");
    }
    // Another surface's commit, a null buffer, and events we sent.
    let other = [
        MAPPED[0],
        MAPPED[1],
        MAPPED[2],
        MAPPED[3],
        "wl_surface@11.commit()",
    ];
    assert_eq!(verdict("other", &other), "connected, not mapped");
    let null = [
        MAPPED[0],
        MAPPED[1],
        MAPPED[2],
        "wl_surface@6.attach(nil, 0, 0)",
        MAPPED[4],
    ];
    assert_eq!(verdict("null", &null), "connected, not mapped");
    let events = ["-> wl_display@1.delete_id(3)"];
    assert_eq!(verdict("events", &events), "never connected");
    assert_eq!(verdict("empty", &[]), "never connected");
}
