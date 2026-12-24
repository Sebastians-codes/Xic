//! A share between xic itself, headless, and a stand-in for PipeWire.

use layout::Size;
use pipewire::parameter::Picture;

use super::*;
use crate::backend::Event;
use crate::backend::pipewire::tests::Server;
use crate::backend::screencast::screen::Wanted;
use crate::event_loop::{EventLoop, Input};
use crate::input::bindings::key;
use crate::server::Settings;

const PICTURE: Picture = Picture {
    width: 64,
    height: 32,
    rate: 60,
};

struct Rig {
    xic: EventLoop,
    server: Server,
    share: Share,
    now: Duration,
}

fn exchange(xic: &mut EventLoop, screen: &mut Screen) -> Option<Heard> {
    for _ in 0..8 {
        xic.turn(Some(Duration::ZERO)).unwrap();
        screen.read().unwrap();
    }
    screen.hear()
}

/// A connection to xic whose user picked the monitor.
fn picked(xic: &mut EventLoop) -> (Screen, Picked) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    xic.connect_trusted(theirs).unwrap();
    let mut screen = Screen::new(ours).unwrap();
    assert_eq!(exchange(xic, &mut screen), Some(Heard::Monitors));
    let wanted = Wanted {
        screens: true,
        windows: false,
        app: String::new(),
    };
    screen.ask_user(&wanted).unwrap();
    assert_eq!(exchange(xic, &mut screen), None);
    for code in [key::RIGHT, key::ENTER] {
        for pressed in [true, false] {
            xic.input(Input::Backend(Event::Key { code, pressed }));
        }
    }
    match exchange(xic, &mut screen) {
        Some(Heard::Picked(picked)) => (screen, picked),
        other => panic!("{other:?}"),
    }
}

impl Rig {
    fn new() -> Self {
        let mut xic = EventLoop::headless(Settings::default());
        let size = Size { w: 64, h: 32 };
        xic.input(Input::Backend(Event::Resized(size)));
        let (screen, picked) = picked(&mut xic);
        let (server, socket) = Server::alone(1);
        let share = Share::new(screen, picked, false, socket).unwrap();
        let mut rig = Rig {
            xic,
            server,
            share,
            now: Duration::from_secs(1),
        };
        rig.go_on();
        rig
    }

    /// A viewer agrees on a picture and is given its buffers.
    fn linked(&mut self) {
        self.server.begin();
        self.server.agree(PICTURE);
        self.go_on();
        self.server.link();
        self.go_on();
    }

    fn go_on(&mut self) -> Vec<Said> {
        let mut said = Vec::new();
        for _ in 0..8 {
            self.now += Duration::from_millis(20);
            self.share.turn(self.now, &mut said).unwrap();
            self.xic.turn(Some(Duration::ZERO)).unwrap();
        }
        said
    }
}

#[test]
fn a_viewer_is_handed_the_monitor_s_picture() {
    let mut rig = Rig::new();
    assert!(!rig.share.wants());
    rig.linked();
    assert!(rig.server.view(false).is_some());
    // The next is asked for already, and waits for a change.
    rig.go_on();
    assert!(rig.share.screen.waiting());
}

#[test]
fn one_that_paused_gets_a_picture_at_once_though_nothing_changed() {
    let mut rig = Rig::new();
    rig.linked();
    rig.server.view(false);
    rig.go_on();
    rig.server.command(1);
    rig.go_on();
    assert!(rig.share.due(rig.now).is_none());
    rig.server.command(2);
    rig.go_on();
    assert!(rig.server.view(false).is_some());
}

#[test]
fn with_every_picture_held_none_is_drawn_and_it_looks_again_soon() {
    let mut rig = Rig::new();
    rig.linked();
    for _ in 0..4 {
        assert!(rig.server.view(true).is_some());
        // Something new to capture each time.
        rig.share.afresh().unwrap();
        rig.go_on();
    }
    assert!(!rig.share.screen.waiting());
    assert_eq!(rig.share.due(rig.now), Some(rig.now + AGAIN));
}

#[test]
fn a_viewer_s_rate_bounds_how_often_xic_is_asked() {
    let mut rig = Rig::new();
    rig.share.picked.refresh = 165_000;
    rig.linked();
    let asked = rig.now + Duration::from_secs(1);
    rig.share.pace.asked(asked);
    let step = Duration::from_secs_f64(1.0 / 60.0);
    assert_eq!(rig.share.pace.due(), asked + step);
}
