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
    let client = format!(
        "echo \"$WAYLAND_DISPLAY\" >'{}'",
        dir.join("client").display()
    );
    let envs: Vec<_> = direct.map(|v| ("XIC_TTY_DIRECT", v)).into_iter().collect();
    start(dir, XIC, tty, &client, &envs)
}

/// Runs the script on `tty` with `xic` standing in, the client and what else
/// of the environment is given.
fn start(dir: &Path, xic: &str, tty: &str, client: &str, envs: &[(&str, &str)]) -> Output {
    let binary = dir.join("xic");
    fs::write(&binary, xic).unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = Command::new(SCRIPT);
    for name in ["XIC_TTY_DIRECT", "XIC_TTY_TIMEOUT", "XIC_TTY_GRACE"] {
        command.env_remove(name);
    }
    command
        .envs(envs.iter().copied())
        .env("XIC_TTY_NAME", tty)
        .env("XIC_TTY_BINARY", &binary)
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

/// An xic that stays: asked to end it does as `on_term` says. It gives up after
/// ten seconds or more, so that a broken script fails a test and does not hang
/// it.
fn staying(on_term: &str) -> String {
    format!(
        r#"#!/bin/sh
dir=$(dirname "$0")
echo "$*" >>"$dir/runs"
[ "$1" = vt-restore ] && exit 0
trap {on_term} TERM
: >"$dir/ready"
tries=0
while [ $tries -lt 500 ]; do sleep 0.02; tries=$((tries + 1)); done
exit 9
"#
    )
}

/// Runs `xic` under the script with a watchdog of these seconds.
fn watched(dir: &Path, xic: &str, timeout: &str) -> Output {
    let envs = [("XIC_TTY_TIMEOUT", timeout), ("XIC_TTY_GRACE", "0.1")];
    start(dir, xic, "/dev/tty3", "", &envs)
}

/// Stands in for `sleep`, so that the watchdog's two waits end when something
/// has happened, however loaded the machine is: its time (7) once xic can be
/// asked to end, its grace (9) once xic has been asked and stayed, which the
/// file `stayed` says. Any other sleep is a real one. Like `staying`, it gives
/// up after ten seconds or more, so that none is left behind.
const SLEEP: &str = r#"#!/bin/sh
dir=$(dirname "$0")
case $1 in
    7) awaited=ready ;;
    9) awaited=stayed ;;
    *) exec /bin/sleep "$@" ;;
esac
tries=0
while [ ! -e "$dir/$awaited" ] && [ $tries -lt 500 ]; do /bin/sleep 0.02; tries=$((tries + 1)); done
"#;

/// Runs `xic` under the script with a watchdog whose waits are `SLEEP`'s.
fn asked_by_watchdog(dir: &Path, xic: &str) -> Output {
    let sleep = dir.join("sleep");
    fs::write(&sleep, SLEEP).unwrap();
    fs::set_permissions(&sleep, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let envs = [
        ("PATH", path.as_str()),
        ("XIC_TTY_TIMEOUT", "7"),
        ("XIC_TTY_GRACE", "9"),
    ];
    start(dir, xic, "/dev/tty3", "", &envs)
}

#[test]
fn a_watchdog_asks_xic_to_end_after_its_time_and_the_terminal_comes_back() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "tty-timeout");
    // It ends when asked, so its grace never runs out.
    let xic = staying(r#"'echo asked >>"$dir/runs"; exit 0'"#);
    let output = asked_by_watchdog(&dir, &xic);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(read(&dir, "runs"), "--backend tty\nasked\nvt-restore\n");
    assert!(read(&dir, "log").contains("asking xic to end"));
}

#[test]
fn a_watchdog_kills_an_xic_that_does_not_end_when_asked() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "tty-hung");
    let xic = staying(r#"'echo asked >>"$dir/runs"; : >"$dir/stayed"'"#);
    let output = asked_by_watchdog(&dir, &xic);
    assert_eq!(output.status.code(), Some(137), "{output:?}");
    assert_eq!(read(&dir, "runs"), "--backend tty\nasked\nvt-restore\n");
    assert!(read(&dir, "log").contains("killing it"));
}

#[test]
fn a_watchdog_leaves_an_xic_that_ends_in_time_alone() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "tty-in-time");
    let xic = "#!/bin/sh\necho \"$*\" >>\"$(dirname \"$0\")/runs\"\nexit 0\n";
    // Waiting the watchdog out would hit this test's time limit.
    let output = watched(&dir, xic, "600");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(read(&dir, "runs"), "--backend tty\nvt-restore\n");
    assert!(!read(&dir, "log").contains("asking"));
}

#[test]
fn a_run_is_watched_for_two_minutes_unless_told_otherwise() {
    let xic = "#!/bin/sh\nexit 0\n";
    let said = |name, envs: &[(&str, &str)]| {
        let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name);
        let output = start(&dir, xic, "/dev/tty3", "", envs);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        read(&dir, "log")
    };
    assert!(said("tty-default", &[]).contains("ended after 120 s"));
    let off = said("tty-off", &[("XIC_TTY_TIMEOUT", "0")]);
    assert!(!off.contains("ended after"), "{off}");
}

#[test]
fn rejects_a_time_that_is_no_number_of_seconds_before_anything_runs() {
    for wrong in ["soon", "0.0", "-1", "1m"] {
        let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "tty-wrong");
        let output = watched(&dir, &staying("''"), wrong);
        assert_eq!(output.status.code(), Some(1), "{wrong}: {output:?}");
        assert_eq!(read(&dir, "runs"), "", "{wrong}");
    }
}
