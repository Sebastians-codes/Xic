//! Windows seen through to the wallpaper, whatever lies between: what a
//! client's own surface says of what it lets through, and what is then on
//! the screen.

mod client;
mod panel;

use client::Window;
use panel::{ALL, App, Ask, GREEN, Panel, SCREEN, app, ask, server};
use wire::proto::wl_shm::format;
use wire::proto::zwlr_layer_shell_v1::layer;
use wire::proto::{wl_region, wl_surface, xdg_toplevel};
use xic::event_loop::{EventLoop, Input};

const WALLPAPER: Ask = ask(layer::BACKGROUND, ALL, (0, 0), 0x0000ff);
const SIZE: (i32, i32) = (80, 60);
/// Half red, half what is behind.
const RED: u32 = 0x8080_0000;

/// A blue wallpaper, a green window all over it, and over that one that lets
/// half of what is behind it through.
struct Over {
    server: EventLoop,
    app: App,
    /// Of the same client as the green one.
    window: Window,
    _wallpaper: Panel,
}

impl Over {
    fn new(xray: &str) -> Over {
        let mut server = server();
        set(&mut server, "xray", xray);
        let mut wallpaper = panel::panel(&mut server);
        wallpaper.map(&mut server, WALLPAPER);
        let mut under = app(&mut server);
        let c = &mut under.c;
        let buffer = c.painted(under.s.graphics, SCREEN, GREEN);
        c.attach(under.window.surface, Some(buffer));
        c.commit(under.window.surface);
        c.roundtrip(&mut server);
        let s = under.s;
        // What belongs to another window floats over it.
        let window = under.c.unmapped(s);
        let parent = Some(under.window.toplevel);
        let c = &mut under.c;
        c.send(|out| xdg_toplevel::req::set_parent(out, window.toplevel, parent));
        c.commit(window.surface);
        c.pump(&mut server);
        c.acknowledge(window.xdg);
        let mut own = Over {
            server,
            app: under,
            window,
            _wallpaper: wallpaper,
        };
        own.draws(RED, format::ARGB8888);
        own
    }

    /// The window shows this now.
    fn draws(&mut self, colour: u32, format: u32) {
        let (c, s) = (&mut self.app.c, self.app.s);
        let buffer = c.painted_as(s.graphics, SIZE, colour, format);
        c.attach(self.window.surface, Some(buffer));
        c.commit(self.window.surface);
        c.roundtrip(&mut self.server);
    }

    /// The colour in the middle of the screen, and so of the window.
    fn middle(&mut self) -> u32 {
        let (_, pixels) = self.server.picture();
        pixels[(SCREEN.0 / 2 + SCREEN.1 / 2 * SCREEN.0) as usize] & 0x00ff_ffff
    }

    /// How green, and how blue, that is.
    fn behind(&mut self) -> (bool, bool) {
        let middle = self.middle();
        ((middle >> 8) & 0xff > 100, middle & 0xff > 100)
    }
}

fn set(server: &mut EventLoop, key: &str, value: &str) {
    server.input(Input::Set {
        key: key.into(),
        value: value.into(),
    });
}

#[test]
fn what_shows_through_a_window_is_the_wallpaper_or_all_there_is() {
    let mut over = Over::new("on");
    assert_eq!(over.behind(), (false, true), "{:06x}", over.middle());
    set(&mut over.server, "xray", "off");
    assert_eq!(over.behind(), (true, false), "{:06x}", over.middle());
    set(&mut over.server, "xray", "on");
    assert_eq!(over.behind(), (false, true));
}

#[test]
fn a_solid_window_made_faint_shows_the_wallpaper_too() {
    let mut over = Over::new("on");
    over.draws(0xff_0000, format::XRGB8888);
    assert_eq!(over.behind(), (false, false));
    set(&mut over.server, "active-opacity", "0.5");
    set(&mut over.server, "inactive-opacity", "0.5");
    assert_eq!(over.behind(), (false, true), "{:06x}", over.middle());
}

#[test]
fn rejects_the_wallpaper_behind_a_window_that_says_it_is_solid() {
    let mut over = Over::new("on");
    let wallpapers = |over: &mut Over| {
        over.server.with_pixels(|scene, _| {
            let paper = scene.elements[scene.wallpaper - 1];
            let all = scene.elements.iter();
            all.filter(|e| e.content == paper.content).count()
        })
    };
    assert_eq!(wallpapers(&mut over), 2);
    let says = |over: &mut Over, (w, h): (i32, i32)| {
        let (surface, graphics) = (over.window.surface, over.app.s.graphics);
        let c = &mut over.app.c;
        let region = c.region(graphics);
        c.send(|out| wl_region::req::add(out, region, 0, 0, w, h));
        c.send(|out| wl_surface::req::set_opaque_region(out, surface, Some(region)));
        c.commit(surface);
        c.roundtrip(&mut over.server);
    };
    says(&mut over, (SIZE.0, SIZE.1 - 1));
    assert_eq!(wallpapers(&mut over), 2, "a line of it is not");
    says(&mut over, SIZE);
    assert_eq!(wallpapers(&mut over), 1);
}
