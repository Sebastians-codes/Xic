//! What `scripts/frames-tty.sh` does around `tty-run.sh`, with scripts
//! standing in for xic, gamescope and vkcube.

#[path = "../src/scratch.rs"]
mod scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/frames-tty.sh");

/// An xic that says where clients connect and ends at once; asked to give
/// the terminal back, it does nothing.
const XIC: &str = "#!/bin/sh\n[ \"$1\" = vt-restore ] && exit 0\n\
    echo 'info: clients can connect with WAYLAND_DISPLAY=wayland-7' >&2\nexit 3\n";

fn tool(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the script as if on `tty`, its log in `dir`.
fn run(dir: &Path, tty: &str) -> Output {
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    for name in ["gamescope", "vkcube"] {
        tool(&bin, name, "#!/bin/sh\nexit 0\n");
    }
    tool(dir, "xic", XIC);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut command = Command::new(SCRIPT);
    for name in [
        "XIC_TTY_DIRECT",
        "XIC_TTY_TIMEOUT",
        "XIC_TTY_GRACE",
        "XIC_TTY_CLIENT",
    ] {
        command.env_remove(name);
    }
    command
        .env("PATH", path)
        .env("XIC_TTY_NAME", tty)
        .env("XIC_TTY_BINARY", dir.join("xic"))
        .env("XIC_TTY_LOG", dir.join("log"))
        .env("XIC_FRAMES_SECONDS", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn rejects_a_terminal_that_is_no_virtual_one_with_tty_runs_status_and_no_report() {
    // No log at all, and one an earlier run left, which is no report of
    // this one.
    for earlier in [None, Some("[debug] frames: frame 1 0\n")] {
        let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "frames-tty-refused");
        if let Some(text) = earlier {
            fs::write(dir.join("log"), text).unwrap();
        }
        let output = run(&dir, "/dev/pts/4");
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{said}");
        assert!(said.contains("virtual terminal"), "{said}");
        assert!(!said.contains("Traceback"), "{said}");
        for name in ["log", "log.report", "log.phases", "log.sched"] {
            assert!(!dir.join(name).exists(), "{name} is left");
        }
    }
}

#[test]
fn accepts_a_virtual_terminal_and_reports_on_the_log_with_xics_status() {
    let dir = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), "frames-tty-ran");
    let output = run(&dir, "/dev/tty3");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "{said}");
    assert!(!said.contains("Traceback"), "{said}");
    assert!(dir.join("log.report").exists(), "{said}");
}
