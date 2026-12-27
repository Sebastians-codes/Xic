//! The sizes and rates each output offers, as xic's shell is told of them,
//! and the setting that chooses among them.

mod client;

use client::{Seen, TestClient, screen};
use layout::{MonitorId, Point, Size};
use wire::proto::xic_shell_v1::{mode_state, req};
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::modes::Mode;
use xic::render::scale;

fn bar(server: &mut EventLoop, version: u32) -> (TestClient, u32) {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let (global, _) = c
        .global("xic_shell_v1")
        .expect("a trusted one is offered it");
    let id = c.bind(global, "xic_shell_v1", version);
    c.roundtrip(server);
    (c, id)
}

/// What was told of outputs' modes since last asked, and the ends of batches.
fn told(server: &mut EventLoop, c: &mut TestClient) -> Vec<Seen> {
    c.roundtrip(server);
    let all = std::mem::take(&mut c.seen).into_iter();
    all.filter(|s| matches!(s, Seen::ShellModes(_) | Seen::ShellMode(..)))
        .collect()
}

/// A display on DP-1 that has a slow mode, which is its usual one, and a fast
/// one; `fast` says which it is in.
fn display(server: &mut EventLoop, fast: bool) {
    let mode = |refresh, usual| Mode {
        size: Size { w: 1920, h: 1080 },
        refresh,
        current: fast != usual,
        usual,
    };
    let modes = vec![mode(143_981, false), mode(60_000, true)];
    server.input(Input::Modes(1, modes));
    server.plug_monitor(Plug {
        number: 1,
        connector: "DP-1".into(),
        id: MonitorId::new("Make", "One", "7"),
        window: Size { w: 1920, h: 1080 },
        origin: Point { x: 4000, y: 0 },
        scale: scale::ONE,
        refresh: if fast { 143_981 } else { 60_000 },
    });
}

fn offered(fast: bool) -> [Seen; 3] {
    let (current, usual) = (mode_state::CURRENT, mode_state::USUAL);
    let states = if fast {
        [current, usual]
    } else {
        [0, current | usual]
    };
    [
        Seen::ShellModes("DP-1".into()),
        Seen::ShellMode([1920, 1080, 143_981], states[0]),
        Seen::ShellMode([1920, 1080, 60_000], states[1]),
    ]
}

#[test]
fn a_shell_is_told_what_each_output_offers_and_what_it_has() {
    let mut server = screen();
    display(&mut server, false);
    let (mut c, _) = bar(&mut server, 14);
    let first = told(&mut server, &mut c);
    // The other is no display: it has the size it has.
    let own = Seen::ShellModes("nested".into());
    assert_eq!(first, [&[own][..], &offered(false)].concat());
    assert!(told(&mut server, &mut c).is_empty(), "nothing changed");
    display(&mut server, true);
    assert_eq!(told(&mut server, &mut c), offered(true));
    // Gone and back, it is told of again.
    server.input(Input::Unplug(1));
    assert!(told(&mut server, &mut c).is_empty());
    display(&mut server, true);
    assert_eq!(told(&mut server, &mut c), offered(true));
}

#[test]
fn an_older_shell_is_told_of_no_modes() {
    let mut server = screen();
    display(&mut server, false);
    let (mut c, _) = bar(&mut server, 13);
    assert!(told(&mut server, &mut c).is_empty());
}

fn value(server: &EventLoop, name: &str) -> String {
    let all = server.desktop().settings();
    let line = all
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(' '));
    let line = line.expect("it is a setting");
    line.split("    (").next().unwrap_or_default().to_owned()
}

#[test]
fn accepts_a_mode_and_the_keyboard_while_locked_and_rejects_other_settings() {
    let mut server = screen();
    display(&mut server, false);
    let (mut c, id) = bar(&mut server, 14);
    server.input(Input::Cover);
    c.roundtrip(&mut server);
    let gaps = value(&server, "gaps");
    c.send(|out| req::set(out, id, "modes", "DP-1@1920x1080:143.981"));
    c.send(|out| req::set(out, id, "keyboard-layouts", "de,us"));
    c.send(|out| req::set(out, id, "caps-lock", "ctrl"));
    c.send(|out| req::set(out, id, "gaps", "99"));
    c.roundtrip(&mut server);
    assert_eq!(value(&server, "modes"), "DP-1@1920x1080:143.981");
    assert_eq!(value(&server, "keyboard-layouts"), "de,us");
    assert_eq!(value(&server, "caps-lock"), "ctrl");
    assert_eq!(value(&server, "gaps"), gaps);
}
