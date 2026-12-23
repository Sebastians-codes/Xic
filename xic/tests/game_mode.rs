//! What goes on while a game is played (SPEC.md, Game mode).

mod client;

use std::fs::File;
use std::time::Duration;

use client::{Scratch, Seen, TestClient, Window, screen};
use wire::codec::{Error, Out};
use wire::proto::xdg_toplevel;
use xic::desktop;
use xic::event_loop::{EventLoop, Input};
use xic::night::NEUTRAL;

/// What an app asks of its window before it shows it.
trait Ask: FnOnce(&mut Out, u32) -> Result<(), Error> {}
impl<F: FnOnce(&mut Out, u32) -> Result<(), Error>> Ask for F {}

struct Played {
    server: EventLoop,
    /// A bar, which hears the shell protocol.
    bar: TestClient,
    app: TestClient,
    dir: Scratch,
}

/// A server with the night light on at all hours and a lock file to hold.
fn played(name: &str) -> Played {
    let mut server = screen();
    server.start_look();
    let dir = client::scratch(name);
    server.hold_games_at(dir.join("xic-game"));
    set(&mut server, "night-hours", "always");
    set(&mut server, "night-light", "on");
    let mut bar = TestClient::connect_trusted(&mut server);
    bar.get_registry();
    bar.roundtrip(&mut server);
    bar.bound("xic_shell_v1");
    bar.roundtrip(&mut server);
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    Played {
        server,
        bar,
        app,
        dir,
    }
}

fn set(server: &mut EventLoop, key: &str, value: &str) {
    let (key, value) = (key.to_owned(), value.to_owned());
    server.input(Input::Set { key, value });
}

impl Played {
    fn open(&mut self, app_id: &str, fullscreen: bool) -> Window {
        self.open_as(app_id, |out, toplevel| match fullscreen {
            true => xdg_toplevel::req::set_fullscreen(out, toplevel, None),
            false => Ok(()),
        })
    }

    fn open_as(&mut self, app_id: &str, ask: impl Ask) -> Window {
        let s = self.app.shell();
        self.app.roundtrip(&mut self.server);
        let window = self.app.unmapped(s);
        let toplevel = window.toplevel;
        self.app
            .send(|out| xdg_toplevel::req::set_app_id(out, toplevel, app_id));
        self.app.send(|out| ask(out, toplevel));
        self.app.commit(window.surface);
        self.app.pump(&mut self.server);
        self.app.acknowledge(window.xdg);
        let buffer = self.app.buffer(s.graphics);
        self.app.attach(window.surface, Some(buffer));
        self.app.commit(window.surface);
        self.app.roundtrip(&mut self.server);
        window
    }

    fn close(&mut self, window: &Window) {
        self.app.attach(window.surface, None);
        self.app.commit(window.surface);
        self.app.roundtrip(&mut self.server);
    }

    fn wait(&mut self, seconds: u64) {
        self.server.advance(Duration::from_secs(seconds));
        self.app.roundtrip(&mut self.server);
    }

    /// What the shell was told about notifications since last asked.
    fn told(&mut self) -> Vec<u32> {
        self.bar.roundtrip(&mut self.server);
        let all = std::mem::take(&mut self.bar.seen).into_iter();
        all.filter_map(|seen| match seen {
            Seen::ShellQuiet(quiet) => Some(quiet),
            _ => None,
        })
        .collect()
    }

    fn warm(&self) -> bool {
        self.server.kelvin(desktop::OWN) != NEUTRAL
    }

    /// Whether builds are told of a game: somebody holds the file's lock.
    fn held(&self) -> bool {
        File::open(self.dir.join("xic-game")).is_ok_and(|file| file.try_lock_shared().is_err())
    }
}

#[test]
fn a_fullscreen_game_with_the_focus_quiets_what_would_disturb_it() {
    let mut p = played("on");
    assert!(p.told().is_empty() && p.warm() && !p.held());
    p.open("gamescope", true);
    assert_eq!(p.told(), [1]);
    assert!(!p.warm() && p.held());
}

#[test]
fn a_game_in_a_window_and_a_fullscreen_video_change_nothing() {
    for (name, app, fullscreen) in [
        ("windowed", "gamescope", false),
        ("video", "mpv", true),
        ("browser", "brave-browser", true),
    ] {
        let mut p = played(name);
        p.open(app, fullscreen);
        assert!(p.told().is_empty() && p.warm() && !p.held(), "{name}");
    }
}

#[test]
fn a_game_in_a_window_over_a_fullscreen_browser_changes_nothing() {
    let mut p = played("over");
    p.open("brave-browser", true);
    let fixed = |out: &mut Out, toplevel| {
        xdg_toplevel::req::set_min_size(out, toplevel, 400, 300)?;
        xdg_toplevel::req::set_max_size(out, toplevel, 400, 300)
    };
    p.open_as("gamescope", fixed);
    assert!(p.told().is_empty() && p.warm() && !p.held());
}

#[test]
fn leaving_a_game_for_a_moment_flicks_nothing_off() {
    let mut p = played("moment");
    p.open("gamescope", true);
    p.told();
    let other = p.open("org.example.app", false);
    p.wait(1);
    assert!(!p.warm() && p.held());
    p.close(&other);
    p.wait(10);
    assert!(p.told().is_empty() && !p.warm() && p.held());
}

#[test]
fn all_comes_back_a_few_seconds_after_the_focus_left_the_game() {
    let mut p = played("left");
    p.open("gamescope", true);
    p.told();
    p.open("org.example.app", false);
    p.wait(2);
    assert!(p.held());
    p.wait(2);
    assert_eq!(p.told(), [0]);
    assert!(p.warm() && !p.held());
}

#[test]
fn all_comes_back_at_once_when_the_game_is_closed() {
    let mut p = played("closed");
    let game = p.open("gamescope", true);
    p.told();
    p.close(&game);
    assert_eq!(p.told(), [0]);
    assert!(p.warm() && !p.held());
}

#[test]
fn each_part_and_the_whole_can_be_turned_off() {
    let mut p = played("settings");
    p.open("gamescope", true);
    p.told();
    let states = |p: &mut Played| (p.told(), p.warm(), p.held());
    set(&mut p.server, "game-night-light", "off");
    assert_eq!(states(&mut p), (vec![], true, true));
    set(&mut p.server, "game-builds", "off");
    assert_eq!(states(&mut p), (vec![], true, false));
    set(&mut p.server, "game-notifications", "off");
    assert_eq!(states(&mut p), (vec![0], true, false));
    for part in ["game-night-light", "game-builds", "game-notifications"] {
        set(&mut p.server, part, "on");
    }
    assert_eq!(states(&mut p), (vec![1], false, true));
    set(&mut p.server, "game-mode", "off");
    assert_eq!(states(&mut p), (vec![0], true, false));
    set(&mut p.server, "game-mode", "on");
    assert_eq!(states(&mut p), (vec![1], false, true));
}

#[test]
fn a_shell_that_starts_during_a_game_is_told() {
    let mut p = played("late");
    p.open("gamescope", true);
    let mut second = TestClient::connect_trusted(&mut p.server);
    second.get_registry();
    second.roundtrip(&mut p.server);
    second.bound("xic_shell_v1");
    second.roundtrip(&mut p.server);
    assert!(
        second.seen.contains(&Seen::ShellQuiet(1)),
        "{:?}",
        second.seen
    );
}

#[test]
fn a_game_s_lock_goes_with_xic() {
    let mut p = played("gone");
    p.open("gamescope", true);
    p.told();
    assert!(p.held());
    let Played { server, dir, .. } = p;
    drop(server);
    let file = File::open(dir.join("xic-game")).unwrap();
    assert!(file.try_lock_shared().is_ok());
}
