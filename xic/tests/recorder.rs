//! Recording anything: what the key does, what the recorder is told and
//! shown, and when it ends.

mod client;

use std::os::unix::fs::FileExt;
use std::time::Duration;

use client::{Capture, Graphics, Heard, Seen, TestClient, Window};
use layout::{Rect, Size, WindowId};
use wire::proto::{xdg_toplevel, xic_shell_v1};
use xic::backend::Event;
use xic::desktop::recording::Recorded;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

const SIZE: Size = Size { w: 400, h: 300 };
const MOD: u32 = 64;
const SHIFT: u32 = 1;
const R: u32 = 19;
const ESC: u32 = 1;
const ENTER: u32 = 28;
const F9: u32 = 67;
const LEFT: u32 = 0x110;
const RED: u32 = 0x00c0_2010;
const JUNK: u32 = 0x00ab_cdef;

struct Setup {
    server: EventLoop,
    app: TestClient,
    bar: TestClient,
    shell: u32,
}

fn setup() -> Setup {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(SIZE)));
    server.start_look();
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    let mut bar = TestClient::connect_trusted(&mut server);
    bar.get_registry();
    bar.roundtrip(&mut server);
    let shell = bar.bound("xic_shell_v1");
    bar.roundtrip(&mut server);
    let mut setup = Setup {
        server,
        app,
        bar,
        shell,
    };
    setup.turn();
    setup
}

impl Setup {
    fn turn(&mut self) {
        self.server.turn(Some(Duration::ZERO)).unwrap();
    }

    fn send(&mut self, event: Event) {
        self.server.input(Input::Backend(event));
    }

    fn key(&mut self, code: u32) {
        for pressed in [true, false] {
            self.send(Event::Key { code, pressed });
        }
        self.turn();
    }

    /// Mod+Shift+R.
    fn record(&mut self) {
        self.send(Event::Modifiers(MOD | SHIFT));
        self.key(R);
        self.send(Event::Modifiers(0));
        self.turn();
    }

    fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.send(Event::Pointer {
            x: from.0,
            y: from.1,
        });
        for (pressed, (x, y)) in [(true, to), (false, to)] {
            self.send(Event::Button {
                code: LEFT,
                pressed,
            });
            self.send(Event::Pointer { x, y });
        }
        self.turn();
    }

    fn set(&mut self, key: &str, value: &str) {
        let (key, value) = (key.to_owned(), value.to_owned());
        self.server.input(Input::Set { key, value });
    }

    /// A window of `app_id` that is red where it draws.
    fn open(&mut self, app_id: &str, fullscreen: bool) -> Window {
        let s = self.app.shell();
        self.app.roundtrip(&mut self.server);
        let window = self.app.unmapped(s);
        let toplevel = window.toplevel;
        self.app.send(|out| {
            xdg_toplevel::req::set_app_id(out, toplevel, app_id)?;
            xdg_toplevel::req::set_title(out, toplevel, "A title")?;
            match fullscreen {
                true => xdg_toplevel::req::set_fullscreen(out, toplevel, None),
                false => Ok(()),
            }
        });
        self.app.commit(window.surface);
        self.app.pump(&mut self.server);
        self.app.acknowledge(window.xdg);
        let (buffer, _) = self.app.picture(s.graphics, (SIZE.w, SIZE.h), RED);
        self.app.attach(window.surface, Some(buffer));
        self.app.commit(window.surface);
        self.app.roundtrip(&mut self.server);
        self.turn();
        window
    }

    fn close(&mut self, window: Window) {
        self.app.attach(window.surface, None);
        self.app.commit(window.surface);
        self.app.roundtrip(&mut self.server);
        self.turn();
    }

    fn window(&self) -> WindowId {
        self.server.desktop().layout().focus().unwrap()
    }

    /// What each recorder started was told.
    fn started(&self) -> Vec<Vec<String>> {
        let all = self.server.spawned().iter().map(|command| {
            let args = command.get_args();
            let args = args.map(|a| a.to_string_lossy().into_owned());
            args.skip_while(|a| a != "record").skip(1).collect()
        });
        all.filter(|args: &Vec<String>| !args.is_empty()).collect()
    }

    /// What the bar heard of recordings since the last call.
    fn told(&mut self) -> Vec<(u32, u32)> {
        self.bar.roundtrip(&mut self.server);
        let all = std::mem::take(&mut self.bar.seen).into_iter();
        all.filter_map(|seen| match seen {
            Seen::ShellRecording(on, past) => Some((on, past)),
            _ => None,
        })
        .collect()
    }

    fn recorder(&mut self, what: Recorded) -> Recorder {
        let mut c = TestClient::connect_trusted(&mut self.server);
        c.get_registry();
        c.roundtrip(&mut self.server);
        let graphics = c.graphics();
        let capture = c.capture_globals();
        c.roundtrip(&mut self.server);
        assert!(self.server.show_as_recorded(c.id, what));
        let mut recorder = Recorder {
            c,
            graphics,
            session: 0,
            size: (0, 0),
        };
        recorder.begin(self, capture);
        recorder
    }
}

/// The program that records, as a client.
struct Recorder {
    c: TestClient,
    graphics: Graphics,
    session: u32,
    size: (i32, i32),
}

impl Recorder {
    fn begin(&mut self, on: &mut Setup, capture: Capture) {
        self.session = self.c.capture_session(capture, 0);
        let heard = self.c.heard(&mut on.server, self.session);
        let Heard::Size(w, h) = heard[0] else {
            panic!("{heard:?}");
        };
        self.size = (w as i32, h as i32);
    }

    /// The picture it is shown now, if any.
    fn picture(&mut self, on: &mut Setup) -> Option<Vec<u32>> {
        let (buffer, file) = self.c.picture(self.graphics, self.size, JUNK);
        let frame = self.c.capture_frame(self.session);
        self.c.attach_capture(frame, buffer);
        self.c.take(frame);
        let ready = self.c.heard(&mut on.server, frame).contains(&Heard::Ready);
        self.c.end_frame(frame);
        let mut bytes = vec![0; (self.size.0 * self.size.1 * 4) as usize];
        file.read_exact_at(&mut bytes, 0).unwrap();
        let words = bytes.as_chunks::<4>().0.iter();
        let words = words.map(|&w| u32::from_ne_bytes(w) & 0x00ff_ffff);
        ready.then(|| words.collect())
    }
}

#[test]
fn the_key_has_the_user_pick_and_pressed_again_ends_the_recording() {
    let mut s = setup();
    assert_eq!(s.told(), []);
    s.record();
    assert!(s.server.desktop().picking() && s.started().is_empty());
    s.key(ENTER);
    let screen = ["nested", "screen", "60", "all", "off", "", "0", "Screen"];
    assert_eq!(s.started(), [screen]);
    assert!(!s.server.desktop().picking());
    assert_eq!(s.told(), [(1, 0)]);
    s.record();
    assert!(!s.server.desktop().picking());
    assert_eq!(s.told(), [(0, 0)]);
    assert_eq!(s.started().len(), 1);
}

#[test]
fn a_bar_that_comes_later_hears_how_long_it_has_been() {
    let mut s = setup();
    s.record();
    s.key(ENTER);
    s.server.advance(Duration::from_secs(5));
    s.bar = TestClient::connect_trusted(&mut s.server);
    s.bar.get_registry();
    s.bar.roundtrip(&mut s.server);
    s.shell = s.bar.bound("xic_shell_v1");
    assert_eq!(s.told(), [(1, 5000)]);
}

#[test]
fn the_shell_can_ask_for_what_the_key_does() {
    let mut s = setup();
    let shell = s.shell;
    let ask = |s: &mut Setup| {
        s.bar.send(|out| xic_shell_v1::req::record(out, shell));
        s.bar.roundtrip(&mut s.server);
        s.turn();
    };
    ask(&mut s);
    s.key(ENTER);
    assert_eq!(s.told(), [(1, 0)]);
    ask(&mut s);
    assert_eq!(s.told(), [(0, 0)]);
}

#[test]
fn escape_and_the_key_itself_leave_with_nothing_recorded() {
    let mut s = setup();
    for leave in [Setup::record as fn(&mut Setup), |s| s.key(ESC)] {
        s.record();
        assert!(s.server.desktop().picking());
        leave(&mut s);
        assert!(!s.server.desktop().picking());
    }
    assert!(s.started().is_empty() && s.told().is_empty());
}

#[test]
fn a_game_played_is_recorded_at_once_and_ends_with_its_window() {
    let mut s = setup();
    s.set("record-key", "F9");
    let game = s.open("steam_app_1", true);
    s.key(F9);
    assert!(!s.server.desktop().picking());
    let pid = std::process::id().to_string();
    let args = [
        "nested",
        "game",
        "60",
        "all",
        "off",
        "steam_app_1",
        &pid,
        "A title",
    ];
    assert_eq!(s.started(), [args]);
    assert_eq!(s.told(), [(1, 0)]);
    s.close(game);
    assert_eq!(s.told(), [(0, 0)]);
}

#[test]
fn a_click_records_the_window_and_a_drag_a_part_of_the_screen() {
    let mut s = setup();
    s.open("term", false);
    let at = s.server.desktop().window_pixels(s.window()).unwrap();
    let middle = (at.loc.x + at.size.w / 2, at.loc.y + at.size.h / 2);
    s.record();
    s.drag(middle, middle);
    assert_eq!(s.started()[0][1], "window");
    assert_eq!(s.started()[0][7], "A title");
    s.record();
    s.record();
    s.drag((10, 10), (250, 200));
    assert_eq!(s.started()[1][1], "screen");
}

#[test]
fn a_part_of_the_screen_is_shown_as_it_is_there() {
    let mut s = setup();
    s.open("steam_app_1", true);
    let (_, whole) = s.server.picture();
    let rect = Rect::new(30, 20, 201, 101);
    let mut recorder = s.recorder(Recorded::Region { monitor: 0, rect });
    // The even part of it.
    assert_eq!(recorder.size, (200, 100));
    let part = recorder.picture(&mut s).unwrap();
    for (x, y) in [(0, 0), (199, 0), (0, 99), (120, 50)] {
        let there = whole[((y + 20) * SIZE.w + x + 30) as usize] & 0x00ff_ffff;
        assert_eq!(part[(y * 200 + x) as usize], there, "{x} {y}");
    }
}

#[test]
fn a_window_is_shown_alone_under_another_and_not_under_the_lock() {
    let mut s = setup();
    s.open("steam_app_1", true);
    let window = s.window();
    let mut recorder = s.recorder(Recorded::Window(window));
    assert_eq!(recorder.size, (SIZE.w, SIZE.h));
    let picture = recorder.picture(&mut s).unwrap();
    assert!(picture.iter().all(|&p| p == RED));
    // Another in front of it is in no picture.
    s.open("term", false);
    let mut late = s.recorder(Recorded::Window(window));
    let picture = late.picture(&mut s).unwrap();
    assert!(picture.iter().all(|&p| p == RED));
    s.server.cover();
    s.turn();
    let mut locked = s.recorder(Recorded::Window(window));
    assert_eq!(locked.picture(&mut s), None);
}

#[test]
fn a_window_that_grows_is_fitted_into_the_same_picture() {
    let mut s = setup();
    let app = s.open("term", false);
    let window = s.window();
    let before = s.server.desktop().window_pixels(window).unwrap().size;
    let mut recorder = s.recorder(Recorded::Window(window));
    let size = recorder.size;
    assert_eq!(size, (before.w & !1, before.h & !1));
    assert_eq!(recorder.picture(&mut s).unwrap()[0], RED);
    let toplevel = app.toplevel;
    s.app
        .send(|out| xdg_toplevel::req::set_fullscreen(out, toplevel, None));
    s.app.pump(&mut s.server);
    s.app.acknowledge(app.xdg);
    s.app.commit(app.surface);
    s.app.roundtrip(&mut s.server);
    s.server.advance(Duration::from_secs(1));
    s.turn();
    let after = s.server.desktop().window_pixels(window).unwrap().size;
    assert_eq!((after.w, after.h), (SIZE.w, SIZE.h));
    // Not as wide as before for its height: black on both sides.
    let picture = recorder.picture(&mut s).unwrap();
    let row = &picture[(size.1 / 2 * size.0) as usize..][..size.0 as usize];
    let (left, right) = (row[..10].to_vec(), row[row.len() - 10..].to_vec());
    assert_eq!((left[0], right[9]), (0, 0), "{left:x?} {right:x?}");
    assert_eq!((left[9], right[0]), (RED, RED), "{left:x?} {right:x?}");
}

#[test]
fn the_lock_ends_a_recording_and_none_begins_under_it() {
    let mut s = setup();
    s.record();
    s.key(ENTER);
    s.told();
    s.server.cover();
    s.turn();
    assert_eq!(s.told(), [(0, 0)]);
    s.record();
    assert_eq!(s.started().len(), 1);
}
