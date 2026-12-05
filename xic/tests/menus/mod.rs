//! Opening menus and playing the user, for the tests of popup grabs.
#![allow(dead_code, unused_imports)] // each test crate uses its own part

use crate::client::{Scenario, Seen, Shell, TestClient, Window};
use crate::panel::{CORNER, GREEN, SCREEN, Up, WHITE, ask};
use layout::Size;
use wire::proto::zwlr_layer_shell_v1::layer;
use wire::proto::zwlr_layer_surface_v1 as layered;
use wire::proto::{Iface, xdg_popup, xdg_surface};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

pub const LOGO: u32 = 0x40;
pub const A: u32 = 30;
pub const LEFT: u32 = 0x110;
pub const ON_DEMAND: u32 = 2;

#[derive(Clone, Copy)]
pub struct Menu {
    pub surface: u32,
    pub xdg: u32,
    pub popup: u32,
}

/// What a popup hangs from.
#[derive(Clone, Copy)]
pub enum On {
    Xdg(u32),
    Layer(u32),
}

/// A popup, 20 square, at (10, 40) of its parent, before its initial commit.
pub fn popup(c: &mut TestClient, s: Shell, on: On) -> Menu {
    let surface = c.surface(s.graphics);
    let xdg = c.xdg_surface(s, surface);
    let positioner = c.positioner(s, (20, 20), [10, 40, 1, 1]);
    let popup = c.new_object(Iface::XdgPopup);
    let parent = match on {
        On::Xdg(parent) => Some(parent),
        On::Layer(_) => None,
    };
    c.send(|out| xdg_surface::req::get_popup(out, xdg, popup, parent, positioner));
    if let On::Layer(layer_surface) = on {
        c.send(|out| layered::req::get_popup(out, layer_surface, popup));
    }
    Menu {
        surface,
        xdg,
        popup,
    }
}

pub fn map(server: &mut EventLoop, c: &mut TestClient, s: Shell, m: Menu) {
    c.commit(m.surface);
    c.roundtrip(server);
    if c.seen.contains(&Seen::PopupDone(m.popup)) {
        return;
    }
    c.acknowledge(m.xdg);
    let buffer = c.painted(s.graphics, (20, 20), GREEN);
    c.attach(m.surface, Some(buffer));
    c.commit(m.surface);
    c.roundtrip(server);
}

pub fn grab(c: &mut TestClient, s: Shell, m: Menu, serial: u32) {
    c.send(|out| xdg_popup::req::grab(out, m.popup, s.seat, serial));
}

/// A grabbing popup, mapped unless it was refused.
pub fn menu(server: &mut EventLoop, c: &mut TestClient, s: Shell, on: On, serial: u32) -> Menu {
    let m = popup(c, s, on);
    grab(c, s, m, serial);
    map(server, c, s, m);
    m
}

pub fn close(c: &mut TestClient, m: Menu) {
    c.send(|out| xdg_popup::req::destroy(out, m.popup));
}

/// All of a popup at once, as toolkits close their menus.
pub fn destroy(c: &mut TestClient, m: Menu) {
    close(c, m);
    c.send(|out| xdg_surface::req::destroy(out, m.xdg));
    c.send(|out| wire::proto::wl_surface::req::destroy(out, m.surface));
}

pub fn backend(event: Event) -> Input {
    Input::Backend(event)
}

pub fn at(x: i32, y: i32) -> Input {
    backend(Event::Pointer { x, y })
}

pub fn press(pressed: bool) -> Input {
    backend(Event::Button {
        code: LEFT,
        pressed,
    })
}

pub fn modifiers(mask: u32) -> Input {
    backend(Event::Modifiers(mask))
}

pub fn key_input(code: u32, pressed: bool) -> Input {
    backend(Event::Key { code, pressed })
}

pub fn screen() -> Scenario {
    let size = Size {
        w: SCREEN.0,
        h: SCREEN.1,
    };
    Scenario::new().input(backend(Event::Resized(size)))
}

/// Forgets what the client saw, but for the globals it may still bind.
pub fn forget(c: &mut TestClient) {
    c.seen.retain(|e| matches!(e, Seen::Global { .. }));
}

/// A window 100 square, so that there is somewhere on it to click.
pub fn open(server: &mut EventLoop, c: &mut TestClient, s: Shell) -> Window {
    let window = c.open_window(server, s);
    let buffer = c.painted(s.graphics, (100, 100), WHITE);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    window
}

/// A client with a keyboard, a pointer and a window.
pub fn windowed(mut s: Scenario) -> (Scenario, Shell, Window) {
    let (shell, window) = s.make(|server, c| {
        let shell = c.shell();
        c.keyboard(shell);
        c.pointer(shell);
        let window = open(server, c, shell);
        forget(c);
        (shell, window)
    });
    (s, shell, window)
}

/// The user clicks on the window; the serial of the press.
pub fn click(s: Scenario, x: i32, y: i32) -> (Scenario, u32) {
    let mut s = s.input(at(x, y)).input(press(true));
    let serial = s.current().pointer_serial;
    (s.input(press(false)), serial)
}

pub fn done(c: &TestClient) -> Vec<u32> {
    let all = c.seen.iter().filter_map(|s| match s {
        Seen::PopupDone(popup) => Some(*popup),
        _ => None,
    });
    all.collect()
}

/// A shell's bar along the top, mapped.
pub fn bar(mut s: Scenario, interactivity: u32) -> (Scenario, Shell, Up) {
    let (shell, up) = s.make(|server, c| {
        let shell = c.shell();
        let layers = c.bound("zwlr_layer_shell_v1");
        c.keyboard(shell);
        c.pointer(shell);
        let a = ask(layer::TOP, CORNER, (100, 30), WHITE);
        let surface = c.surface(shell.graphics);
        let layered = c.layer_surface(layers, surface, a.layer);
        c.anchor(layered, a.anchor, a.size);
        c.interactivity(layered, interactivity);
        c.commit(surface);
        c.roundtrip(server);
        let (serial, size) = c.cover(layered);
        c.ack_layer(layered, serial);
        let buffer = c.painted(shell.graphics, size, a.colour);
        c.attach(surface, Some(buffer));
        c.commit(surface);
        c.roundtrip(server);
        (shell, Up { surface, layered })
    });
    (s, shell, up)
}
