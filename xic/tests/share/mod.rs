//! A user, an app with windows, the shell and a program that shares, over a
//! headless xic.

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::time::Duration;

use crate::client::{Graphics, Heard, Seen, Shell, TestClient, Window};
use layout::{Rect, Size, WindowId};
use wire::proto::wl_surface;
use wire::proto::xic_picker_v1::kind::{OUTPUT, WINDOW};
use wire::proto::xic_shell_v1::label_kind;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

/// Enough for the panel to have windows on it.
pub const SIZE: Size = Size { w: 1000, h: 700 };
pub const LOGO: u32 = 64;
pub const ESC: u32 = 1;
pub const TWO: u32 = 3;
pub const ENTER: u32 = 28;
pub const F: u32 = 33;
pub const RIGHT: u32 = 106;
pub const LEFT_BUTTON: u32 = 0x110;
pub const RIGHT_BUTTON: u32 = 0x111;
pub const RED: u32 = 0x00c0_2010;
pub const BLUE: u32 = 0x0010_20c0;
pub const JUNK: u32 = 0x00ab_cdef;

pub struct Rig {
    pub server: EventLoop,
    pub app: TestClient,
    pub shell: Shell,
    pub bar: TestClient,
    pub portal: Portal,
}

/// The program that shares.
pub struct Portal {
    pub c: TestClient,
    pub graphics: Graphics,
    pub picker: u32,
    pub manager: u32,
}

/// A window being captured.
pub struct Share {
    pub session: u32,
    pub size: (i32, i32),
}

pub fn portal(server: &mut EventLoop) -> Portal {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let graphics = c.graphics();
    let picker = c.bound("xic_picker_v1");
    let manager = c.bound("ext_image_copy_capture_manager_v1");
    c.roundtrip(server);
    Portal {
        c,
        graphics,
        picker,
        manager,
    }
}

pub fn rig() -> Rig {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(SIZE)));
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    let shell = app.shell();
    app.roundtrip(&mut server);
    let mut bar = TestClient::connect_trusted(&mut server);
    bar.get_registry();
    bar.roundtrip(&mut server);
    bar.bound("xic_shell_v1");
    bar.roundtrip(&mut server);
    let portal = portal(&mut server);
    Rig {
        server,
        app,
        shell,
        bar,
        portal,
    }
}

impl Rig {
    pub fn turn(&mut self) {
        self.server.turn(Some(Duration::ZERO)).unwrap();
    }

    pub fn send(&mut self, event: Event) {
        self.server.input(Input::Backend(event));
    }

    pub fn key(&mut self, code: u32) {
        for pressed in [true, false] {
            self.send(Event::Key { code, pressed });
        }
        self.turn();
    }

    pub fn chord(&mut self, code: u32) {
        self.send(Event::Modifiers(LOGO));
        self.key(code);
        self.send(Event::Modifiers(0));
        self.turn();
    }

    pub fn button(&mut self, code: u32, pressed: bool) {
        self.send(Event::Button { code, pressed });
    }

    pub fn click(&mut self, (x, y): (i32, i32)) {
        self.send(Event::Pointer { x, y });
        self.button(LEFT_BUTTON, true);
        self.button(LEFT_BUTTON, false);
        self.turn();
    }

    /// A window of `color`, focused.
    pub fn open(&mut self, color: u32) -> (Window, WindowId) {
        let window = self.app.unmapped(self.shell);
        self.app.commit(window.surface);
        self.app.pump(&mut self.server);
        self.app.acknowledge(window.xdg);
        self.draw(&window, color);
        let id = self.server.desktop().layout().focus().unwrap();
        (window, id)
    }

    /// Commits a picture of `color` as large as the monitor.
    pub fn draw(&mut self, window: &Window, color: u32) {
        let (buffer, _) = self
            .app
            .picture(self.shell.graphics, (SIZE.w, SIZE.h), color);
        self.app.attach(window.surface, Some(buffer));
        let surface = window.surface;
        self.app
            .send(|out| wl_surface::req::damage_buffer(out, surface, 0, 0, SIZE.w, SIZE.h));
        self.app.commit(window.surface);
        self.app.roundtrip(&mut self.server);
        self.turn();
    }

    pub fn ask(&mut self, kinds: u32) -> u32 {
        let pick = self
            .portal
            .c
            .pick(self.portal.picker, kinds, "org.example.Call");
        self.portal.c.roundtrip(&mut self.server);
        pick
    }

    /// What `object` of the portal's was told since.
    pub fn heard(&mut self, object: u32) -> Vec<Heard> {
        self.portal.c.heard(&mut self.server, object)
    }

    /// What the shell is to write: kinds, names and places.
    pub fn labels(&mut self) -> Vec<(u32, String, Rect)> {
        labels(&mut self.server, &mut self.bar)
    }

    /// Asks and has the user click the `nth` window of those offered, the one
    /// used last being the first.
    pub fn pick_window(&mut self, nth: usize) -> u32 {
        self.labels();
        let pick = self.ask(OUTPUT | WINDOW);
        let labels = self.labels();
        let mut windows = labels.iter().filter(|l| l.0 == label_kind::WINDOW);
        let at = windows.nth(nth).unwrap().2;
        self.click((at.loc.x + at.size.w / 2, at.loc.y - 10));
        pick
    }

    pub fn share_window(&mut self, nth: usize) -> Share {
        let pick = self.pick_window(nth);
        let heard = self.heard(pick);
        assert!(
            matches!(heard[..], [Heard::Picked(WINDOW, ..)]),
            "{heard:?}"
        );
        self.capture(pick)
    }

    pub fn capture(&mut self, pick: u32) -> Share {
        let session = self.portal.c.capture_picked(self.portal.manager, pick);
        let size = self.told_size(session).expect("a size");
        Share { session, size }
    }

    pub fn told_size(&mut self, session: u32) -> Option<(i32, i32)> {
        let heard = self.heard(session);
        heard.iter().find_map(|h| match h {
            Heard::Size(w, h) => Some((*w as i32, *h as i32)),
            _ => None,
        })
    }

    /// Asks for a picture: the frame and the file it goes in.
    pub fn frame(&mut self, share: &Share) -> (u32, File) {
        let c = &mut self.portal.c;
        let (buffer, file) = c.picture(self.portal.graphics, share.size, JUNK);
        let frame = c.capture_frame(share.session);
        c.attach_capture(frame, buffer);
        c.take(frame);
        (frame, file)
    }

    /// The picture it is given now, if any.
    pub fn picture(&mut self, share: &Share) -> Option<Vec<u32>> {
        let (frame, file) = self.frame(share);
        let ready = self.heard(frame).contains(&Heard::Ready);
        self.portal.c.end_frame(frame);
        ready.then(|| pixels(&file, share.size))
    }

    /// The size of a window in pixels.
    pub fn size_of(&self, window: WindowId) -> (i32, i32) {
        let size = self.server.desktop().window_pixels(window).unwrap().size;
        (size.w, size.h)
    }
}

pub fn pixels(file: &File, (w, h): (i32, i32)) -> Vec<u32> {
    let mut bytes = vec![0; (w * h * 4) as usize];
    file.read_exact_at(&mut bytes, 0).unwrap();
    let words = bytes.as_chunks::<4>().0.iter();
    words
        .map(|&w| u32::from_ne_bytes(w) & 0x00ff_ffff)
        .collect()
}

pub fn all(picture: Option<Vec<u32>>, color: u32) -> bool {
    picture.unwrap().iter().all(|&p| p == color)
}

pub fn labels(server: &mut EventLoop, bar: &mut TestClient) -> Vec<(u32, String, Rect)> {
    bar.roundtrip(server);
    let mut labels = Vec::new();
    for seen in bar.seen.drain(..) {
        match seen {
            Seen::Choice(_) => labels.clear(),
            Seen::Label { what, at } => {
                labels.push((what.0, what.2, Rect::new(at.0, at.1, at.2, at.3)));
            }
            _ => {}
        }
    }
    labels
}
