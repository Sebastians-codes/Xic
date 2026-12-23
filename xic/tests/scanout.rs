//! Direct scanout, as far as it goes without a display: which of a client's
//! buffers a monitor could be shown from, and that a buffer lent to a display
//! stays the display's until given back.

mod client;
mod panel;
#[path = "client/sharing.rs"]
mod sharing;

use std::os::fd::OwnedFd;
use std::time::Duration;

use client::{Seen, Shell, Window, pool_file, settle};
use layout::Size;
use sharing::{Sharing, TILED, sharing};
use wire::proto::wp_linux_drm_syncobj_manager_v1 as manager;
use wire::proto::wp_linux_drm_syncobj_surface_v1 as synced;
use wire::proto::wp_single_pixel_buffer_manager_v1 as pixels;
use wire::proto::wp_tearing_control_v1::{self as tearing, presentation_hint};
use wire::proto::zwlr_layer_shell_v1::layer;
use wire::proto::{Iface, wl_pointer, wl_subsurface, wp_viewport, xdg_toplevel};
use xic::backend::Event;
use xic::backend::drm::cursor::Sprite;
use xic::backend::fence::Fake;
use xic::backend::xcursor::Themes;
use xic::event_loop::Input;
use xic::render::cpu::Pixels;
use xic::render::scene::{Content, SurfaceKey, beneath, sole};
use xic::server::Lent;
use xic::surface::dmabuf::ARGB;

const SCREEN: Size = Size { w: 2560, h: 1600 };
const OWN: u32 = 0;
const LOGO_SHIFT: u32 = 0x41;
const KEY_D: u32 = 32;
const KEY_F: u32 = 33;
const KEY_VOLUME_UP: u32 = 115;

struct Game {
    s: Sharing,
    shell: Shell,
    window: Window,
}

impl Game {
    /// A client with one window, not yet fullscreen.
    fn new() -> Self {
        let mut s = sharing(4);
        s.server.input(Input::Backend(Event::Resized(SCREEN)));
        let shell = s.client.shell();
        let window = s.client.open_window(&mut s.server, shell);
        Game { s, shell, window }
    }

    /// A dmabuf the size of the screen, with alpha, as the plane's layout.
    fn buffer(&mut self, size: Size) -> u32 {
        let params = self.s.params();
        self.s.plane(params, 0, pool_file(16384), 10240, TILED);
        self.s.immediately(params, (size.w, size.h), ARGB, 0)
    }

    fn show(&mut self, buffer: u32) {
        self.s.client.attach(self.window.surface, Some(buffer));
        self.s.client.commit(self.window.surface);
        self.s.roundtrip();
    }

    fn fullscreen(&mut self) {
        let toplevel = self.window.toplevel;
        self.s
            .client
            .send(|out| xdg_toplevel::req::set_fullscreen(out, toplevel, None));
        self.s.roundtrip();
        self.s.client.acknowledge(self.window.xdg);
        let buffer = self.buffer(SCREEN);
        self.show(buffer);
        self.arrive();
    }

    /// Lets the view scroll to where it is going.
    fn arrive(&mut self) {
        let step = Duration::from_millis(16);
        for _ in 0..500 {
            settle(&mut self.s.server);
            if !self.s.server.desktop().animating() {
                return;
            }
            self.s.server.advance(step);
            self.s.server.frame();
        }
        panic!("still moving");
    }

    fn found(&mut self) -> Option<SurfaceKey> {
        self.s.server.scanned_out(OWN, None)
    }

    /// Whether what would be scanned out asks to tear.
    fn tears(&mut self) -> bool {
        self.s.server.with_pixels(|scene, pixels| {
            let key = sole(scene, |key| pixels.image(key)).expect("to scan out");
            pixels.tears(key)
        })
    }

    fn lend(&mut self) -> Lent {
        let lent = self.s.server.with_pixels(|scene, pixels| {
            let key = sole(scene, |key| pixels.image(key)).expect("to scan out");
            pixels.lend(key)
        });
        lent.expect("lent")
    }

    fn released(&mut self, buffer: u32) -> bool {
        self.s.roundtrip();
        self.s.client.seen.contains(&Seen::Released(buffer))
    }

    fn chord(&mut self, mask: u32, code: u32) {
        let events = [
            Event::Modifiers(mask),
            Event::Key {
                code,
                pressed: true,
            },
            Event::Key {
                code,
                pressed: false,
            },
            Event::Modifiers(0),
        ];
        for event in events {
            self.s.server.input(Input::Backend(event));
        }
        self.s.roundtrip();
        self.arrive();
    }
}

#[test]
fn accepts_a_fullscreen_windows_buffer_and_rejects_it_once_it_is_not() {
    let mut game = Game::new();
    let small = game.buffer(Size { w: 640, h: 480 });
    game.show(small);
    assert_eq!(game.found(), None, "a window among others");
    game.fullscreen();
    assert!(game.found().is_some());
    // A buffer of another size is scaled: composed.
    game.show(small);
    assert_eq!(game.found(), None);
    let right = game.buffer(SCREEN);
    game.show(right);
    assert!(game.found().is_some());
    game.chord(LOGO_SHIFT, KEY_F);
    assert_eq!(game.found(), None);
}

#[test]
fn mod_shift_d_composes_and_other_binds_do_not() {
    let mut game = Game::new();
    game.fullscreen();
    game.chord(0, KEY_VOLUME_UP);
    assert!(game.found().is_some());
    game.chord(LOGO_SHIFT, KEY_D);
    assert_eq!(game.found(), None);
    game.chord(LOGO_SHIFT, KEY_D);
    assert!(game.found().is_some());
}

#[test]
fn a_pointer_drawn_over_it_composes_and_a_hidden_one_does_not() {
    let mut game = Game::new();
    game.s
        .server
        .draw_pointer(Themes::new(None, None, None), 24);
    let pointer = game.s.client.pointer(game.shell);
    game.fullscreen();
    let at = Event::Pointer { x: 100, y: 100 };
    game.s.server.input(Input::Backend(at));
    game.s.roundtrip();
    assert_eq!(game.found(), None, "the arrow is over it");
    let serial = game.s.client.pointer_serial;
    game.s
        .client
        .send(|out| wl_pointer::req::set_cursor(out, pointer, serial, None, 0, 0));
    game.s.roundtrip();
    assert!(game.found().is_some(), "hidden, nothing is over it");
}

#[test]
fn a_lent_buffer_is_released_only_once_every_loan_is_over() {
    let mut game = Game::new();
    game.fullscreen();
    let first = game.buffer(SCREEN);
    game.show(first);
    // Lent twice, as while it is flipped to again.
    let (one, two) = (game.lend(), game.lend());
    let second = game.buffer(SCREEN);
    game.show(second);
    assert!(!game.released(first), "the display reads it still");
    game.s.server.take_back(one);
    assert!(!game.released(first));
    game.s.server.take_back(two);
    assert!(game.released(first));
}

#[test]
fn a_buffer_still_shown_when_given_back_stays_the_surfaces() {
    let mut game = Game::new();
    game.fullscreen();
    let buffer = game.buffer(SCREEN);
    game.show(buffer);
    let lent = game.lend();
    game.s.server.take_back(lent);
    assert!(!game.released(buffer));
    let next = game.buffer(SCREEN);
    game.show(next);
    assert!(game.released(buffer));
}

#[test]
fn a_loan_to_a_client_that_left_is_simply_forgotten() {
    let mut game = Game::new();
    game.fullscreen();
    let lent = game.lend();
    let Game { mut s, .. } = game;
    drop(s.client);
    settle(&mut s.server);
    s.server.take_back(lent);
}

/// With explicit synchronization the release point waits as the release does.
#[test]
fn the_release_point_of_a_lent_buffer_signals_only_once_it_is_given_back() {
    let mut game = Game::new();
    let fake = Fake::default();
    game.s.server.use_fences(fake.clone());
    game.fullscreen();
    game.s.client.get_registry();
    game.s.roundtrip();
    let (name, _) = game
        .s
        .client
        .global("wp_linux_drm_syncobj_manager_v1")
        .unwrap();
    let from = game
        .s
        .client
        .bind(name, "wp_linux_drm_syncobj_manager_v1", 1);
    let surface = game.window.surface;
    let on = game.s.client.new_object(Iface::WpLinuxDrmSyncobjSurfaceV1);
    game.s
        .client
        .send(|out| manager::req::get_surface(out, from, on, surface));
    let timeline = |game: &mut Game| -> (u32, OwnedFd) {
        let file = pool_file(8);
        let id = game.s.client.new_object(Iface::WpLinuxDrmSyncobjTimelineV1);
        let theirs = file.try_clone().unwrap();
        game.s
            .client
            .send(|out| manager::req::import_timeline(out, from, id, theirs));
        (id, file)
    };
    let ((acquire, acquired), (release, released)) = (timeline(&mut game), timeline(&mut game));
    fake.signal(&acquired, 9).unwrap();
    let points = |game: &mut Game, point: u32| {
        game.s
            .client
            .send(|out| synced::req::set_acquire_point(out, on, acquire, 0, point));
        game.s
            .client
            .send(|out| synced::req::set_release_point(out, on, release, 0, point));
    };
    let first = game.buffer(SCREEN);
    points(&mut game, 1);
    game.show(first);
    let lent = game.lend();
    let second = game.buffer(SCREEN);
    points(&mut game, 2);
    game.show(second);
    assert_eq!(fake.reached(&released).unwrap(), 0, "on screen still");
    game.s.server.take_back(lent);
    assert_eq!(fake.reached(&released).unwrap(), 1);
}

#[test]
fn a_pointer_the_cursor_plane_takes_leaves_the_buffer_scanned_out() {
    let mut game = Game::new();
    game.s
        .server
        .draw_pointer(Themes::new(None, None, None), 24);
    game.fullscreen();
    let at = Event::Pointer { x: 100, y: 100 };
    game.s.server.input(Input::Backend(at));
    game.s.roundtrip();
    let mut plane = Sprite::new((256, 256));
    assert!(game.s.server.scanned_out(OWN, Some(&mut plane)).is_some());
    assert!(plane.pixels().iter().any(|&p| p != 0), "the arrow is on it");
    // A plane too small for it: the pointer is composed.
    let mut small = Sprite::new((8, 8));
    assert_eq!(game.s.server.scanned_out(OWN, Some(&mut small)), None);
}

/// A client's own cursor, in shared memory, goes on the plane as any picture
/// the CPU can read.
#[test]
fn a_clients_cursor_surface_goes_on_the_plane_with_its_pixels() {
    let mut game = Game::new();
    game.s
        .server
        .draw_pointer(Themes::new(None, None, None), 24);
    let pointer = game.s.client.pointer(game.shell);
    game.fullscreen();
    let at = Event::Pointer { x: 100, y: 100 };
    game.s.server.input(Input::Backend(at));
    game.s.roundtrip();
    let surface = game.s.client.surface(game.s.graphics);
    let serial = game.s.client.pointer_serial;
    game.s
        .client
        .send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(surface), 0, 0));
    let buffer = game.s.client.painted(game.s.graphics, (4, 4), 0x12_3456);
    game.s.client.attach(surface, Some(buffer));
    game.s.client.commit(surface);
    game.s.roundtrip();
    let mut plane = Sprite::new((64, 64));
    assert!(game.s.server.scanned_out(OWN, Some(&mut plane)).is_some());
    let shown = &plane.pixels()[..4];
    assert!(
        shown.iter().all(|&p| p & 0x00ff_ffff == 0x12_3456),
        "{shown:x?}"
    );
}

#[test]
fn accepts_a_surfaces_wish_to_tear_and_rejects_it_taken_back() {
    let mut game = Game::new();
    game.fullscreen();
    let manager = game.s.client.bound("wp_tearing_control_manager_v1");
    let control = game.s.client.tearing(manager, game.window.surface);
    assert!(!game.tears(), "none asked yet");
    for (hint, wanted) in [
        (presentation_hint::ASYNC, true),
        (presentation_hint::VSYNC, false),
        (presentation_hint::ASYNC, true),
    ] {
        game.s
            .client
            .send(|out| tearing::req::set_presentation_hint(out, control, hint));
        let buffer = game.buffer(SCREEN);
        game.show(buffer);
        assert_eq!(game.tears(), wanted, "{hint}");
    }
    // Gone with its object, from the next commit.
    game.s
        .client
        .send(|out| tearing::req::destroy(out, control));
    let buffer = game.buffer(SCREEN);
    game.show(buffer);
    assert!(!game.tears());
}

/// A notification: a layer surface over everything, in shared memory.
#[test]
fn a_notification_over_a_game_fits_the_overlay_plane_and_leaves_the_game_whole() {
    let mut game = Game::new();
    game.fullscreen();
    let alone = game.found().expect("to scan out");
    let mut shell = panel::panel(&mut game.s.server);
    let mut asked = panel::ask(layer::OVERLAY, panel::CORNER, (500, 144), panel::WHITE);
    asked.zone = -1;
    let up = shell.map(&mut game.s.server, asked);
    game.arrive();
    assert_eq!(game.found(), None, "it lies over the game");
    let (width, height) = xic::config::OVERLAY_SIZE;
    let mut sprite = Sprite::new((width, height));
    let apart = game.s.server.with_pixels(|scene, pixels| {
        let (count, key) = beneath(scene, |key| pixels.image(key))?;
        let over = scene.elements[count..].iter();
        let over: Vec<_> = over
            .filter(|e| !matches!(e.content, Content::Backdrop(_)))
            .copied()
            .collect();
        let placed = sprite.draw(&over, pixels)?;
        Some((key, placed.at))
    });
    assert_eq!(apart, Some((alone, (0, 0))));
    let row = &sprite.pixels()[..width as usize];
    assert_eq!((row[0], row[499], row[500]), (0xffff_ffff, 0xffff_ffff, 0));
    shell.unmap(&mut game.s.server, up);
    game.arrive();
    assert_eq!(game.found(), Some(alone));
}

/// The game's picture, which has alpha, lies over a surface of its own of one
/// pixel, stretched to `(w, h)`.
fn over_a_colour(blue: u32, (w, h): (i32, i32)) -> bool {
    let mut game = Game::new();
    game.fullscreen();
    let (c, surface) = (&mut game.s.client, game.window.surface);
    let below = c.surface(game.shell.graphics);
    let sub = c.subsurface(game.shell.graphics, below, surface);
    c.send(|out| wl_subsurface::req::place_below(out, sub, surface));
    let viewporter = c.bound("wp_viewporter");
    let viewport = c.viewport(viewporter, below);
    c.send(|out| wp_viewport::req::set_destination(out, viewport, w, h));
    let maker = c.bound("wp_single_pixel_buffer_manager_v1");
    let black = c.new_object(Iface::WlBuffer);
    c.send(|out| pixels::req::create_u32_rgba_buffer(out, maker, black, 0, 0, blue, !0));
    c.attach(below, Some(black));
    c.commit(below);
    c.commit(surface);
    game.s.roundtrip();
    game.found().is_some()
}

#[test]
fn accepts_black_of_one_pixel_behind_the_picture_and_rejects_a_colour() {
    assert!(over_a_colour(0, (SCREEN.w, SCREEN.h)));
    assert!(!over_a_colour(!0, (SCREEN.w, SCREEN.h)));
}
