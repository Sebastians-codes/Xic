//! What `scripts/latency-tty.sh` does when it cannot measure: off a virtual
//! terminal, and when tty-run.sh refuses to start xic. Stand-ins for cargo
//! and python note whether anything was built or reported.

#[path = "../src/scratch.rs"]
mod scratch;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/latency-tty.sh");

fn stand_in(dir: &Path, name: &str, body: &str) {
    let path = dir.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the script on `tty` with stand-ins first on the path, Enter typed,
/// and what else of the environment is given.
fn run(dir: &Path, tty: &str, envs: &[(&str, &str)]) -> Output {
    fs::create_dir_all(dir.join("bin")).unwrap();
    let marks = dir.display();
    let target = dir.join("target");
    stand_in(
        dir,
        "cargo",
        &format!(
            "echo \"$*\" >>'{marks}/cargo'\n\
             [ \"$1\" = metadata ] && echo '{{\"target_directory\":\"{}\"}}'\nexit 0",
            target.display()
        ),
    );
    stand_in(dir, "python3", &format!("echo \"$*\" >>'{marks}/python'"));
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let mut command = Command::new(SCRIPT);
    for name in [
        "XIC_TTY_TIMEOUT",
        "XIC_TTY_GRACE",
        "XIC_TTY_LOG",
        "XIC_TTY_CLIENT",
    ] {
        command.env_remove(name);
    }
    let mut child = command
        .envs(envs.iter().copied())
        .env("XIC_TTY_NAME", tty)
        .env("PATH", path)
        .env("XDG_RUNTIME_DIR", dir)
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Enter, for the one prompt; a script that does not ask ignores it.
    let _ = child.stdin.take().unwrap().write_all(b"\n");
    child.wait_with_output().unwrap()
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap_or_default()
}

#[test]
fn rejects_a_terminal_that_is_no_virtual_one_before_building() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "latency-tty-pts");
    let output = run(&dir, "/dev/pts/4", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("log in on a virtual terminal"), "{said}");
    assert_eq!(read(&dir, "cargo"), "", "nothing built");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Press Enter"));
}

#[test]
fn ends_with_tty_runs_status_and_no_report_when_it_started_no_xic() {
    let dir = Scratch::under(
        Path::new(env!("CARGO_TARGET_TMPDIR")),
        "latency-tty-refused",
    );
    // tty-run.sh refuses a grace that is no number, before writing its log.
    let output = run(&dir, "/dev/tty3", &[("XIC_TTY_GRACE", "soon")]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("did not start xic"), "{said}");
    assert_eq!(read(&dir, "python"), "", "no report");
    assert!(!dir.join("cache/xic/latency-tty").exists(), "nothing kept");
}

#[test]
fn accepts_a_virtual_terminal_and_builds_first() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "latency-tty-vt");
    let output = run(&dir, "/dev/tty3", &[("XIC_TTY_GRACE", "soon")]);
    assert!(read(&dir, "cargo").contains("build --release --bin xic --bin xic-bench"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Press Enter"));
}
