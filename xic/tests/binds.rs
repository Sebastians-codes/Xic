//! What the user has keys do, over xic's shell protocol, and the shell asking
//! which key something is to have.

mod client;

use client::{Seen, TestClient, scratch, screen};
use wire::proto::xic_shell_v1::{caught_outcome, req};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const MOD: u32 = 0x40;

fn shell(server: &mut EventLoop, version: u32) -> (TestClient, u32) {
    let mut shell = TestClient::connect_trusted(server);
    shell.get_registry();
    shell.roundtrip(server);
    let (name, newest) = shell.global("xic_shell_v1").unwrap();
    let id = shell.bind(name, "xic_shell_v1", version.min(newest));
    shell.roundtrip(server);
    shell.seen.clear();
    (shell, id)
}

fn press(server: &mut EventLoop, mask: u32, code: u32) {
    server.input(Input::Backend(Event::Modifiers(mask)));
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    server.input(Input::Backend(Event::Modifiers(0)));
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
}

fn caught(shell: &mut TestClient, server: &mut EventLoop) -> Vec<(String, u32)> {
    shell.roundtrip(server);
    let seen = std::mem::take(&mut shell.seen).into_iter();
    let caught = seen.filter_map(|seen| match seen {
        Seen::Caught(key, outcome) => Some((key, outcome)),
        _ => None,
    });
    caught.collect()
}

fn set(shell: &mut TestClient, server: &mut EventLoop, id: u32, value: &str) -> Vec<String> {
    shell.send(|out| req::set(out, id, "binds", value));
    shell.roundtrip(server);
    let seen = std::mem::take(&mut shell.seen).into_iter();
    let news = seen.filter_map(|seen| match seen {
        Seen::Setting { value, .. } => Some(value),
        Seen::SetRefused(why) => Some(why),
        _ => None,
    });
    news.collect()
}

#[test]
fn what_the_shell_sets_holds_and_is_told_however_long_it_is() {
    let mut server = screen();
    let dir = scratch("bi");
    server.listen(&dir).unwrap();
    let (mut shell, id) = shell(&mut server, u32::MAX);
    let binds = "Mod+X=launcher Mod+Backspace=none";
    assert_eq!(set(&mut shell, &mut server, id, binds), [binds]);
    press(&mut server, MOD, 45);
    press(&mut server, MOD, key::BACKSPACE);
    assert_eq!(server.spawned().len(), 1);
    let why = set(&mut shell, &mut server, id, "Mod+X=nap");
    assert!(why[0].starts_with("binds: \"Mod+X=nap\""), "{why:?}");
    // The longest that is taken, and one that says all that can be wrong.
    let held = ["Mod", "Ctrl", "Alt", "Mod+Ctrl", "Mod+Alt", "Mod+Shift"];
    let bind = |held, key| format!("{held}+{key}=move-to-workspace-10");
    let keys = ('A'..='Z').flat_map(|k| held.map(|h| bind(h, k)));
    let mut all: Vec<String> = keys.collect();
    while all.join(" ").len() > 3500 {
        all.pop();
    }
    let most = all.join(" ");
    assert!(most.len() > 3450);
    assert_eq!(set(&mut shell, &mut server, id, &most), [most]);
    let nonsense = "ö".repeat(1900);
    let why = set(&mut shell, &mut server, id, &nonsense);
    assert_eq!(why.len(), 1);
    shell.roundtrip(&mut server);
}

#[test]
fn a_key_asked_for_is_told_to_shells_that_know_of_it_and_does_nothing() {
    let mut server = screen();
    let dir = scratch("bi");
    server.listen(&dir).unwrap();
    let (mut older, _) = shell(&mut server, 16);
    let (mut shell, id) = shell(&mut server, 17);
    shell.send(|out| req::catch_key(out, id, 1));
    shell.roundtrip(&mut server);
    press(&mut server, MOD, key::W);
    let told = [("Mod+W=next-wallpaper".to_owned(), caught_outcome::FITS)];
    assert_eq!(caught(&mut shell, &mut server), told);
    assert_eq!(caught(&mut older, &mut server), []);
    assert!(server.spawned().is_empty());
    press(&mut server, MOD, key::W);
    assert_eq!(server.spawned().len(), 1);
}

#[test]
fn the_shell_hears_that_none_was_pressed_in_time_and_the_loop_sleeps_again() {
    let mut server = screen();
    let (mut shell, id) = shell(&mut server, 17);
    let rests = server.sleep_limit();
    shell.send(|out| req::catch_key(out, id, 1));
    shell.roundtrip(&mut server);
    let limit = server.sleep_limit().expect("a time to end at");
    assert!(limit.as_secs() <= 10, "{limit:?}");
    server.advance(limit);
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    let none = [("=".to_owned(), caught_outcome::GIVEN_UP)];
    assert_eq!(caught(&mut shell, &mut server), none);
    assert_eq!(server.sleep_limit(), rests);
}

#[test]
fn no_key_of_a_password_is_told() {
    let mut server = screen();
    let (mut shell, id) = shell(&mut server, 17);
    shell.send(|out| req::catch_key(out, id, 1));
    shell.roundtrip(&mut server);
    server.cover();
    server.turn(Some(std::time::Duration::ZERO)).unwrap();
    press(&mut server, 0, key::A);
    let none = [("=".to_owned(), caught_outcome::GIVEN_UP)];
    assert_eq!(caught(&mut shell, &mut server), none);
    shell.send(|out| req::catch_key(out, id, 1));
    shell.roundtrip(&mut server);
    press(&mut server, 0, key::A);
    assert_eq!(caught(&mut shell, &mut server), none);
}
