//! `ext-background-effect-v1`: surfaces saying behind which part of them to
//! blur, and what of that reaches the picture.

mod client;
mod panel;

use client::{Scenario, Seen, Shell, TestClient, Window};
use wire::proto::ext_background_effect_manager_v1::{self as manager, error};
use wire::proto::ext_background_effect_surface_v1 as effect;
use wire::proto::{Iface, wl_region, wp_alpha_modifier_surface_v1, wp_alpha_modifier_v1};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::render::scene::Content;

/// Where the first window's surface begins.
const AT: i32 = 4;
const NONE: [[i32; 4]; 0] = [];

#[derive(Clone, Copy)]
struct Blurred {
    s: Shell,
    manager: u32,
    effect: u32,
    window: Window,
}

fn open(server: &mut EventLoop, c: &mut TestClient) -> Blurred {
    let s = c.shell();
    c.roundtrip(server);
    let manager = c.bound("ext_background_effect_manager_v1");
    let window = c.open_window(server, s);
    let effect = c.new_object(Iface::ExtBackgroundEffectSurfaceV1);
    c.send(|out| manager::req::get_background_effect(out, manager, effect, window.surface));
    c.roundtrip(server);
    // Grown in, as these look at where it rests.
    while server.desktop().animating() {
        server.advance(std::time::Duration::from_millis(16));
        server.frame();
    }
    c.roundtrip(server);
    Blurred {
        s,
        manager,
        effect,
        window,
    }
}

fn started() -> (Scenario, Blurred) {
    let size = layout::Size { w: 2560, h: 1600 };
    let screen = Input::Backend(Event::Resized(size));
    let mut s = Scenario::new().input(screen);
    s.server.renderer_blurs(true);
    // These look at the blur of what really lies behind.
    s.server.input(Input::Set {
        key: "xray".to_owned(),
        value: "off".to_owned(),
    });
    let mut s = s.client("bar");
    let blurred = s.make(open);
    (s, blurred)
}

/// Asks for blur behind these rectangles of the window, from its next commit.
fn ask(c: &mut TestClient, (s, effect_object): (Shell, u32), rects: &[[i32; 4]]) {
    let region = c.region(s.graphics);
    for &[x, y, w, h] in rects {
        c.send(|out| wl_region::req::add(out, region, x, y, w, h));
    }
    c.send(|out| effect::req::set_blur_region(out, effect_object, Some(region)));
    c.send(|out| wl_region::req::destroy(out, region));
}

/// The pieces of blur in the picture, as `[x, y, width, height]`, and that
/// each lies right under its surface's own content.
fn pieces(s: &mut Scenario) -> Vec<[i32; 4]> {
    s.server.with_pixels(|scene, _| {
        let mut found = Vec::new();
        for (at, element) in scene.elements.iter().enumerate() {
            let Content::Backdrop(backdrop) = element.content else {
                continue;
            };
            let above = scene.elements[at..].iter().find_map(|e| match e.content {
                Content::Surface(shown) => Some(shown.key),
                _ => None,
            });
            assert_eq!(above, Some(backdrop.key));
            let r = element.rect;
            found.push([r.loc.x, r.loc.y, r.size.w, r.size.h]);
        }
        found
    })
}

fn set(s: Scenario, key: &str, value: &str) -> Scenario {
    let (key, value) = (key.to_owned(), value.to_owned());
    s.input(Input::Set { key, value })
}

#[test]
fn the_region_asked_for_is_blurred_behind_from_the_next_commit_until_taken_back() {
    let (mut s, b) = started();
    s = s.check(|c| assert!(c.seen.contains(&Seen::Effects(1)), "{:?}", c.seen));
    // The window is 4x4: what reaches beyond it is cut off.
    let mut s = s.run(|c| ask(c, (b.s, b.effect), &[[1, 1, 100, 2]]));
    assert_eq!(pieces(&mut s), NONE, "not before the commit");
    let mut s = s.run(|c| c.commit(b.window.surface));
    assert_eq!(pieces(&mut s), [[AT + 1, AT + 1, 3, 2]]);
    let mut s = s.run(|c| {
        c.send(|out| effect::req::set_blur_region(out, b.effect, None));
        c.commit(b.window.surface);
    });
    assert_eq!(pieces(&mut s), NONE);
    let mut s = s.run(|c| {
        ask(c, (b.s, b.effect), &[[0, 0, 4, 4]]);
        c.commit(b.window.surface);
    });
    assert_eq!(pieces(&mut s), [[AT, AT, 4, 4]]);
    // Giving up the object takes the effect with the next commit.
    let mut s = s.run(|c| c.send(|out| effect::req::destroy(out, b.effect)));
    assert_eq!(pieces(&mut s).len(), 1);
    let mut s = s.run(|c| c.commit(b.window.surface));
    assert_eq!(pieces(&mut s), NONE);
    s.expect_alive();
}

#[test]
fn a_surface_faded_out_blurs_nothing_until_it_is_seen_again() {
    let (mut s, b) = started();
    let faded = s.make(|_, c| {
        let from = c.bound("wp_alpha_modifier_v1");
        let id = c.new_object(Iface::WpAlphaModifierSurfaceV1);
        c.send(|out| wp_alpha_modifier_v1::req::get_surface(out, from, id, b.window.surface));
        ask(c, (b.s, b.effect), &[[0, 0, 4, 4]]);
        id
    });
    for (factor, seen) in [(0, 0), (1 << 31, 1)] {
        s = s.run(|c| {
            c.send(|out| wp_alpha_modifier_surface_v1::req::set_multiplier(out, faded, factor));
            c.commit(b.window.surface);
        });
        assert_eq!(pieces(&mut s).len(), seen, "{factor}");
    }
    // Half there, so is its blur: neither goes before the other.
    let [strength] = strengths(&mut s)[..] else {
        panic!("one piece");
    };
    assert!((strength - 0.5).abs() < 0.01, "{strength}");
    s.expect_alive();
}

/// How strongly each piece of blur is drawn.
fn strengths(s: &mut Scenario) -> Vec<f32> {
    s.server.with_pixels(|scene, _| {
        let blurred = scene.elements.iter();
        let blurred = blurred.filter(|e| matches!(e.content, Content::Backdrop(_)));
        blurred.map(|e| e.opacity).collect()
    })
}

#[test]
fn a_closing_window_keeps_its_blur_until_both_are_gone() {
    let (s, b) = started();
    let s = set(s, "animations", "on");
    let mut s = s.run(|c| {
        ask(c, (b.s, b.effect), &[[0, 0, 4, 4]]);
        c.commit(b.window.surface);
    });
    assert_eq!(pieces(&mut s).len(), 1);
    let mut s = s.run(|c| c.destroy_toplevel(b.window));
    let mut seen = Vec::new();
    while s.server.desktop().animating() && seen.len() < 100 {
        seen.extend(strengths(&mut s));
        s.server.advance(std::time::Duration::from_millis(16));
        s.server.frame();
    }
    assert!(
        seen.len() > 3 && seen.is_sorted_by(|a, b| a > b),
        "{seen:?}"
    );
    assert_eq!(pieces(&mut s), NONE);
}

#[test]
fn switching_blur_off_says_so_and_blurs_nothing_until_it_is_on_again() {
    let (mut s, b) = started();
    s = s.run(|c| {
        ask(c, (b.s, b.effect), &[[0, 0, 2, 2], [2, 2, 2, 2]]);
        c.commit(b.window.surface);
        c.seen.clear();
    });
    assert_eq!(pieces(&mut s).len(), 2);
    let mut s = set(s, "blur", "off");
    assert_eq!(pieces(&mut s), NONE);
    let s = s.check(|c| assert!(c.seen.contains(&Seen::Effects(0)), "{:?}", c.seen));
    let mut s = set(s, "blur", "on");
    assert_eq!(pieces(&mut s).len(), 2);
    s.check(|c| assert!(c.seen.contains(&Seen::Effects(1)), "{:?}", c.seen));
}

#[test]
fn rejects_offering_blur_that_the_renderer_cannot_draw() {
    let size = layout::Size { w: 2560, h: 1600 };
    let screen = Input::Backend(Event::Resized(size));
    let mut s = set(Scenario::new().input(screen), "xray", "off").client("bar");
    let b = s.make(open);
    s = s.run(|c| {
        assert!(c.seen.contains(&Seen::Effects(0)), "{:?}", c.seen);
        assert!(!c.seen.contains(&Seen::Effects(1)), "{:?}", c.seen);
        // Asking all the same is no error, and blurs nothing.
        ask(c, (b.s, b.effect), &[[0, 0, 4, 4]]);
        c.commit(b.window.surface);
    });
    // Nor does the setting alone offer it.
    let mut s = set(s, "blur", "on");
    assert_eq!(pieces(&mut s), NONE);
    s.server.renderer_blurs(true);
    let mut s = s.run(|_| {});
    assert_eq!(pieces(&mut s), [[AT, AT, 4, 4]]);
    s.check(|c| assert!(c.seen.contains(&Seen::Effects(1)), "{:?}", c.seen));
}

#[test]
fn rejects_a_second_effect_object_for_a_surface() {
    let (s, b) = started();
    s.run(|c| {
        let second = c.new_object(Iface::ExtBackgroundEffectSurfaceV1);
        c.send(|out| manager::req::get_background_effect(out, b.manager, second, b.window.surface));
    })
    .expect_error(error::BACKGROUND_EFFECT_EXISTS);
}

#[test]
fn rejects_a_region_for_a_surface_that_is_gone() {
    let (s, b) = started();
    s.run(|c| {
        let surface = c.surface(b.s.graphics);
        let other = c.new_object(Iface::ExtBackgroundEffectSurfaceV1);
        c.send(|out| manager::req::get_background_effect(out, b.manager, other, surface));
        c.send(|out| wire::proto::wl_surface::req::destroy(out, surface));
        c.send(|out| effect::req::set_blur_region(out, other, None));
    })
    .expect_error(effect::error::SURFACE_DESTROYED);
}

#[test]
fn a_bar_among_the_layers_is_blurred_behind_where_it_asks() {
    let mut server = panel::server();
    server.renderer_blurs(true);
    let mut p = panel::panel(&mut server);
    let up = p.map(&mut server, panel::bar(30));
    let manager = p.c.bound("ext_background_effect_manager_v1");
    let effect = p.c.new_object(Iface::ExtBackgroundEffectSurfaceV1);
    p.c.send(|out| manager::req::get_background_effect(out, manager, effect, up.surface));
    ask(&mut p.c, (p.s, effect), &[[0, 0, 100, 30]]);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    // The wallpaper as shipped, or what really lies there.
    for (xray, wallpaper) in [(None, true), (Some("off"), false)] {
        if let Some(value) = xray {
            server.input(Input::Set {
                key: "xray-panels".to_owned(),
                value: value.to_owned(),
            });
        }
        let found: Vec<_> = server.with_pixels(|scene, _| {
            let blurred = scene.elements.iter().filter_map(|e| match e.content {
                Content::Frosted(_) => Some((e, true)),
                Content::Backdrop(_) => Some((e, false)),
                _ => None,
            });
            blurred
                .map(|(e, wallpaper)| (e.rect.size.w, e.rect.size.h, wallpaper))
                .collect()
        });
        assert_eq!(found, [(100, 30, wallpaper)], "{xray:?}");
    }
}

/// Two windows that never ask for blur, the first without the focus and made
/// faint by the setting.
fn faint() -> Scenario {
    let (mut s, b) = started();
    s.make(|server, c| c.open_window(server, b.s));
    set(s, "inactive-opacity", "0.9")
}

/// What was blurred, however, and the client's surface right above each, with
/// how strongly either is drawn.
fn beneath(s: &mut Scenario) -> Vec<(Content, f32, f32)> {
    while s.server.desktop().animating() {
        s.server.advance(std::time::Duration::from_millis(16));
        s.server.frame();
    }
    s.server.with_pixels(|scene, _| {
        let pairs = scene.elements.windows(2);
        let blurred = pairs.filter(|p| {
            let blur = matches!(p[0].content, Content::Backdrop(_) | Content::Frosted(_));
            assert!(!blur || matches!(p[1].content, Content::Surface(_)));
            blur
        });
        blurred
            .map(|p| (p[0].content, p[0].opacity, p[1].opacity))
            .collect()
    })
}

#[test]
fn a_window_made_faint_has_what_shows_through_it_blurred_unasked() {
    // The wallpaper, or what really lies there.
    for (xray, wallpaper) in [("on", true), ("off", false)] {
        let mut s = set(faint(), "xray", xray);
        let [(content, behind, window)] = beneath(&mut s)[..] else {
            panic!("xray {xray}: only the one without the focus");
        };
        let cut = matches!(content, Content::Frosted(_));
        assert_eq!((cut, behind, window), (wallpaper, 1.0, 0.9), "xray {xray}");
        let mut s = set(s, "inactive-opacity", "1");
        assert_eq!(beneath(&mut s), [], "xray {xray}: solid again");
    }
}

#[test]
fn rejects_blurring_behind_a_faint_window_with_blur_off_or_not_drawn() {
    for xray in ["on", "off"] {
        let mut s = set(set(faint(), "xray", xray), "blur", "off");
        assert_eq!(beneath(&mut s), [], "xray {xray}: off");
        let mut s = set(s, "blur", "on");
        assert_eq!(beneath(&mut s).len(), 1);
        s.server.renderer_blurs(false);
        assert_eq!(beneath(&mut s), [], "xray {xray}: not drawn");
    }
}

#[test]
fn a_faint_window_that_asked_for_some_blur_has_one_picture_of_all_behind_it() {
    let (s, b) = started();
    let mut s = s.run(|c| {
        ask(c, (b.s, b.effect), &[[0, 0, 2, 2], [2, 2, 2, 2]]);
        c.commit(b.window.surface);
    });
    let asked = pieces(&mut s);
    assert_eq!(asked.len(), 2);
    let mut s = set(s, "active-opacity", "0.9");
    let [[x, y, w, h]] = pieces(&mut s)[..] else {
        panic!("one piece");
    };
    for [left, top, width, height] in asked {
        assert!(x <= left && y <= top);
        assert!(x + w >= left + width && y + h >= top + height);
    }
}
