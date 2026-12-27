//! A screen, an ordinary client and a program with layer surfaces, for the
//! tests of both.
#![allow(dead_code, unused_imports)] // each test crate uses its own part

use crate::client::{Seen, Shell, TestClient, Window};
use layout::{Rect, Size};
use wire::proto::zwlr_layer_shell_v1::{error as shell_error, layer};
use wire::proto::zwlr_layer_surface_v1::{self as layered, anchor, error};
use wire::proto::{Iface, xdg_surface, xdg_wm_base};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::server::Settings;

pub const SCREEN: (i32, i32) = (400, 300);
pub const BLUE: u32 = 0x0000ff;
pub const GREEN: u32 = 0x00ff00;
pub const WHITE: u32 = 0xffffff;
pub const YELLOW: u32 = 0xffff00;
pub const LOGO_SHIFT: u32 = 0x41;
pub const BAR: u32 = anchor::TOP | anchor::LEFT | anchor::RIGHT;
pub const ALL: u32 = 15;
pub const CORNER: u32 = anchor::TOP | anchor::LEFT;

pub fn server() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    let size = Size {
        w: SCREEN.0,
        h: SCREEN.1,
    };
    server.input(Input::Backend(Event::Resized(size)));
    server
}

pub struct App {
    pub c: TestClient,
    pub s: Shell,
    pub window: Window,
    pub keyboard: u32,
}

/// An ordinary client with a window, whose titlebar it leaves to xic.
pub fn app(server: &mut EventLoop) -> App {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let keyboard = c.keyboard(s);
    c.pointer(s);
    let window = c.unmapped(s);
    c.decorated(s, window);
    c.map(server, s, window);
    c.roundtrip(server);
    c.seen.clear();
    App {
        c,
        s,
        window,
        keyboard,
    }
}

pub struct Panel {
    pub c: TestClient,
    pub s: Shell,
    pub shell: u32,
    pub keyboard: u32,
}

/// A program xic started.
pub fn panel(server: &mut EventLoop) -> Panel {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let shell = c.bound("zwlr_layer_shell_v1");
    let keyboard = c.keyboard(s);
    c.pointer(s);
    c.roundtrip(server);
    Panel {
        c,
        s,
        shell,
        keyboard,
    }
}

#[derive(Clone, Copy)]
pub struct Up {
    pub surface: u32,
    pub layered: u32,
}

/// What a test surface asks for.
#[derive(Clone, Copy)]
pub struct Ask {
    pub layer: u32,
    pub anchor: u32,
    pub size: (u32, u32),
    pub zone: i32,
    pub keyboard: u32,
    pub colour: u32,
}

pub const fn ask(layer: u32, anchor: u32, size: (u32, u32), colour: u32) -> Ask {
    Ask {
        layer,
        anchor,
        size,
        zone: 0,
        keyboard: 0,
        colour,
    }
}

impl Panel {
    /// A surface that has committed what it asks for, without a buffer.
    pub fn asked(&mut self, server: &mut EventLoop, a: Ask) -> Up {
        let surface = self.c.surface(self.s.graphics);
        let layered = self.c.layer_surface(self.shell, surface, a.layer);
        self.c.anchor(layered, a.anchor, a.size);
        self.c.zone(layered, a.zone);
        self.c.interactivity(layered, a.keyboard);
        self.c.commit(surface);
        self.c.roundtrip(server);
        Up { surface, layered }
    }

    /// Acknowledges the latest configure and shows a buffer of that size.
    pub fn show(&mut self, server: &mut EventLoop, up: Up, colour: u32) -> (i32, i32) {
        let (serial, size) = self.c.cover(up.layered);
        self.c.ack_layer(up.layered, serial);
        let buffer = self.c.painted(self.s.graphics, size, colour);
        self.c.attach(up.surface, Some(buffer));
        self.c.commit(up.surface);
        self.c.roundtrip(server);
        size
    }

    pub fn map(&mut self, server: &mut EventLoop, a: Ask) -> Up {
        let up = self.asked(server, a);
        self.show(server, up, a.colour);
        up
    }

    pub fn unmap(&mut self, server: &mut EventLoop, up: Up) {
        self.c.attach(up.surface, None);
        self.c.commit(up.surface);
        self.c.roundtrip(server);
    }
}

pub fn bar(height: u32) -> Ask {
    Ask {
        zone: height as i32,
        ..ask(layer::TOP, BAR, (0, height), WHITE)
    }
}

pub fn pixel(server: &mut EventLoop, x: i32, y: i32) -> u32 {
    let (size, pixels) = server.picture();
    pixels[(y * size.w + x) as usize] & 0x00ff_ffff
}

/// Where the focused window is.
pub fn window_at(server: &EventLoop) -> Rect {
    let layout = server.desktop().layout();
    let focus = layout.focus().expect("a window");
    layout.placement(focus).expect("placed").rect
}

pub fn keys(server: &mut EventLoop, mask: u32, code: u32) {
    server.input(Input::Backend(Event::Modifiers(mask)));
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    server.input(Input::Backend(Event::Modifiers(0)));
}

pub fn point(server: &mut EventLoop, x: i32, y: i32) {
    server.input(Input::Backend(Event::Pointer { x, y }));
}

pub fn click(server: &mut EventLoop, x: i32, y: i32) {
    point(server, x, y);
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Button {
            code: 0x110,
            pressed,
        }));
    }
}
