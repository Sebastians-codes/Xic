//! Keys that are the shell's own wherever the user is.

mod client;

use std::time::Duration;

use client::{Seen, TestClient};
use layout::Size;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

const ALT: u32 = 8;
const MOD_SHIFT: u32 = 64 | 1;
const NUM_1: u32 = 79;
const F10: u32 = 68;
const P: u32 = 25;

fn turn(server: &mut EventLoop) {
    server.turn(Some(Duration::ZERO)).unwrap();
}

fn press(server: &mut EventLoop, held: u32, code: u32) {
    server.input(Input::Backend(Event::Modifiers(held)));
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    server.input(Input::Backend(Event::Modifiers(0)));
    turn(server);
}

fn setup(keys: &str) -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    let size = Size { w: 1000, h: 700 };
    server.input(Input::Backend(Event::Resized(size)));
    server.start_look();
    let (key, value) = ("shell-keys".to_owned(), keys.to_owned());
    server.input(Input::Set { key, value });
    server
}

fn shell(server: &mut EventLoop, version: u32) -> TestClient {
    let mut shell = TestClient::connect_trusted(server);
    shell.get_registry();
    shell.roundtrip(server);
    let (name, newest) = shell.global("xic_shell_v1").unwrap();
    shell.bind(name, "xic_shell_v1", version.min(newest));
    shell.roundtrip(server);
    shell.seen.clear();
    shell
}

fn told(shell: &mut TestClient, server: &mut EventLoop) -> Vec<String> {
    shell.roundtrip(server);
    let seen = std::mem::take(&mut shell.seen).into_iter();
    let keys = seen.filter_map(|seen| match seen {
        Seen::ShellKey(key) => Some(key),
        _ => None,
    });
    keys.collect()
}

#[test]
fn the_shell_is_told_of_its_keys_and_of_no_other() {
    let mut server = setup("Num1 Alt+F10");
    let mut shell = shell(&mut server, u32::MAX);
    press(&mut server, 0, NUM_1);
    press(&mut server, ALT, F10);
    for (held, code) in [(ALT, NUM_1), (0, F10), (0, P)] {
        press(&mut server, held, code);
    }
    assert_eq!(told(&mut shell, &mut server), ["Num1", "Alt+F10"]);
}

#[test]
fn a_key_of_the_clips_stays_theirs() {
    let mut server = setup("Mod+Shift+P Num1");
    let mut shell = shell(&mut server, u32::MAX);
    press(&mut server, MOD_SHIFT, P);
    press(&mut server, 0, NUM_1);
    assert_eq!(told(&mut shell, &mut server), ["Num1"]);
}

#[test]
fn nothing_is_told_behind_the_lock_nor_to_an_older_shell() {
    let mut server = setup("Num1");
    let mut older = shell(&mut server, 12);
    let mut shell = shell(&mut server, 13);
    press(&mut server, 0, NUM_1);
    assert_eq!(told(&mut older, &mut server), [""; 0]);
    assert_eq!(told(&mut shell, &mut server), ["Num1"]);
    server.cover();
    turn(&mut server);
    press(&mut server, 0, NUM_1);
    assert_eq!(told(&mut shell, &mut server), [""; 0]);
}
