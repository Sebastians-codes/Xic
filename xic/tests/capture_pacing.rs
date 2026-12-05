//! How often a screen being captured is captured, with xic nested in a host:
//! no more often than it shows pictures, however fast they are asked for.

mod client;
mod host;

use std::time::Duration;

use client::{Capture, Graphics, Heard, TestClient, scratch};
use host::Host;
use wire::proto::ext_image_copy_capture_manager_v1::options;
use xic::backend::xcursor::Themes;
use xic::desktop::Options;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const SIZE: (i32, i32) = (320, 240);
/// The host's display, 100 Hz.
const REFRESH: Duration = Duration::from_millis(10);

struct Shared {
    host: Host,
    server: EventLoop,
    tool: TestClient,
    graphics: Graphics,
    session: u32,
    last: Option<u32>,
}

fn shared(options: u32) -> Shared {
    let nothing = Options {
        demo: 2,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start(SIZE, nothing);
    host.display.refresh = Some(REFRESH.as_nanos() as u32);
    server.input(Input::Set {
        key: "animations".into(),
        value: "off".into(),
    });
    let empty = scratch("capture-pacing");
    server.capture_pointer(Themes::new(None, empty.to_str(), None), 8);
    host.pump(&mut server);
    let mut tool = TestClient::connect_trusted(&mut server);
    tool.get_registry();
    tool.roundtrip(&mut server);
    let graphics = tool.graphics();
    let capture: Capture = tool.capture_globals();
    let session = tool.capture_session(capture, options);
    tool.heard(&mut server, session);
    Shared {
        host,
        server,
        tool,
        graphics,
        session,
        last: None,
    }
}

impl Shared {
    /// Asks for the next picture, as a screen share does as soon as it has
    /// one.
    fn ask(&mut self) -> u32 {
        if let Some(frame) = self.last.take() {
            self.tool.end_frame(frame);
        }
        let (buffer, _) = self.tool.picture(self.graphics, SIZE, 0);
        let frame = self.tool.capture_frame(self.session);
        self.tool.attach_capture(frame, buffer);
        self.tool.take(frame);
        self.last = Some(frame);
        frame
    }

    fn ready(&mut self, frame: u32) -> bool {
        let heard = self.tool.heard(&mut self.server, frame);
        heard.last() == Some(&Heard::Ready)
    }

    /// Mod and the key, as the host's keyboard sends them.
    fn press(&mut self, code: u32) {
        self.host.modifiers(0x40);
        self.host.key(code);
        self.host.modifiers(0);
        self.hear();
    }

    /// What the host said reaches xic.
    fn hear(&mut self) {
        self.host.exchange(&mut self.server);
    }
}

#[test]
fn a_moving_picture_is_captured_once_for_each_shown_however_fast_asked() {
    let mut s = shared(0);
    let first = s.ask();
    assert!(s.ready(first));
    s.host.refresh(&mut s.server);
    s.hear();
    s.server.input(Input::Set {
        key: "animations".into(),
        value: "on".into(),
    });
    // A window shrinks out as it closes: its first picture goes to the host.
    s.press(key::Q);
    assert!(s.server.desktop().animating());
    let second = s.ask();
    assert!(s.ready(second));
    // Time passes, so the window has grown, but the host has not asked for
    // another picture.
    s.server.advance(2 * REFRESH);
    s.hear();
    let third = s.ask();
    assert!(!s.ready(third), "captured ahead of the display");
    s.host.refresh(&mut s.server);
    s.hear();
    assert!(s.ready(third));
}

#[test]
fn a_pointer_that_only_moves_is_captured_once_a_refresh() {
    let mut s = shared(options::PAINT_CURSORS);
    s.host.enter_pointer();
    s.host.motion(20, 20);
    s.hear();
    let first = s.ask();
    assert!(s.ready(first));
    s.host.refresh(&mut s.server);
    s.server.advance(2 * REFRESH);
    s.hear();
    let second = s.ask();
    s.host.motion(60, 60);
    s.hear();
    assert!(s.ready(second), "a refresh has passed since the last");
    let third = s.ask();
    s.host.motion(90, 90);
    s.hear();
    assert!(!s.ready(third), "twice within a refresh");
    s.server.advance(2 * REFRESH);
    s.hear();
    assert!(s.ready(third));
}
