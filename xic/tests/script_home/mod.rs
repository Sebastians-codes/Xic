//! Stand-ins for the tests of the scripts: homes of their own, programs that
//! note being run, and a login on tty1 in one.

// Each test binary uses its part.
#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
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

/// A login on tty1: the profile in a home where `uwsm`, `niri-session`, xic
/// and xiq are stand-ins that note being run.
pub struct Login {
    pub home: Scratch,
}

impl Login {
    /// `xic` is what the stand-in does after noting how it was started.
    pub fn new(name: &str, xic: &str) -> Login {
        let home = fresh(name);
        let ran = home.join("ran");
        let note = |what: &str| format!("echo \"{what}\" >>{}", ran.display());
        let uwsm = format!("[ \"$1\" = check ] && exit 0; {}", note("uwsm $*"));
        program(&home.join("stubs/uwsm"), &uwsm);
        program(&home.join("stubs/niri-session"), &note("niri-session $*"));
        let started = note("xic $* lock=$XIC_LOCK_AT_START type=$XDG_SESSION_TYPE");
        let body = format!("[ \"$1\" = vt-restore ] && exit 0\n{started}\n{xic}");
        program(&home.join(".local/bin/xic"), &body);
        program(&home.join(".local/bin/xiq"), "true");
        let scripts = home.join(".config/fedup/scripts");
        fs::create_dir_all(&scripts).unwrap();
        for script in ["xic-session.sh", "xic-environment.sh"] {
            symlink(repo().join("scripts").join(script), scripts.join(script)).unwrap();
        }
        // Never the real ones: they would act on whoever runs the tests.
        bus_stubs(&home);
        Login { home }
    }

    pub fn pick(&self, session: &str) {
        write(&self.home.join(".local/state/xiq/session"), session);
    }

    /// Logs in; what was run, in order, a shell at the end included.
    pub fn log_in(&self, fail_seconds: &str) -> Vec<String> {
        let profile = repo().join("dotfiles/zsh/.zprofile");
        self.log_in_with(&profile, "", fail_seconds)
    }

    /// Logs in on `tty` where tty1 does so by itself, without a password.
    pub fn log_in_on(&self, tty: &str) -> Vec<String> {
        let profile = repo().join("dotfiles/zsh/.zprofile");
        let profile = fs::read_to_string(profile).unwrap();
        let conf = self.home.join("autologin.conf");
        write(&conf, "");
        let ours = self.home.join("zprofile");
        let named = "/etc/systemd/system/getty@tty1.service.d/autologin.conf";
        write(&ours, &profile.replace(named, conf.to_str().unwrap()));
        self.log_in_with(&ours, &format!("TTY={tty}; "), "0")
    }

    fn log_in_with(&self, profile: &Path, first: &str, fail_seconds: &str) -> Vec<String> {
        let path = format!("{}:/usr/bin:/bin", self.home.join("stubs").display());
        // The login shell is zsh; without it, what it shares with sh.
        let zsh = Path::new("/usr/bin/zsh");
        let mut command = match zsh.exists() {
            true => Command::new(zsh),
            false => Command::new("sh"),
        };
        if zsh.exists() {
            command.arg("-f");
        }
        let script = format!("{first}. \"$0\"; echo shell >>\"$HOME/ran\"");
        command.args(["-c", &script]).arg(profile);
        command
            .env_clear()
            .env("HOME", &*self.home)
            .env("PATH", path);
        command.env("XIC_FAIL_SECONDS", fail_seconds);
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
