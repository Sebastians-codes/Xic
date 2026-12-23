//! What an install keeps for going back (`scripts/xic-back.sh`), and going
//! back, with a session of stand-ins that run.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

mod script_home;

use script_home::checkout::*;
use script_home::*;

/// xic or xiq, as the last 16 bytes of its file say: "xic 0123456789ab". Run
/// as xic it starts the xiq beside it, again when that ends unless there is a
/// file `no-bar`, and as one with a capability does not let its user see its
/// binary. Both run until xic is killed.
const STAND_IN: &str = r#"
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/wait.h>
#include <unistd.h>
int main(int count, char **given) {
    char says[17] = "", bar[4096], none[4096];
    int file = open("/proc/self/exe", O_RDONLY);
    lseek(file, -16, SEEK_END);
    if (read(file, says, 16) != 16) return 1;
    if (count > 1 && !strcmp(given[1], "--version")) return puts(says) < 0;
    if (!strncmp(says, "xic ", 4)) {
        snprintf(bar, sizeof bar, "%s", given[0]);
        strcpy(strrchr(bar, '/'), "/xiq");
        snprintf(none, sizeof none, "%s", given[0]);
        strcpy(strrchr(none, '/'), "/no-bar");
        prctl(PR_SET_DUMPABLE, 0);
        while (access(none, F_OK)) {
            if (!fork()) {
                prctl(PR_SET_PDEATHSIG, SIGKILL);
                execl(bar, bar, (char *)0);
                _exit(1);
            }
            wait(0);
        }
    } else {
        puts("up");
        fflush(stdout);
    }
    for (;;) pause();
}
"#;

/// A xic of the home that runs, and its bar; both end with this.
struct Running(Child, BufReader<ChildStdout>);

impl Running {
    /// Once its bar is up.
    fn start(home: &Path, arguments: &[&str]) -> Running {
        let mut command = Command::new(home.join(".local/bin/xic"));
        command.args(arguments).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let said = BufReader::new(child.stdout.take().unwrap());
        let mut running = Running(child, said);
        running.bar_is_up();
        running
    }

    fn bar_is_up(&mut self) {
        let mut line = String::new();
        self.1.read_line(&mut line).unwrap();
        assert_eq!(line, "up\n");
    }

    /// The session a login on `day` starts, both `version`. Its log has the
    /// bar's line mixed with one of xic, as the two write to it at once.
    fn session(home: &Path, day: u32, version: &str) -> Running {
        let log = format!(
            "[info] xic: xic {version}\n\
             [info] xiq xic::backend::screencast::service{version}: \n\
             answering for screen sharing and screenshots\n"
        );
        log_of(home, day, &log);
        Running::start(home, &["--backend", "tty"])
    }

    fn end_bar(&self) {
        let xic = self.0.id().to_string();
        let killed = Command::new("pkill").args(["-KILL", "-P", &xic]).status();
        assert!(killed.unwrap().success());
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn log_of(home: &Path, day: u32, text: &str) {
    let log = format!(".local/state/xic/session-202601{day:02}-000000.log");
    write(&home.join(log), text);
}

/// A home with `a` installed, and a cargo that installs what `next` says.
fn updating(name: &str) -> (Scratch, Scratch) {
    let root = checkout(name);
    let home = fresh(&format!("{name}-home"));
    let (source, stand_in) = (home.join("stand-in.c"), home.join("stand-in"));
    write(&source, STAND_IN);
    let mut compiler = Command::new("cc");
    assert!(said(compiler.arg("-o").arg(&stand_in).arg(&source)).1);
    let cargo = format!(
        "[ \"$1\" = install ] || exit 0\n\
         mkdir -p {bin} && cd {bin} || exit\n\
         {{ cat {stand_in}; printf '%s %s' \"$5\" \"$(cat {next})\"; }} >.new\n\
         chmod +x .new && mv -f .new \"$5\"",
        next = home.join("next").display(),
        bin = home.join(".local/bin").display(),
        stand_in = stand_in.display(),
    );
    program(&home.join(".cargo/bin/cargo"), &cargo);
    program(&home.join("stubs/getcap"), "echo \"$1 cap_sys_nice=ep\"");
    program(&home.join("stubs/sudo"), "true");
    write(&home.join("next"), "aaaaaaaaaaaa");
    for name in ["xic", "xiq"] {
        let mut install = Command::new(home.join(".cargo/bin/cargo"));
        assert!(said(install.args(["install", "", "", "", name])).1);
    }
    (root, home)
}

fn update(root: &Path, home: &Path, to: &str) {
    write(&home.join("next"), to);
    for name in ["xiq", "xic"] {
        assert!(install(root, home, &[name]), "{name}");
    }
}

/// What xic and xiq in `~/.local/bin` say they are, with `suffix`.
fn installed(home: &Path, suffix: &str) -> [String; 2] {
    ["xic", "xiq"].map(|name| {
        let file = home.join(".local/bin").join(format!("{name}{suffix}"));
        let (text, _) = said(Command::new(file).arg("--version"));
        text.split(' ').next_back().unwrap().to_owned()
    })
}

#[test]
fn the_pair_in_use_is_kept_and_not_one_that_was_never_tried() {
    let (root, home) = updating("kept");
    let session = Running::session(&home, 1, "aaaaaaaaaaaa");
    update(&root, &home, "bbbbbbbbbbbb");
    assert_eq!(installed(&home, ""), ["bbbbbbbbbbbb"; 2]);
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    // Another before the session was started again.
    update(&root, &home, "cccccccccccc");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    // It failed, and niri runs: still what worked.
    drop(session);
    update(&root, &home, "dddddddddddd");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    // That one is used now.
    let _session = Running::session(&home, 2, "dddddddddddd");
    update(&root, &home, "eeeeeeeeeeee");
    assert_eq!(installed(&home, ".before"), ["dddddddddddd"; 2]);
}

#[test]
fn a_nested_xic_is_not_the_session() {
    let (root, home) = updating("nested");
    let session = Running::session(&home, 1, "aaaaaaaaaaaa");
    update(&root, &home, "bbbbbbbbbbbb");
    // The new one tried in a window, which is no session of its own.
    let _nested = Running::start(&home, &[]);
    let _named = Running::start(&home, &["--backend", "nested"]);
    update(&root, &home, "cccccccccccc");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    drop(session);
    update(&root, &home, "dddddddddddd");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    // And beside a session of what is installed.
    let _session = Running::session(&home, 2, "dddddddddddd");
    update(&root, &home, "eeeeeeeeeeee");
    assert_eq!(installed(&home, ".before"), ["dddddddddddd"; 2]);
}

#[test]
fn a_bar_started_anew_from_an_untried_install_does_not_split_the_pair() {
    let (root, home) = updating("anew");
    let mut session = Running::session(&home, 1, "aaaaaaaaaaaa");
    update(&root, &home, "bbbbbbbbbbbb");
    session.end_bar();
    session.bar_is_up();
    update(&root, &home, "cccccccccccc");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
}

#[test]
fn what_runs_and_cannot_be_told_is_said_and_leaves_the_kept_pair() {
    let (root, home) = updating("untold");
    let keep = || {
        let mut command = Command::new("sh");
        command.arg(root.join("scripts/xic-back.sh")).arg("--keep");
        let output = command.env("HOME", &*home).output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let no_bar = home.join(".local/bin/no-bar");
    // With nothing kept yet, what is installed is better than nothing.
    let session = Running::session(&home, 1, "aaaaaaaaaaaa");
    write(&no_bar, "");
    session.end_bar();
    let said = keep();
    assert!(said.contains("cannot tell"), "{said}");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    drop(session);
    let _ = fs::remove_file(&no_bar);
    assert_eq!(keep(), "");
    update(&root, &home, "bbbbbbbbbbbb");
    // The bar is not up; then xic's own line is not whole; then two sessions.
    let session = Running::session(&home, 2, "bbbbbbbbbbbb");
    write(&no_bar, "");
    session.end_bar();
    let said = keep();
    assert!(said.contains("cannot tell which xiq"), "{said}");
    assert!(
        said.contains("xic aaaaaaaaaaaa and xiq aaaaaaaaaaaa"),
        "{said}"
    );
    drop(session);
    let _ = fs::remove_file(&no_bar);
    let session = Running::session(&home, 3, "bbbbbbbbbbbb");
    log_of(&home, 3, "[info] xic: xic bbbb");
    let said = keep();
    assert!(said.contains("cannot tell which xic"), "{said}");
    let _other = Running::session(&home, 3, "bbbbbbbbbbbb");
    let said = keep();
    assert!(said.contains("cannot tell which xic and xiq"), "{said}");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    drop(session);
    assert_eq!(keep(), "");
    assert_eq!(installed(&home, ".before"), ["bbbbbbbbbbbb"; 2]);
}

#[test]
fn a_failed_build_is_tried_again_at_the_next_sync() {
    let (root, home) = updating("failed");
    let cargo = home.join(".cargo/bin/cargo");
    program(&cargo, "[ \"$1\" != install ]");
    for _ in 0..2 {
        assert!(!install(&root, &home, &["xic", "--check"]));
        assert!(!install(&root, &home, &["xic"]));
    }
    assert_eq!(installed(&home, ""), ["aaaaaaaaaaaa"; 2]);
}

#[test]
fn going_back_puts_both_back_until_the_sources_change() {
    let (root, home) = updating("back");
    let back = || {
        let path = format!("{}:/usr/bin:/bin", home.join("stubs").display());
        let mut command = Command::new("sh");
        command.arg(root.join("scripts/xic-back.sh"));
        said(command.env_clear().env("HOME", &*home).env("PATH", path)).1
    };
    assert!(!back(), "nothing kept");
    assert_eq!(installed(&home, ""), ["aaaaaaaaaaaa"; 2]);
    update(&root, &home, "bbbbbbbbbbbb");
    // Without the right to give the capability too.
    program(&home.join("stubs/sudo"), "exit 1");
    assert!(back());
    assert_eq!(installed(&home, ""), ["aaaaaaaaaaaa"; 2]);
    assert!(install(&root, &home, &["xic", "--check"]), "brought back");
    assert!(install(&root, &home, &["xiq", "--check"]), "brought back");
    // A change to either is a new pair, also one made before going back, and
    // going back once more.
    write(&root.join("xiq/src/main.rs"), "two");
    for _ in 0..2 {
        assert!(!install(&root, &home, &["xic", "--check"]), "held");
        assert!(!install(&root, &home, &["xiq", "--check"]), "held");
        assert!(back());
    }
    assert_eq!(installed(&home, ""), ["aaaaaaaaaaaa"; 2]);
    // A sync that got only xiq in, xic's turn never come: neither comes back.
    write(&home.join("next"), "cccccccccccc");
    assert!(install(&root, &home, &["xiq"]));
    assert!(back());
    assert!(install(&root, &home, &["xic", "--check"]), "brought back");
    assert!(install(&root, &home, &["xiq", "--check"]), "brought back");
    // Until xic alone has a fix.
    write(&root.join("xic/src/main.rs"), "three");
    assert!(!install(&root, &home, &["xic", "--check"]), "held");
    assert!(!install(&root, &home, &["xiq", "--check"]), "held");
}
