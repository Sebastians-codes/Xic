//! The scripts that version, install and start xic and xiq, in a home of
//! their own with stand-ins for every program they run.

use std::fs;
use std::path::Path;
use std::process::Command;

mod script_home;

use script_home::checkout::*;
use script_home::*;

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

/// `uwsm` says no `times` times before it lets a session start; waiting for
/// that takes no time.
fn slow_to_start(login: &Login, times: u32) {
    let asked = login.home.join("asked");
    let body = format!(
        "[ \"$1\" = check ] || exit 0\necho >>{0}\n[ \"$(wc -l <{0})\" -gt {times} ]",
        asked.display()
    );
    program(&login.home.join("stubs/uwsm"), &body);
    program(&login.home.join("stubs/sleep"), "true");
}

/// Whoever sits down at the laptop is on tty1 without a password.
#[test]
fn a_login_without_a_password_never_ends_at_a_shell() {
    let login = Login::new("by-itself", "exit 0");
    assert_eq!(login.log_in_on("/dev/tty1"), [XIC]);
    // The session before is still ending: the next one waits for it.
    let login = Login::new("by-itself-later", "exit 0");
    slow_to_start(&login, 3);
    assert_eq!(login.log_in_on("/dev/tty1"), [XIC]);
    let login = Login::new("by-itself-niri", "exit 0");
    slow_to_start(&login, 1);
    login.pick("niri\n");
    assert_eq!(login.log_in_on("/dev/tty1"), ["niri-session -l"]);
}

#[test]
fn a_login_with_a_password_is_a_shell_where_no_session_may_start() {
    let login = Login::new("tty2", "exit 0");
    slow_to_start(&login, u32::MAX);
    assert_eq!(login.log_in_on("/dev/tty2"), ["shell"]);
}

/// No key may stop what tty1 does before the session, from its first line on.
#[test]
fn the_shells_first_file_takes_the_keys_of_tty1() {
    let packages = repo().join("profiles/cachyos/packages.toml");
    let packages = fs::read_to_string(packages).unwrap();
    for file in [".zshenv", ".zprofile"] {
        let entry = format!("dotfiles/zsh/{file}\", link = \"~/{file}\"");
        assert!(packages.contains(&entry), "{entry}");
        let text = fs::read_to_string(repo().join("dotfiles/zsh").join(file)).unwrap();
        assert!(text.contains("stty -isig"), "{file}");
        assert!(text.contains("$TTY == /dev/tty1"), "{file}");
    }
}

/// Not even before the shell reads its first file: the getty's login program
/// takes them, and is login from then on, terminal or not.
#[test]
fn the_login_program_of_tty1_takes_its_keys_and_then_is_login() {
    let home = fresh("tty1-login");
    let login = home.join("login");
    program(&login, "echo \"args:$*\"; stty -a 2>/dev/null; true");
    let theirs = repo().join("dotfiles/systemd/tty1-login.sh");
    let theirs = fs::read_to_string(theirs).unwrap();
    let ours = theirs.replace(
        "exec /usr/bin/login ",
        &format!("exec {} ", login.display()),
    );
    assert_ne!(ours, theirs, "it ends as login");
    let script = home.join("tty1-login");
    write(&script, &ours);
    let run = format!("sh {} -p -f -- pmp", script.display());
    let mut on_a_terminal = Command::new("script");
    on_a_terminal.args(["-qec", &run, "/dev/null"]);
    let (text, well) = said(&mut on_a_terminal);
    assert!(well && text.contains("args:-p -f -- pmp"), "{text}");
    assert!(text.contains("-isig"), "{text}");
    let mut without = Command::new("sh");
    let (text, well) = said(without.args(["-c", &format!("{run} </dev/null")]));
    assert!(well && text.contains("args:-p -f -- pmp"), "{text}");
}

/// A setting that names a program that is not there would keep tty1 from
/// logging in at all.
#[test]
fn the_login_program_of_tty1_is_installed_before_what_names_it() {
    const INSTALLED: &str = "/usr/local/lib/fedup/tty1-login";
    let read = |file: &str| fs::read_to_string(repo().join(file)).unwrap();
    let getty = read("dotfiles/systemd/getty-autologin.conf");
    assert!(getty.contains(&format!("--login-program {INSTALLED} ")));
    let packages = read("profiles/cachyos/packages.toml");
    let hook = packages.lines().find(|l| l.contains("tty1-login.sh"));
    let (install, unless) = hook.unwrap().split_once("unless").unwrap();
    let first = install.find(&format!("tty1-login.sh {INSTALLED} && "));
    let then = install.find("getty-autologin.conf /etc/systemd");
    assert!(first.unwrap() < then.unwrap(), "{install}");
    assert!(install.contains("-Dm755"), "{install}");
    // Either of them changed has both installed again.
    for one in [
        &format!("tty1-login.sh {INSTALLED}"),
        "getty-autologin.conf",
    ] {
        assert!(unless.contains(one), "{unless}");
    }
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
