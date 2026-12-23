//! Popups of layer surfaces.

mod client;
mod panel;

use client::Seen;

use wire::proto::zwlr_layer_shell_v1::layer;

use wire::proto::zwlr_layer_surface_v1 as layered;
use wire::proto::{Iface, xdg_surface, xdg_wm_base};

use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

use panel::*;

/// A popup of a layer surface, 20 square, at (10, 40) of the surface.
fn popup(p: &mut Panel, server: &mut EventLoop, up: Up, colour: u32) -> (u32, u32) {
    let surface = p.c.surface(p.s.graphics);
    let xdg = p.c.xdg_surface(p.s, surface);
    let positioner = p.c.positioner(p.s, (20, 20), [10, 40, 1, 1]);
    let id = p.c.new_object(Iface::XdgPopup);
    p.c.send(|out| xdg_surface::req::get_popup(out, xdg, id, None, positioner));
    p.c.send(|out| layered::req::get_popup(out, up.layered, id));
    p.c.commit(surface);
    p.c.roundtrip(server);
    p.c.acknowledge(xdg);
    let buffer = p.c.painted(p.s.graphics, (20, 20), colour);
    p.c.attach(surface, Some(buffer));
    p.c.commit(surface);
    p.c.roundtrip(server);
    (surface, id)
}

#[test]
fn a_popup_of_a_layer_surface_is_placed_by_it_drawn_over_everything_and_goes_with_it() {
    let mut server = server();
    let mut p = panel(&mut server);
    let up = p.map(&mut server, ask(layer::TOP, CORNER, (100, 30), WHITE));
    let (surface, id) = popup(&mut p, &mut server, up, GREEN);
    // Gravity down and right of the one-pixel anchor's middle.
    assert_eq!(pixel(&mut server, 20, 50), GREEN);
    p.c.seen.clear();
    point(&mut server, 20, 50);
    p.c.roundtrip(&mut server);
    let on =
        p.c.seen
            .iter()
            .any(|s| matches!(s, Seen::Pointed { surface: on, .. } if *on == surface));
    assert!(on, "{:?}", p.c.seen);
    p.unmap(&mut server, up);
    assert!(p.c.seen.contains(&Seen::PopupDone(id)), "{:?}", p.c.seen);
}

#[test]
fn a_popup_committed_before_it_has_a_parent_is_refused() {
    let mut server = server();
    let mut p = panel(&mut server);
    let surface = p.c.surface(p.s.graphics);
    let xdg = p.c.xdg_surface(p.s, surface);
    let positioner = p.c.positioner(p.s, (20, 20), [10, 40, 1, 1]);
    let id = p.c.new_object(Iface::XdgPopup);
    p.c.send(|out| xdg_surface::req::get_popup(out, xdg, id, None, positioner));
    p.c.commit(surface);
    p.c.pump(&mut server);
    let code = xdg_wm_base::error::INVALID_POPUP_PARENT;
    assert_eq!(p.c.error(), Some((p.s.base, code)));
}

/// Opened before the window covers the screen, or while it does.
#[test]
fn a_fullscreen_window_covers_a_top_surfaces_popups_and_not_an_overlays() {
    for (layer, over) in [(layer::TOP, false), (layer::OVERLAY, true)] {
        for before in [true, false] {
            let mut server = server();
            let _a = app(&mut server);
            let mut p = panel(&mut server);
            let up = p.map(&mut server, ask(layer, CORNER, (100, 30), WHITE));
            let fullscreen = |server: &mut EventLoop| {
                keys(server, LOGO_SHIFT, key::F);
                server.advance(std::time::Duration::from_secs(2));
                server.input(Input::Frame);
            };
            if !before {
                fullscreen(&mut server);
            }
            let (surface, _) = popup(&mut p, &mut server, up, GREEN);
            if before {
                fullscreen(&mut server);
            }
            let green = pixel(&mut server, 20, 50) == GREEN;
            assert_eq!(green, over, "drawn: layer {layer}, before {before}");
            p.c.seen.clear();
            point(&mut server, 20, 50);
            p.c.roundtrip(&mut server);
            let hit =
                p.c.seen
                    .iter()
                    .any(|s| matches!(s, Seen::Pointed { surface: on, .. } if *on == surface));
            assert_eq!(hit, over, "hit: layer {layer}, before {before}");
        }
    }
}

/// An applet, a bottom surface smaller than the screen, goes as the overview
/// opens and takes no pointer while it shows; the wallpaper stays drawn.
#[test]
fn an_applet_fades_out_of_the_overview_and_the_wallpaper_stays() {
    let mut server = server();
    let mut p = panel(&mut server);
    p.map(&mut server, ask(layer::BACKGROUND, ALL, (0, 0), BLUE));
    let applet = p.map(&mut server, ask(layer::BOTTOM, CORNER, (100, 30), WHITE));
    let surface = applet.surface;
    let mut pointed = |server: &mut EventLoop| {
        point(server, 300, 200);
        p.c.roundtrip(server);
        p.c.seen.clear();
        point(server, 20, 10);
        p.c.roundtrip(server);
        let mut seen = p.c.seen.iter();
        seen.any(|s| matches!(s, Seen::Pointed { surface: on, .. } if *on == surface))
    };
    assert_eq!(pixel(&mut server, 20, 10), WHITE);
    assert!(pointed(&mut server));
    keys(&mut server, LOGO, key::TAB);
    assert!(server.desktop().layout().overview_open());
    let dimmed = pixel(&mut server, 20, 10);
    assert!(dimmed & 0xff0000 == 0 && dimmed != 0, "{dimmed:06x}");
    assert!(!pointed(&mut server));
    keys(&mut server, 0, key::ESC);
    assert_eq!(pixel(&mut server, 20, 10), WHITE);
    assert!(pointed(&mut server));
}

const LOGO: u32 = 0x40;
