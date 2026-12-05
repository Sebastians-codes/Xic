//! What `scripts/tty-run.sh` runs, with a script standing in for xic.

#[path = "../src/scratch.rs"]
mod scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/tty-run.sh");

/// An xic that notes how it was run, opens "its socket", waits for the client
/// to come and fails.
const XIC: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo "$* direct=${XIC_TTY_DIRECT:-no}" >>"$dir/runs"
[ "$1" = vt-restore ] && exit 0
echo "info: clients can connect with WAYLAND_DISPLAY=wayland-7" >&2
tries=0
while [ ! -s "$dir/client" ] && [ $tries -lt 100 ]; do sleep 0.02; tries=$((tries + 1)); done
exit 3
"#;

fn run(dir: &Path, tty: &str) -> Output {
    run_with(dir, tty, None)
}

/// With `XIC_TTY_DIRECT` set to `direct`, if any.
fn run_with(dir: &Path, tty: &str, direct: Option<&str>) -> Output {
    let xic = dir.join("xic");
    fs::write(&xic, XIC).unwrap();
    fs::set_permissions(&xic, fs::Permissions::from_mode(0o755)).unwrap();
    let client = format!(
        "echo \"$WAYLAND_DISPLAY\" >'{}'",
        dir.join("client").display()
    );
    let mut command = Command::new(SCRIPT);
    match direct {
        Some(value) => command.env("XIC_TTY_DIRECT", value),
        None => command.env_remove("XIC_TTY_DIRECT"),
    };
    command
        .env("XIC_TTY_NAME", tty)
        .env("XIC_TTY_BINARY", &xic)
        .env("XIC_TTY_LOG", dir.join("log"))
        .env("XIC_TTY_CLIENT", client)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap_or_default()
}

#[test]
fn accepts_a_virtual_terminal_and_gives_it_back_though_xic_failed() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "tty-run");
    let output = run(&dir, "/dev/tty3");
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert_eq!(
        read(&dir, "runs"),
        "--backend tty direct=no\nvt-restore direct=no\n",
        "logind gives the card and the keyboard"
    );
    assert_eq!(read(&dir, "client"), "wayland-7\n");
    assert!(read(&dir, "log").contains("clients can connect"));
}

#[test]
fn opens_the_card_itself_only_when_asked() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "tty-direct");
    let output = run_with(&dir, "/dev/tty3", Some("1"));
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(read(&dir, "runs").starts_with("--backend tty direct=1\n"));
}

#[test]
fn rejects_a_terminal_that_is_no_virtual_one() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "tty-refused");
    let output = run(&dir, "/dev/pts/4");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(read(&dir, "runs"), "");
}
