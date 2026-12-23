//! The scripts that start a nested xic leave the live session behind: what
//! names it, or belongs to its login, reaches nothing they start. Each runs
//! with stand-ins that note their environment.

mod script_home;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use script_home::{Scratch, fresh, program};

/// What xic gives the programs of the live session.
const LIVE: [&str; 4] = [
    "XIC_SOCKET",
    "XIC_LIVE",
    "XIC_READY_MARK",
    "XIC_LOCK_AT_START",
];

/// Stand-ins on the `PATH` for `tools`, and a `cargo` that builds nothing.
fn stubs(dir: &Path, tools: &[&str]) {
    for tool in tools {
        program(&dir.join("bin").join(tool), "true");
    }
    let metadata = format!(
        "[ \"$1\" = metadata ] && echo '{{\"target_directory\":\"{}\"}}'; true",
        dir.join("target").display()
    );
    program(&dir.join("bin/cargo"), &metadata);
}

fn noting(dir: &Path) -> String {
    format!("env >>'{}'", dir.join("seen").display())
}

/// Runs `script` as from a terminal of the live session, and checks what its
/// stand-ins saw.
fn run(dir: &Scratch, script: &str, args: &[&str], envs: &[(&str, &str)]) {
    let path = format!("{}:/usr/bin:/bin", dir.join("bin").display());
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("scripts")
        .join(script);
    let mut command = Command::new(script);
    for name in LIVE {
        command.env(name, "the-live-session");
    }
    let output = command
        .args(args)
        .env("PATH", path)
        .env("HOME", &**dir)
        .env("XDG_RUNTIME_DIR", &**dir)
        .env("WAYLAND_DISPLAY", "wayland-9")
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let seen = fs::read_to_string(dir.join("seen")).unwrap_or_default();
    assert!(seen.contains("PATH="), "nothing was started: {output:?}");
    for name in LIVE {
        let line = format!("{name}=the-live-session");
        assert!(!seen.contains(&line), "{line} was passed on");
    }
    let none = seen.lines().any(|line| line == "XIC_REOPEN_FILE=");
    assert!(none, "it may take the note of the user's windows");
}

#[test]
fn the_end_to_end_check_drops_the_live_session() {
    let dir = fresh("vars-e2e");
    let tools = "kwin_wayland ghostty foot python3 xwayland-satellite glxgears wl-paste";
    stubs(&dir, &tools.split(' ').collect::<Vec<_>>());
    program(&dir.join("bin/dbus-run-session"), &noting(&dir));
    run(&dir, "e2e.sh", &[], &[]);
}

#[test]
fn the_smoke_list_drops_the_live_session() {
    let dir = fresh("vars-smoke");
    stubs(&dir, &["foot"]);
    program(&dir.join("target/debug/xic"), &noting(&dir));
    run(&dir, "smoke.sh", &["foot"], &[]);
}

#[test]
fn the_development_loop_drops_the_live_session() {
    let dir = fresh("vars-dev");
    stubs(&dir, &[]);
    program(&dir.join("target/debug/xic"), &noting(&dir));
    program(&dir.join("target/debug/xic-watch"), "sleep 0.2");
    run(&dir, "dev.sh", &[], &[("XIC_DEV_CLIENTS", "")]);
}

#[test]
fn a_run_on_a_terminal_drops_the_live_session() {
    let dir = fresh("vars-tty");
    stubs(&dir, &[]);
    let xic = dir.join("xic");
    program(&xic, &noting(&dir));
    let log = dir.join("log");
    let envs = [
        ("XIC_TTY_NAME", "/dev/tty3"),
        ("XIC_TTY_BINARY", xic.to_str().unwrap()),
        ("XIC_TTY_LOG", log.to_str().unwrap()),
        ("XIC_TTY_CLIENT", ""),
        ("XIC_TTY_TIMEOUT", "0"),
    ];
    run(&dir, "tty-run.sh", &[], &envs);
}
