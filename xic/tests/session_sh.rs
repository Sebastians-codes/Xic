//! The scripts that version, install and start xic and xiq, in a home of
//! their own with stand-ins for every program they run.

use std::fs;
use std::path::Path;
use std::process::Command;

mod script_home;

use script_home::*;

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
    for script in [
        "source-version.sh",
        "install-built.sh",
        "xic-back.sh",
        "xic-cap.sh",
    ] {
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

/// `scripts/install-built.sh` of `root` in `home`, whose stand-ins are all it
/// finds of `getcap` and `sudo`: whether it succeeded.
fn install(root: &Path, home: &Path, arguments: &[&str]) -> bool {
    let path = format!("{}:/usr/bin:/bin", home.join("stubs").display());
    let mut command = Command::new("sh");
    command.arg(root.join("scripts/install-built.sh"));
    command.args(arguments).env("HOME", home).env("PATH", path);
    said(&mut command).1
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
    program(&home.join("stubs/getcap"), "echo \"$1 cap_sys_nice=ep\"");
    program(&home.join("stubs/sudo"), "true");
    let run = |arguments: &[&str]| install(&root, &home, arguments);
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

#[test]
fn installing_xic_gives_it_its_capability_in_the_same_step() {
    let root = checkout("capped");
    let home = fresh("capped-home");
    // A file's capability goes when the file is replaced.
    let cap = home.join("cap");
    let installed = home.join(".local/bin/xic");
    let stand_in = home.join("built-xic");
    let version_sh = root.join("scripts/source-version.sh");
    let says = format!("echo \"xic $(sh {} xic)\"", version_sh.display());
    program(&stand_in, &says);
    let cargo = format!(
        "[ \"$1\" = --version ] && exit 0\nrm -f {cap}\nmkdir -p {bin}\ncp {from} {to}",
        cap = cap.display(),
        bin = installed.parent().unwrap().display(),
        from = stand_in.display(),
        to = installed.display(),
    );
    program(&home.join(".cargo/bin/cargo"), &cargo);
    let getcap = format!("[ ! -e {} ] || echo \"$1 cap_sys_nice=ep\"", cap.display());
    program(&home.join("stubs/getcap"), &getcap);
    let sudo = format!(
        "[ \"$*\" = \"setcap cap_sys_nice=ep {}\" ] && : >{}",
        installed.display(),
        cap.display()
    );
    program(&home.join("stubs/sudo"), &sudo);
    let run = |arguments: &[&str]| install(&root, &home, arguments);
    // A fresh install, as fedup does it: the condition, then the hook.
    assert!(!run(&["xic", "--check"]), "nothing installed");
    assert!(run(&["xic"]));
    assert!(cap.exists(), "installed without it");
    assert!(run(&["xic", "--check"]));
    // A rebuild over a capped one.
    write(&root.join("xic/src/main.rs"), "two");
    program(&installed, "echo 'xic 000000000000'");
    assert!(!run(&["xic", "--check"]), "another version");
    assert!(run(&["xic"]));
    assert!(cap.exists(), "rebuilt without it");
    // This version but without it: still something to do.
    fs::remove_file(&cap).unwrap();
    assert!(!run(&["xic", "--check"]), "no capability");
    // A sudo that refuses fails the hook, and the next sync asks again.
    program(&home.join("stubs/sudo"), "exit 1");
    assert!(!run(&["xic"]));
    assert!(!run(&["xic", "--check"]));
    // xiq needs none.
    assert!(run(&["xiq"]));
}

/// A home whose session runs `a`, and a cargo that installs what `next` says.
fn updating(name: &str) -> (Scratch, Scratch) {
    let root = checkout(name);
    let home = fresh(&format!("{name}-home"));
    let bin = home.join(".local/bin");
    for program_name in ["xic", "xiq"] {
        let says = format!("echo '{program_name} aaaaaaaaaaaa'");
        program(&bin.join(program_name), &says);
    }
    let log = home.join(".local/state/xic/session-20260101-000000.log");
    write(&log, "[info] xic: xic aaaaaaaaaaaa\nxiq aaaaaaaaaaaa\n");
    let cargo = format!(
        "[ \"$1\" = install ] || exit 0\n\
         printf '#!/bin/sh\\necho \"%s\"\\n' \"$5 $(cat {next})\" >{bin}/$5",
        next = home.join("next").display(),
        bin = bin.display(),
    );
    program(&home.join(".cargo/bin/cargo"), &cargo);
    program(&home.join("stubs/getcap"), "echo \"$1 cap_sys_nice=ep\"");
    program(&home.join("stubs/sudo"), "true");
    program(&home.join("stubs/pgrep"), "true");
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
        let (text, _) = said(Command::new("sh").arg(file));
        text.split(' ').next_back().unwrap().to_owned()
    })
}

#[test]
fn the_pair_in_use_is_kept_and_not_one_that_was_never_tried() {
    let (root, home) = updating("kept");
    update(&root, &home, "bbbbbbbbbbbb");
    assert_eq!(installed(&home, ""), ["bbbbbbbbbbbb"; 2]);
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    // Another before the session was started again.
    update(&root, &home, "cccccccccccc");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    // It failed, and niri runs: still what worked.
    program(&home.join("stubs/pgrep"), "exit 1");
    update(&root, &home, "dddddddddddd");
    assert_eq!(installed(&home, ".before"), ["aaaaaaaaaaaa"; 2]);
    // That one is used now.
    program(&home.join("stubs/pgrep"), "true");
    let log = home.join(".local/state/xic/session-20260102-000000.log");
    write(&log, "[info] xic: xic dddddddddddd\nxiq dddddddddddd\n");
    update(&root, &home, "eeeeeeeeeeee");
    assert_eq!(installed(&home, ".before"), ["dddddddddddd"; 2]);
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
fn a_xic_that_quits_cleanly_later_ends_the_login() {
    // Every end is later than no time at all.
    assert_eq!(Login::new("late-well", "exit 0").log_in("0"), [XIC]);
}

#[test]
fn a_xic_that_ends_with_an_error_gives_way_to_niri_however_late() {
    // Its own word that it cannot go on, a panic, a kill, a plain signal.
    for (at, xic) in ["exit 1", "exit 101", "kill -KILL $$", "kill -TERM $$"]
        .iter()
        .enumerate()
    {
        let ran = Login::new(&format!("late-{at}"), xic).log_in("0");
        assert_eq!(ran, [XIC, "niri-session -l"], "{xic}");
    }
    // A switch picked meanwhile does not make an error a quit.
    let pick = "echo hyprland >\"$HOME/.local/state/xiq/session\"; exit 3";
    let login = Login::new("late-switched", pick);
    login.pick("xic\n");
    assert_eq!(login.log_in("0"), [XIC, "niri-session -l"]);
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
fn a_switch_that_ends_xic_by_the_signal_itself_is_no_failure_either() {
    // The boot lock ends xic with SIGTERM; one that dies of it still switches.
    let pick = "echo hyprland >\"$HOME/.local/state/xiq/session\"; kill -TERM $$";
    for fail_seconds in ["0", "10"] {
        let login = Login::new(&format!("switch-killed-{fail_seconds}"), pick);
        login.pick("xic\n");
        assert_eq!(login.log_in(fail_seconds), [XIC], "{fail_seconds}");
        let next = login.log_in(fail_seconds);
        assert_eq!(next, [XIC, "uwsm start hyprland-uwsm.desktop"]);
    }
}

#[test]
fn without_a_xic_or_a_xiq_to_lock_it_niri_starts() {
    for missing in ["xic", "xiq"] {
        let login = Login::new(&format!("without-{missing}"), "exit 0");
        fs::remove_file(login.home.join(".local/bin").join(missing)).unwrap();
        assert_eq!(login.log_in("10"), ["niri-session -l"], "{missing}");
    }
}

/// fedup asks every hook's condition before it runs any, so the capability
/// cannot be a hook of its own after the install.
#[test]
fn fedup_installs_xic_and_caps_it_in_one_hook() {
    let packages = repo().join("profiles/cachyos/packages.toml");
    let packages = fs::read_to_string(packages).unwrap();
    let hook = "{ cmd = \"sh ~/.config/fedup/scripts/install-built.sh xic\", \
                unless = \"sh ~/.config/fedup/scripts/install-built.sh xic --check\" }";
    assert!(packages.contains(hook));
    assert!(!packages.contains("scripts/xic-cap.sh"));
}

/// The files fedup links into the home, which the session starts by name.
#[test]
fn fedup_puts_the_sessions_units_and_portals_in_place() {
    let packages = repo().join("profiles/cachyos/packages.toml");
    let packages = fs::read_to_string(packages).unwrap();
    for (file, link) in [
        ("systemd/user/xic-session.target", ".config/systemd/user"),
        ("systemd/user/xic-shutdown.target", ".config/systemd/user"),
        (
            "xdg-desktop-portal/xic-portals.conf",
            ".config/xdg-desktop-portal",
        ),
    ] {
        assert!(repo().join("dotfiles").join(file).exists(), "{file}");
        let name = Path::new(file).file_name().unwrap().to_str().unwrap();
        let entry = format!("dotfiles/{file}\", link = \"~/{link}/{name}\"");
        assert!(packages.contains(&entry), "{entry}");
    }
    let target = repo().join("dotfiles/systemd/user/xic-session.target");
    let target = fs::read_to_string(target).unwrap();
    assert!(target.contains("BindsTo=graphical-session.target"));
    assert!(target.contains("plasma-polkit-agent.service"));
}

/// What only GNOME's portal has must be named, or `XDG_CURRENT_DESKTOP`'s
/// GNOME starts it; the keyring's secrets must stay.
#[test]
fn no_portal_is_asked_that_needs_gnomes_shell() {
    let conf = repo().join("dotfiles/xdg-desktop-portal/xic-portals.conf");
    let conf = fs::read_to_string(conf).unwrap();
    let asked = |interface: &str| {
        let key = format!("org.freedesktop.impl.portal.{interface}=");
        conf.lines().find_map(|l| l.strip_prefix(&key))
    };
    for interface in [
        "RemoteDesktop",
        "Background",
        "Clipboard",
        "GlobalShortcuts",
        "InputCapture",
        "Usb",
        "Wallpaper",
    ] {
        assert_eq!(asked(interface), Some("none;"), "{interface}");
    }
    assert_eq!(asked("Secret"), Some("gnome-keyring;"));
    assert!(!conf.contains("=gnome;"));
}
