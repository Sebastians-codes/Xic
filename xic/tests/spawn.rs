//! The program binds: what is started, and with what.

mod client;

use std::ffi::OsStr;

use client::{Scratch, scratch, screen};
use layout::Size;
use xic::backend::Event;
use xic::desktop::Options;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::server::Settings;

const LOGO: u32 = 0x40;

fn chord(server: &mut EventLoop, code: u32) {
    server.input(Input::Backend(Event::Modifiers(LOGO)));
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
}

/// The socket's name, and its directory, to keep while the server runs.
fn listen(server: &mut EventLoop, name: &str) -> (String, Scratch) {
    let dir = scratch(name);
    let display = server.listen(&dir).unwrap().to_owned();
    (display, dir)
}

#[test]
fn programs_get_xics_socket_and_the_session_environment() {
    let mut server = screen();
    let (display, _dir) = listen(&mut server, "sp");
    chord(&mut server, key::ENTER);
    chord(&mut server, key::BACKSPACE);
    let [terminal, launcher] = server.spawned() else {
        panic!("{:?}", server.spawned());
    };
    let said = |c: &std::process::Command| {
        c.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert!(said(terminal).contains("ghostty") && said(terminal).contains("foot"));
    // An instance on the host's session bus would open the window there.
    assert!(said(terminal).contains("--gtk-single-instance=false"));
    assert!(said(launcher).contains("xiq") && said(launcher).contains("launcher toggle"));
    let value = |name: &str| {
        let found = terminal.get_envs().find(|(k, _)| *k == OsStr::new(name));
        found.map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
    };
    assert_eq!(value("WAYLAND_DISPLAY"), Some(Some(display)));
    assert_eq!(value("XDG_CURRENT_DESKTOP"), Some(Some("xic:GNOME".into())));
    assert_eq!(value("TERMINAL"), Some(Some("hyq".into())));
    assert_eq!(value("DISPLAY"), Some(None), "not the host's X server");
    // A socket xic was handed is for xic alone.
    assert_eq!(value("WAYLAND_SOCKET"), Some(None));
    // Nothing started in xic may talk to the compositor xic runs under.
    for host in [
        "NIRI_SOCKET",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "SWAYSOCK",
        "I3SOCK",
        "WAYFIRE_SOCKET",
    ] {
        assert_eq!(value(host), Some(None), "{host}");
    }
}

#[test]
fn nothing_is_started_without_a_socket_of_our_own() {
    let mut server = screen();
    chord(&mut server, key::ENTER);
    assert!(server.spawned().is_empty());
}

#[test]
fn in_a_demo_mod_return_opens_a_demo_window_instead() {
    let options = Options {
        demo: 1,
        alt_is_mod: false,
    };
    let mut server = EventLoop::headless_with(Settings::default(), options);
    server.input(Input::Backend(Event::Resized(Size { w: 800, h: 600 })));
    let _dir = listen(&mut server, "spd");
    chord(&mut server, key::ENTER);
    assert!(server.spawned().is_empty());
    let layout = server.desktop().layout();
    let current = layout.workspace(layout.current_workspace()).unwrap();
    assert_eq!(current.columns().len(), 2);
}

#[test]
fn without_a_demo_xic_starts_empty() {
    let server = screen();
    let layout = server.desktop().layout();
    assert!(layout.workspaces().iter().all(|w| w.columns().is_empty()));
}

#[test]
fn the_lock_bind_asks_for_xiqs_locker() {
    let mut server = screen();
    let _dir = listen(&mut server, "lk");
    // Mod+Ctrl+L.
    server.input(Input::Backend(Event::Modifiers(0x44)));
    for pressed in [true, false] {
        let code = key::L;
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    let [locker] = server.spawned() else {
        panic!("{:?}", server.spawned());
    };
    let said: Vec<_> = locker.get_args().map(|a| a.to_string_lossy()).collect();
    assert!(said.join(" ").ends_with("/xiq}\" lock"), "{said:?}");
}

#[test]
fn what_is_to_run_once_xic_serves_is_told_where_it_does() {
    let mut server = screen();
    let (display, _dir) = listen(&mut server, "ready");
    server.announce_ready("/some/xic-environment.sh");
    let [hook] = server.spawned() else {
        panic!("{:?}", server.spawned());
    };
    let said: Vec<_> = hook.get_args().map(|a| a.to_string_lossy()).collect();
    assert!(said.ends_with(&[
        "sh".into(),
        "/some/xic-environment.sh".into(),
        "ready".into()
    ]));
    let value = |name: &str| {
        let found = hook.get_envs().find(|(k, _)| *k == OsStr::new(name));
        found.map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
    };
    assert_eq!(value("WAYLAND_DISPLAY"), Some(Some(display)));
    assert_eq!(value("XDG_CURRENT_DESKTOP"), Some(Some("xic:GNOME".into())));
    // A xic started from this one is not to announce itself as the session.
    assert_eq!(value("XIC_ON_READY"), Some(None));
}

/// Run again by itself with the login's variables set, as no test may set
/// them on its own process.
#[test]
fn the_ready_script_alone_is_told_how_the_session_is_taken_back() {
    const NAME: &str = "the_ready_script_alone_is_told_how_the_session_is_taken_back";
    if std::env::var_os("XIC_TEST_AGAIN").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME])
            .env("XIC_TEST_AGAIN", "1")
            .env("XIC_LIVE", "/some/live")
            .env("XIC_READY_MARK", "/some/mark")
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
        return;
    }
    let mut server = screen();
    let _dir = listen(&mut server, "taken");
    server.announce_ready("/some/xic-environment.sh");
    chord(&mut server, key::ENTER);
    let [hook, terminal] = server.spawned() else {
        panic!("{:?}", server.spawned());
    };
    for (name, value) in [("XIC_LIVE", "/some/live"), ("XIC_READY_MARK", "/some/mark")] {
        let told = |c: &std::process::Command| {
            let found = c.get_envs().find(|(k, _)| *k == OsStr::new(name));
            found.map(|(_, v)| v.map(OsStr::to_owned))
        };
        assert_eq!(told(hook), Some(Some(value.into())), "{name}");
        assert_eq!(told(terminal), Some(None), "{name}");
    }
}

#[test]
fn nothing_is_announced_without_a_socket_of_our_own() {
    let mut server = screen();
    server.announce_ready("/some/xic-environment.sh");
    assert!(server.spawned().is_empty());
}
