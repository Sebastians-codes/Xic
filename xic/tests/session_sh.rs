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
        for script in ["xic-session.sh", "xic-environment.sh"] {
            symlink(repo().join("scripts").join(script), scripts.join(script)).unwrap();
        }
        // Never the real ones: they would act on whoever runs the tests.
        bus_stubs(&home);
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

/// A home with stand-ins for `systemctl` and the D-Bus tool that note being
/// run; what they noted, in order.
fn bus_stubs(home: &Path) {
    for name in ["systemctl", "dbus-update-activation-environment"] {
        let ran = home.join("bus");
        let note = format!("echo \"{name} $*\" >>{}", ran.display());
        program(&home.join("stubs").join(name), &note);
    }
}

fn bus_ran(home: &Path) -> Vec<String> {
    let ran = fs::read_to_string(home.join("bus")).unwrap_or_default();
    ran.lines().map(str::to_owned).collect()
}

/// Runs `xic-environment.sh` with `argument` in this environment only.
fn environment(home: &Path, argument: &str, with: &[(&str, &str)]) {
    bus_stubs(home);
    let path = format!("{}:/usr/bin:/bin", home.join("stubs").display());
    let mut command = Command::new("sh");
    command.arg(repo().join("scripts/xic-environment.sh"));
    command.arg(argument).env_clear().env("HOME", home);
    command.env("PATH", path).envs(with.iter().copied());
    let (text, done) = said(&mut command);
    assert!(done, "{text}");
}

const SESSION: [(&str, &str); 3] = [
    ("WAYLAND_DISPLAY", "wayland-1"),
    ("XDG_CURRENT_DESKTOP", "xic:GNOME"),
    ("XDG_SESSION_TYPE", "wayland"),
];

#[test]
fn a_session_tells_systemd_and_the_bus_where_it_is_and_starts_its_target() {
    let home = fresh("ready");
    let mut with = SESSION.to_vec();
    with.push(("DISPLAY", ":1"));
    environment(&home, "ready", &with);
    let names = "WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE DISPLAY";
    assert_eq!(
        bus_ran(&home),
        [
            "systemctl --user daemon-reload".to_owned(),
            "systemctl --user reset-failed".to_owned(),
            format!("dbus-update-activation-environment --systemd {names}"),
            "systemctl --user start xic-session.target".to_owned(),
        ]
    );
}

#[test]
fn what_is_not_set_is_not_passed_on() {
    let home = fresh("ready-no-x");
    environment(&home, "ready", &SESSION);
    assert!(
        bus_ran(&home)[2].ends_with("XDG_SESSION_TYPE"),
        "no DISPLAY"
    );
    // Without a display of ours there is nothing to tell.
    let none = fresh("ready-nothing");
    environment(&none, "ready", &[]);
    assert!(bus_ran(&none).is_empty());
}

#[test]
fn a_nested_xic_never_touches_the_hosts_session() {
    let mut with = SESSION.to_vec();
    with.push(("XIC_NESTED", "1"));
    let home = fresh("ready-nested");
    environment(&home, "ready", &with);
    assert!(bus_ran(&home).is_empty());
    // A bus of its own may be told, but never systemd.
    with.push(("XIC_NESTED_BUS", "1"));
    let own = fresh("ready-own-bus");
    environment(&own, "ready", &with);
    let ran = bus_ran(&own);
    assert_eq!(ran.len(), 1);
    assert!(ran[0].starts_with("dbus-update-activation-environment WAYLAND_DISPLAY"));
}

#[test]
fn a_session_that_ends_stops_its_target_and_takes_its_environment_back() {
    let login = Login::new(
        "env-flow",
        "WAYLAND_DISPLAY=wayland-1 sh \"$XIC_ON_READY\" ready",
    );
    bus_stubs(&login.home);
    assert_eq!(login.log_in("0"), [XIC]);
    let ran = bus_ran(&login.home);
    let end = &ran[ran.len() - 2..];
    assert_eq!(
        end,
        [
            "systemctl --user start --job-mode=replace-irreversibly xic-shutdown.target",
            "systemctl --user unset-environment WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP \
             XDG_SESSION_TYPE XIC_SOCKET",
        ]
    );
}

#[test]
fn a_xic_that_never_got_to_serving_leaves_systemd_alone() {
    let login = Login::new("env-never", "exit 3");
    bus_stubs(&login.home);
    login.log_in("0");
    assert!(bus_ran(&login.home).is_empty());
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
