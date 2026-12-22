//! The terminal's bind: which program it opens, and which one where that does
//! not start. Its command runs in a shell with stand-ins for all of them.

mod client;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use client::scratch;
use xic::config;
use xic::input::bindings::Spawn;

/// A program written while another test forks could not be run yet.
static ALONE: Mutex<()> = Mutex::new(());

/// The terminals tried, in order, where only those named are there and each
/// ends at once with the status said.
fn tried(terminals: &[(&str, i32)]) -> String {
    let _alone = ALONE.lock().unwrap_or_else(|held| held.into_inner());
    let dir = scratch("term");
    let ran = dir.join("ran");
    for (name, status) in terminals {
        let path = dir.join(name);
        let script = format!(
            "#!/bin/sh\necho {name} >>'{}'\nexit {status}\n",
            ran.display()
        );
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    symlink("/usr/bin/date", dir.join("date")).unwrap();
    let [_, flag, script] = config::command(Spawn::Terminal) else {
        panic!("not a shell's command");
    };
    let mut shell = Command::new("/bin/sh");
    shell.args([flag, script]).env_clear();
    shell
        .env("PATH", dir.as_os_str())
        .env("HOME", dir.join("home"));
    shell.stderr(Stdio::null()).status().unwrap();
    let ran = fs::read_to_string(ran).unwrap_or_default();
    ran.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn accepts_hyq_and_opens_no_other() {
    assert_eq!(tried(&[("hyq", 0), ("ghostty", 0), ("foot", 0)]), "hyq");
}

#[test]
fn rejects_a_terminal_missing_or_failing_at_once_for_the_next() {
    let hyq_fails = [("hyq", 1), ("ghostty", 0), ("foot", 0)];
    assert_eq!(tried(&hyq_fails), "hyq ghostty");
    assert_eq!(tried(&[("ghostty", 1), ("foot", 0)]), "ghostty foot");
}
