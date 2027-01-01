//! What a xic session tells systemd and D-Bus, and takes back after: the
//! ready script and the session script around it, with stand-ins for both.

use std::fs;
use std::path::Path;
use std::process::Command;

mod script_home;

use script_home::*;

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
    let names = "WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE DISPLAY PATH";
    assert_eq!(
        bus_ran(&home),
        [
            "systemctl --user daemon-reload".to_owned(),
            "systemctl --user reset-failed".to_owned(),
            format!("dbus-update-activation-environment --systemd {names}"),
            "systemctl --user start --no-block xic-session.target".to_owned(),
        ]
    );
}

/// The login screen says only `xic`: the keyring's autostart, and apps that ask
/// whether there is one, go by GNOME's name.
#[test]
fn xic_is_told_it_stands_for_gnome_whatever_the_login_says() {
    let login = Login::new(
        "env-names",
        "echo \"$XDG_CURRENT_DESKTOP\" >\"$HOME/names\"",
    );
    assert!(login.start("0", &["--unlocked"]).1);
    let names = fs::read_to_string(login.home.join("names")).unwrap();
    assert_eq!(names, "xic:GNOME\n");
}

/// PAM has it open and waiting; Plasma tells it of its own session only.
#[test]
fn kdes_wallet_is_told_of_the_session_if_the_login_opened_it() {
    let home = fresh("ready-wallet");
    let told = home.join("told");
    let wallet = home.join("wallet");
    let note = format!(
        "echo \"$WAYLAND_DISPLAY\" >{0}.new; mv {0}.new {0}",
        told.display()
    );
    program(&wallet, &note);
    let mut with = SESSION.to_vec();
    with.push(("XIC_WALLET", wallet.to_str().unwrap()));
    environment(&home, "ready", &with);
    assert!(!told.exists(), "the login opened none");
    with.push(("PAM_KWALLET5_LOGIN", "/run/user/1000/kwallet5.socket"));
    environment(&home, "ready", &with);
    // It is not waited for: its output is the log's.
    let start = std::time::Instant::now();
    while !told.exists() && start.elapsed().as_secs() < 5 {
        std::thread::yield_now();
    }
    assert_eq!(fs::read_to_string(told).unwrap(), "wayland-1\n");
    // Nor is one that is not installed a failure.
    fs::remove_file(&wallet).unwrap();
    environment(&home, "ready", &with);
}

#[test]
fn what_is_not_set_is_not_passed_on() {
    let home = fresh("ready-no-x");
    environment(&home, "ready", &SESSION);
    assert!(
        bus_ran(&home)[2].ends_with("XDG_SESSION_TYPE PATH"),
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
    assert_eq!(ran[ran.len() - 2..], END);
    // Nothing of the session's is left beside its log.
    let state = fs::read_dir(login.home.join(".local/state/xic")).unwrap();
    for entry in state {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(name.ends_with(".log"), "{name}");
    }
}

#[test]
fn a_xic_that_never_got_to_serving_leaves_systemd_alone() {
    let login = Login::new("env-never", "exit 3");
    bus_stubs(&login.home);
    login.log_in("0");
    assert!(bus_ran(&login.home).is_empty());
}

/// Shell that waits, within 2 s, until `file` in the home is there.
fn until(file: &str) -> String {
    format!("n=0; until [ -e \"$HOME/{file}\" ] || [ $n -ge 200 ]; do sleep 0.01; n=$((n+1)); done")
}

/// A xic that ends while its ready script is at the bus command `step`,
/// which goes on only once xic is gone; what the session ran on the bus, all
/// of it, once the script has ended too.
fn ends_while_ready_is_at(name: &str, step: &str, fail_seconds: &str) -> Vec<String> {
    let ready = "(WAYLAND_DISPLAY=wayland-1 sh \"$XIC_ON_READY\" ready; : >\"$HOME/done\") &";
    let body = format!("{ready}\n{}\nexit 0", until("at-step"));
    let login = Login::new(name, &body);
    // `vt-restore` is the first thing run once xic is gone.
    let xic = login.home.join(".local/bin/xic");
    let text = fs::read_to_string(&xic).unwrap().replace(
        "= vt-restore ] && exit 0",
        "= vt-restore ] && { : >\"$HOME/gone\"; exit 0; }",
    );
    fs::write(&xic, text).unwrap();
    for stub in ["systemctl", "dbus-update-activation-environment"] {
        let ran = login.home.join("bus");
        let body = format!(
            "case \"{stub} $*\" in *{step}*) : >\"$HOME/at-step\"; {} ;; esac\n\
             echo \"{stub} $*\" >>{}",
            until("gone"),
            ran.display()
        );
        program(&login.home.join("stubs").join(stub), &body);
    }
    login.log_in(fail_seconds);
    let mut wait = Command::new("sh");
    wait.arg("-c")
        .arg(format!("{}; [ -e \"$HOME/done\" ]", until("done")));
    let (_, done) = said(wait.env("HOME", &*login.home));
    assert!(done, "the ready script never ended");
    bus_ran(&login.home)
}

const END: [&str; 2] = [
    "systemctl --user start --job-mode=replace-irreversibly xic-shutdown.target",
    "systemctl --user unset-environment WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP \
     XDG_SESSION_TYPE XIC_SOCKET PATH",
];

#[test]
fn a_xic_that_ends_before_its_session_is_told_leaves_nothing_to_tell() {
    for fail_seconds in ["0", "10"] {
        let name = format!("ends-reloading-{fail_seconds}");
        let ran = ends_while_ready_is_at(&name, "daemon-reload", fail_seconds);
        assert!(
            ran.iter()
                .all(|r| r.ends_with("daemon-reload") || r.ends_with("reset-failed")),
            "{ran:?}"
        );
    }
}

#[test]
fn a_xic_that_ends_while_its_session_is_told_has_it_all_taken_back_after() {
    for (step, name) in [
        ("dbus-update", "ends-importing"),
        ("xic-session.target", "ends-starting"),
    ] {
        let ran = ends_while_ready_is_at(name, step, "10");
        assert_eq!(ran[ran.len() - 2..], END, "{step}: {ran:?}");
        let started = ran.iter().any(|r| r.ends_with("xic-session.target"));
        assert_eq!(started, step == "xic-session.target", "{ran:?}");
    }
}

#[test]
fn a_ready_script_that_only_runs_once_xic_is_gone_does_nothing() {
    let keep = "echo \"$XIC_LIVE\" >\"$HOME/live\"; echo \"$XIC_READY_MARK\" >\"$HOME/mark\"";
    let login = Login::new("ready-late", &format!("{keep}\nexit 3"));
    login.log_in("10");
    let read = |file| fs::read_to_string(login.home.join(file)).unwrap();
    let (live, mark) = (read("live"), read("mark"));
    let mut with = SESSION.to_vec();
    with.push(("XIC_LIVE", live.trim()));
    with.push(("XIC_READY_MARK", mark.trim()));
    environment(&login.home, "ready", &with);
    assert!(bus_ran(&login.home).is_empty());
    assert!(!Path::new(mark.trim()).exists());
}
