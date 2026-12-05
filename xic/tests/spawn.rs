//! The program binds: what is started, and with what.

mod client;

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use client::screen;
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

fn listen(server: &mut EventLoop, name: &str) -> String {
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    server.listen(&dir).unwrap().to_owned()
}

#[test]
fn programs_get_xics_socket_and_the_session_environment() {
    let mut server = screen();
    let display = listen(&mut server, "sp");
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
    listen(&mut server, "spd");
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
    listen(&mut server, "lk");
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
