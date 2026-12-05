//! The scripts that version, install and start xic and xiq, in a home of
//! their own with stand-ins for every program they run.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../src/scratch.rs"]
mod scratch;

use scratch::Scratch;

/// The repo xic is in.
fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn fresh(name: &str) -> Scratch {
    Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name)
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A stand-in program that runs `body`.
fn program(path: &Path, body: &str) {
    write(path, &format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// What a command said, and whether it succeeded.
fn said(command: &mut Command) -> (String, bool) {
    let output = command.output().expect("it runs");
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (text, output.status.success())
}

fn git(repo: &Path, arguments: &[&str]) {
    let mut command = Command::new("git");
    command.arg("-C").arg(repo);
    command.args([
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "-c",
        "commit.gpgsign=false",
    ]);
    let (_, done) = said(command.args(arguments));
    assert!(done, "git {arguments:?}");
}

/// A repo of its own with our scripts and something for each program.
fn checkout(name: &str) -> Scratch {
    let root = fresh(name);
    for script in ["source-version.sh", "install-built.sh", "xic-cap.sh"] {
        let text = fs::read_to_string(repo().join("scripts").join(script)).unwrap();
        write(&root.join("scripts").join(script), &text);
    }
    write(&root.join("xic/src/main.rs"), "one");
    write(&root.join("xic/protocols/a.xml"), "one");
    write(&root.join("xiq/src/main.rs"), "one");
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "one"]);
    root
}

fn version(root: &Path, of: &str) -> String {
    let script = root.join("scripts/source-version.sh");
    let (text, done) = said(Command::new("sh").arg(script).arg(of));
    assert!(done, "{text}");
    text
}

#[test]
fn a_version_names_the_last_commit_of_the_sources_and_how_they_differ_from_it() {
    let root = checkout("version");
    let (xic, xiq) = (version(&root, "xic"), version(&root, "xiq"));
    assert_eq!(xic.len(), 12, "{xic}");
    // A change elsewhere in the repo is no new version.
    write(&root.join("dotfiles/x"), "x");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "elsewhere"]);
    assert_eq!(version(&root, "xic"), xic);
    write(&root.join("xic/src/main.rs"), "two");
    let dirty = version(&root, "xic");
    assert!(dirty.starts_with(&format!("{xic}-dirty.")), "{dirty}");
    write(&root.join("xic/src/main.rs"), "three");
    assert_ne!(version(&root, "xic"), dirty, "another change");
    assert_eq!(version(&root, "xiq"), xiq);
    // xiq is built from xic's protocols too, and files git does not know.
    write(&root.join("xic/protocols/new.xml"), "one");
    assert_ne!(version(&root, "xiq"), xiq);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "two"]);
    let after = version(&root, "xic");
    assert!(after != xic && !after.contains("dirty"), "{after}");
}

#[test]
fn a_program_is_built_only_when_the_installed_one_is_not_the_sources() {
    let root = checkout("install");
    let home = fresh("install-home");
    let built = home.join("built");
    let cargo = format!(
        "[ \"$1\" = --version ] || echo \"$PWD $*\" >>{}",
        built.display()
    );
    program(&home.join(".cargo/bin/cargo"), &cargo);
    let run = |arguments: &[&str]| {
        let script = root.join("scripts/install-built.sh");
        let mut command = Command::new("sh");
        said(command.arg(script).args(arguments).env("HOME", &*home)).1
    };
    assert!(!run(&["xic", "--check"]), "nothing installed");
    let installed = home.join(".local/bin/xic");
    program(&installed, "echo 'xic 000000000000'");
    assert!(!run(&["xic", "--check"]), "another version");
    program(&installed, &format!("echo 'xic {}'", version(&root, "xic")));
    assert!(run(&["xic", "--check"]), "this version");
    assert!(run(&["xic"]));
    let line = fs::read_to_string(&built).unwrap();
    assert!(
        line.contains("/xic install --path . --bin xic --root"),
        "{line}"
    );
    assert!(line.contains("--locked"), "{line}");
    // Without a working cargo there is nothing to do rather than a failure.
    program(&home.join(".cargo/bin/cargo"), "exit 1");
    program(&installed, "exit 1");
    assert!(run(&["xic", "--check"]));
    assert!(!run(&["fish"]));
}

#[test]
fn xic_is_given_its_capability_when_it_is_there_without_it() {
    let home = fresh("cap-home");
    let bin = home.join("stubs");
    let check = || {
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let script = repo().join("scripts/xic-cap.sh");
        let mut command = Command::new("sh");
        command.arg(script).arg("--check");
        said(command.env("HOME", &*home).env("PATH", path)).1
    };
    program(&bin.join("getcap"), "true");
    assert!(check(), "no xic");
    program(&home.join(".local/bin/xic"), "true");
    assert!(!check(), "without it");
    program(&bin.join("getcap"), "echo \"$1 cap_sys_nice=ep\"");
    assert!(check());
}

/// A login on tty1: the profile in a home where `uwsm`, `niri-session`, xic
/// and xiq are stand-ins that note being run.
struct Login {
    home: Scratch,
}

impl Login {
    /// `xic` is what the stand-in does after noting how it was started.
    fn new(name: &str, xic: &str) -> Login {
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
        let session = repo().join("scripts/xic-session.sh");
        symlink(session, scripts.join("xic-session.sh")).unwrap();
        Login { home }
    }

    fn pick(&self, session: &str) {
        write(&self.home.join(".local/state/xiq/session"), session);
    }

    /// Logs in; what was run, in order.
    fn log_in(&self, fail_seconds: &str) -> Vec<String> {
        let profile = repo().join("dotfiles/zsh/.zprofile");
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
        command.args(["-c", ". \"$0\""]).arg(profile);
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

const XIC: &str = "xic --backend tty lock=1 type=wayland";

#[test]
fn a_login_starts_xic_locked_unless_another_was_picked() {
    let login = Login::new("login", "exit 0");
    assert_eq!(login.log_in("0"), [XIC]);
    let niri = Login::new("login-niri", "exit 0");
    niri.pick("niri\n");
    assert_eq!(niri.log_in("10"), ["niri-session -l"]);
    let hyprland = Login::new("login-hyprland", "exit 0");
    hyprland.pick("hyprland\n");
    assert_eq!(hyprland.log_in("10"), ["uwsm start hyprland-uwsm.desktop"]);
    let named = Login::new("login-xic", "exit 0");
    named.pick("xic\n");
    assert_eq!(named.log_in("0"), [XIC]);
}

#[test]
fn a_xic_that_fails_at_once_gives_way_to_niri() {
    let login = Login::new("fails", "exit 3");
    assert_eq!(login.log_in("10"), [XIC, "niri-session -l"]);
    let state = login.home.join(".local/state/xic");
    let log = fs::read_dir(&state)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let log = fs::read_to_string(log).unwrap();
    assert!(log.contains("ended with status 3"), "{log}");
    assert!(log.contains("starting niri"), "{log}");
}

#[test]
fn a_xic_that_ends_at_once_saying_all_went_well_gives_way_too() {
    // Else tty1 would log in and start it for ever.
    let login = Login::new("well", "exit 0");
    assert_eq!(login.log_in("10"), [XIC, "niri-session -l"]);
}

#[test]
fn a_xic_that_ends_later_does_not_give_way() {
    // Every end is later than no time at all.
    for (name, xic) in [("late", "exit 3"), ("late-well", "exit 0")] {
        assert_eq!(Login::new(name, xic).log_in("0"), [XIC], "{xic}");
    }
}

#[test]
fn a_switch_picked_on_its_boot_lock_at_once_is_no_failure() {
    let pick = "echo hyprland >\"$HOME/.local/state/xiq/session\"; exit 0";
    let login = Login::new("switched", pick);
    login.pick("xic\n");
    assert_eq!(login.log_in("10"), [XIC]);
    assert_eq!(
        login.log_in("10"),
        [XIC, "uwsm start hyprland-uwsm.desktop"]
    );
}

#[test]
fn without_a_xic_or_a_xiq_to_lock_it_niri_starts() {
    for missing in ["xic", "xiq"] {
        let login = Login::new(&format!("without-{missing}"), "exit 0");
        fs::remove_file(login.home.join(".local/bin").join(missing)).unwrap();
        assert_eq!(login.log_in("10"), ["niri-session -l"], "{missing}");
    }
}
