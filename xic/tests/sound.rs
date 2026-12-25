//! Recording sound alone: chosen on the panel that asks what to record, and
//! ended as any recording is, but not by the lock.

mod client;

use std::time::Duration;

use client::{Seen, TestClient};
use layout::Size;
use wire::proto::xic_shell_v1::label_kind;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

const MOD_SHIFT: u32 = 64 | 1;
const R: u32 = 19;
const RIGHT: u32 = 106;
const ENTER: u32 = 28;

fn turn(server: &mut EventLoop) {
    server.turn(Some(Duration::ZERO)).unwrap();
}

fn key(server: &mut EventLoop, code: u32) {
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    turn(server);
}

/// The record key.
fn record(server: &mut EventLoop) {
    server.input(Input::Backend(Event::Modifiers(MOD_SHIFT)));
    key(server, R);
    server.input(Input::Backend(Event::Modifiers(0)));
    turn(server);
}

fn setup() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    let size = Size { w: 1000, h: 700 };
    server.input(Input::Backend(Event::Resized(size)));
    server.start_look();
    server
}

/// A bar that knows the shell's protocol as of `version`.
fn bar(server: &mut EventLoop, version: u32) -> TestClient {
    let mut bar = TestClient::connect_trusted(server);
    bar.get_registry();
    bar.roundtrip(server);
    let (name, newest) = bar.global("xic_shell_v1").unwrap();
    bar.bind(name, "xic_shell_v1", version.min(newest));
    bar.roundtrip(server);
    bar
}

/// What was started since the start to listen, by its arguments.
fn started(server: &EventLoop) -> Vec<String> {
    let all = server.spawned().iter().filter_map(|command| {
        let args = command.get_args().map(|a| a.to_string_lossy().into_owned());
        let args: Vec<_> = args.skip_while(|a| a != "sound").skip(1).collect();
        (!args.is_empty()).then(|| args.join(" "))
    });
    all.collect()
}

fn labels(bar: &mut TestClient, server: &mut EventLoop) -> Vec<u32> {
    bar.roundtrip(server);
    let seen = std::mem::take(&mut bar.seen).into_iter();
    let kinds = seen.filter_map(|seen| match seen {
        Seen::Label { what, .. } => Some(what.0),
        _ => None,
    });
    kinds.collect()
}

#[test]
fn sound_alone_is_recorded_until_the_key_ends_it_and_not_by_the_lock() {
    let mut server = setup();
    let mut bar = bar(&mut server, u32::MAX);
    let mut told = |server: &mut EventLoop| {
        bar.roundtrip(server);
        let seen = std::mem::take(&mut bar.seen).into_iter();
        let told = seen.filter_map(|seen| match seen {
            Seen::ShellRecording(on, _) => Some(on),
            _ => None,
        });
        told.collect::<Vec<_>>()
    };
    record(&mut server);
    for code in [RIGHT, RIGHT, ENTER] {
        key(&mut server, code);
    }
    assert!(!server.desktop().picking());
    assert_eq!(started(&server), ["record off"]);
    assert_eq!(told(&mut server), [1]);
    server.cover();
    turn(&mut server);
    assert_eq!(told(&mut server), []);
    // The key is not for who is locked out; the shell's dot is not there.
    record(&mut server);
    assert_eq!((started(&server).len(), told(&mut server)), (1, vec![]));
}

#[test]
fn the_lock_ends_a_recording_of_the_screen_and_none_begins_under_it() {
    let mut server = setup();
    record(&mut server);
    key(&mut server, ENTER);
    assert!(server.desktop().recording_since().is_some());
    server.cover();
    turn(&mut server);
    assert!(server.desktop().recording_since().is_none());
    record(&mut server);
    assert!(!server.desktop().picking() && server.desktop().recording_since().is_none());
}

#[test]
fn the_microphone_is_heard_only_if_it_is_asked_for_here() {
    let mut server = setup();
    for (setting, told) in [
        ("clip-microphone", "record off"),
        ("sound-microphone", "record on"),
    ] {
        let (key_of, value) = (setting.to_owned(), "on".to_owned());
        server.input(Input::Set { key: key_of, value });
        record(&mut server);
        for code in [RIGHT, RIGHT, ENTER] {
            key(&mut server, code);
        }
        assert_eq!(started(&server).last().unwrap(), told);
        record(&mut server);
    }
}

#[test]
fn an_older_shell_hears_of_no_kind_it_does_not_know() {
    for (version, there) in [(11, false), (12, true)] {
        let mut server = setup();
        let mut bar = bar(&mut server, version);
        record(&mut server);
        let kinds = labels(&mut bar, &mut server);
        assert!(kinds.contains(&label_kind::AREA));
        assert_eq!(kinds.contains(&label_kind::SOUND), there, "{version}");
    }
}
