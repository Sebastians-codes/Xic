//! When a game's last seconds are kept, and those of all sound, and when they
//! are saved.

mod client;

use std::time::Duration;

use client::{TestClient, Window, screen};
use wire::proto::xdg_toplevel;
use xic::backend::Event;
use xic::backend::clip::{PAUSE, RESUME, SAVE};
use xic::event_loop::{EventLoop, Input};

const F9: u32 = 67;

struct Played {
    server: EventLoop,
    app: TestClient,
}

fn played() -> Played {
    let mut server = screen();
    server.start_look();
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    Played { server, app }
}

impl Played {
    fn set(&mut self, key: &str, value: &str) {
        let (key, value) = (key.to_owned(), value.to_owned());
        self.server.input(Input::Set { key, value });
    }

    fn open(&mut self, app_id: &str, fullscreen: bool) -> Window {
        let s = self.app.shell();
        self.app.roundtrip(&mut self.server);
        let window = self.app.unmapped(s);
        let toplevel = window.toplevel;
        self.app.send(|out| {
            xdg_toplevel::req::set_app_id(out, toplevel, app_id)?;
            xdg_toplevel::req::set_title(out, toplevel, "A game")?;
            match fullscreen {
                true => xdg_toplevel::req::set_fullscreen(out, toplevel, None),
                false => Ok(()),
            }
        });
        self.app.commit(window.surface);
        self.app.pump(&mut self.server);
        self.app.acknowledge(window.xdg);
        let buffer = self.app.buffer(s.graphics);
        self.app.attach(window.surface, Some(buffer));
        self.app.commit(window.surface);
        self.app.roundtrip(&mut self.server);
        window
    }

    fn press(&mut self, code: u32) {
        for pressed in [true, false] {
            let event = Event::Key { code, pressed };
            self.server.input(Input::Backend(event));
        }
    }

    /// The arguments of what was started since the start, by its first two.
    fn started(&self, what: &str) -> Vec<Vec<String>> {
        let all = self.server.spawned().iter().map(|command| {
            let args = command.get_args().skip(3);
            args.map(|a| a.to_string_lossy().into_owned()).collect()
        });
        all.filter(|args: &Vec<String>| args.iter().any(|a| a == what))
            .collect()
    }
}

#[test]
fn a_fullscreen_game_is_kept_from_when_it_is_played_until_it_is_closed() {
    let mut p = played();
    p.set("clips", "on");
    p.set("clip-seconds", "45");
    p.set("clip-rate", "120");
    let game = p.open("steam_app_1", true);
    // The window's program is this very test.
    let pid = std::process::id().to_string();
    let started = p.started("clip");
    let [args] = &started[..] else {
        panic!("one recorder: {started:?}");
    };
    assert_eq!(
        args[3..],
        [
            "45",
            "60",
            "120",
            "all",
            "off",
            "steam_app_1",
            &pid,
            "A game"
        ]
    );
    assert_eq!(p.server.clip_orders(), Some(&[][..]));
    p.app.attach(game.surface, None);
    p.app.commit(game.surface);
    p.app.roundtrip(&mut p.server);
    assert_eq!(p.server.clip_orders(), None);
}

#[test]
fn nothing_is_kept_when_off_or_for_what_is_no_fullscreen_game() {
    let mut p = played();
    p.open("steam_app_1", true);
    assert!(p.started("clip").is_empty(), "off from the start");
    for (app, fullscreen) in [("steam_app_1", false), ("firefox", true)] {
        let mut p = played();
        p.set("clips", "on");
        p.open(app, fullscreen);
        assert!(p.started("clip").is_empty(), "{app} {fullscreen}");
    }
}

#[test]
fn the_chosen_key_saves_and_is_not_the_game_s() {
    let mut p = played();
    p.set("clips", "on");
    p.set("clip-key", "F9");
    p.open("steam_app_1", true);
    p.press(F9);
    assert_eq!(p.server.clip_orders(), Some(&[SAVE][..]));
    assert!(p.started("No clip saved").is_empty());
}

#[test]
fn another_window_in_front_gets_into_no_clip_but_what_is_kept_can_be_saved() {
    let mut p = played();
    p.set("clips", "on");
    p.set("clip-key", "F9");
    let game = p.open("steam_app_1", true);
    let other = p.open("firefox", false);
    p.press(F9);
    p.app.attach(other.surface, None);
    p.app.commit(other.surface);
    p.app.roundtrip(&mut p.server);
    assert_eq!(p.server.clip_orders(), Some(&[PAUSE, SAVE, RESUME][..]));
    assert_eq!(p.started("clip").len(), 1);
    let _ = game;
}

#[test]
fn asked_with_no_game_or_switched_off_the_user_is_told_why() {
    let mut p = played();
    p.set("clips", "on");
    p.set("clip-key", "F9");
    p.press(F9);
    assert_eq!(p.started("No clip saved").len(), 1);
    p.open("steam_app_1", true);
    p.set("clips", "off");
    assert_eq!(p.server.clip_orders(), None);
    // Off, the key is the programs' again.
    p.press(F9);
    assert_eq!(p.started("No clip saved").len(), 1);
}

#[test]
fn sound_is_kept_from_when_it_is_switched_on_without_any_game() {
    let mut p = played();
    assert!(p.started("sound").is_empty(), "off from the start");
    p.set("sound-clips", "on");
    p.set("sound-key", "F9");
    assert_eq!(p.started("sound")[0][2..], ["keep", "30", "off"]);
    p.press(F9);
    p.open("firefox", false);
    // A game changes nothing about it, nor does the lock.
    p.open("steam_app_1", true);
    p.server.cover();
    p.server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(p.server.sound_orders(), Some(&[SAVE][..]));
    assert_eq!(p.started("sound").len(), 1);
    assert!(p.started("clip").is_empty() && p.started("No sound saved").is_empty());
}

#[test]
fn sound_kept_otherwise_is_kept_anew_and_off_not_at_all() {
    let mut p = played();
    p.set("sound-clips", "on");
    p.set("clip-seconds", "60");
    p.set("sound-microphone", "on");
    p.set("clip-megabits", "20");
    let started = p.started("sound");
    let told: Vec<_> = started.iter().map(|args| args[3..].join(" ")).collect();
    assert_eq!(told, ["30 off", "60 off", "60 on"]);
    p.set("sound-clips", "off");
    assert_eq!(p.server.sound_orders(), None);
    // The key is the programs' again, but one with Mod says why.
    p.set("sound-key", "F9");
    p.press(F9);
    assert!(p.started("No sound saved").is_empty());
    p.set("sound-key", "Mod+Shift+A");
    p.server.input(Input::Backend(Event::Modifiers(64 | 1)));
    p.press(30);
    assert_eq!(p.started("No sound saved").len(), 1);
}
