//! Stand-ins for the tests of the scripts: homes of their own, programs that
//! note being run, and a login in one.

// Each test binary uses its part.
#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod checkout;
#[path = "../../src/scratch.rs"]
mod scratch;

pub use scratch::Scratch;

/// The repo xic is in.
pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

pub fn fresh(name: &str) -> Scratch {
    Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name)
}

pub fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A stand-in program that runs `body`.
pub fn program(path: &Path, body: &str) {
    write(path, &format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// What a command said, and whether it succeeded.
pub fn said(command: &mut Command) -> (String, bool) {
    let output = command.output().expect("it runs");
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (text, output.status.success())
}

/// A login: the session script in a home where `niri-session`, xic and xiq are
/// stand-ins that note being run.
pub struct Login {
    pub home: Scratch,
}

impl Login {
    /// `xic` is what the stand-in does after noting how it was started.
    pub fn new(name: &str, xic: &str) -> Login {
        let home = fresh(name);
        let ran = home.join("ran");
        let note = |what: &str| format!("echo \"{what}\" >>{}", ran.display());
        program(&home.join("stubs/niri-session"), &note("niri-session $*"));
        let started = note("xic $* lock=$XIC_LOCK_AT_START type=$XDG_SESSION_TYPE");
        let body = format!("[ \"$1\" = vt-restore ] && exit 0\n{started}\n{xic}");
        program(&home.join(".local/bin/xic"), &body);
        program(&home.join(".local/bin/xiq"), "true");
        // Never the real ones: they would act on whoever runs the tests.
        bus_stubs(&home);
        Login { home }
    }

    pub fn pick(&self, session: &str) {
        write(&self.home.join(".local/state/xiq/session"), session);
    }

    /// Logs in; what was run, in order.
    pub fn log_in(&self, fail_seconds: &str) -> Vec<String> {
        let path = format!("{}:/usr/bin:/bin", self.home.join("stubs").display());
        let mut command = Command::new("sh");
        command
            .arg(repo().join("scripts/xic-session.sh"))
            .env_clear()
            .env("HOME", &*self.home)
            .env("PATH", path)
            .env("XIC_FAIL_SECONDS", fail_seconds);
        let _ = command.output().expect("it runs");
        let ran = fs::read_to_string(self.home.join("ran")).unwrap_or_default();
        ran.lines().map(str::to_owned).collect()
    }
}

pub const XIC: &str = "xic --backend tty lock=1 type=wayland";

/// A home with stand-ins for `systemctl` and the D-Bus tool that note being
/// run; what they noted, in order.
pub fn bus_stubs(home: &Path) {
    for name in ["systemctl", "dbus-update-activation-environment"] {
        let ran = home.join("bus");
        let note = format!("echo \"{name} $*\" >>{}", ran.display());
        program(&home.join("stubs").join(name), &note);
    }
}

pub fn bus_ran(home: &Path) -> Vec<String> {
    let ran = fs::read_to_string(home.join("bus")).unwrap_or_default();
    ran.lines().map(str::to_owned).collect()
}
