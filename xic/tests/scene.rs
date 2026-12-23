//! Scene snapshots from layout states. `XIC_BLESS=1` approves new output.

use std::time::Duration;

use layout::Size;
use xic::backend::Event;
use xic::desktop::settings::Change;
use xic::desktop::{Desktop, Options};
use xic::input::bindings::key;
use xic::render::scene::Scene;

const LOGO: u32 = 0x40;
const SHIFT: u32 = 0x01;

/// Snapshots of where things rest, with their clock standing still: windows
/// neither grow in nor slide.
fn desktop(demo: u32) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo,
        alt_is_mod: false,
    });
    desktop.change(Change::Animations(false));
    send(&mut desktop, Event::Resized(Size { w: 1000, h: 600 }));
    desktop
}

fn send(desktop: &mut Desktop, event: Event) {
    desktop.handle(event, Duration::ZERO);
}

fn chord(desktop: &mut Desktop, mask: u32, code: u32) {
    send(desktop, Event::Modifiers(mask));
    send(
        desktop,
        Event::Key {
            code,
            pressed: true,
        },
    );
}

fn matches(desktop: &mut Desktop, name: &str) {
    // Where the view comes to rest.
    for ms in (0..2000).step_by(16) {
        desktop.handle(Event::Frame, Duration::from_millis(ms));
    }
    assert!(!desktop.animating());
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    let got = scene.dump();
    let path = format!("{}/tests/snapshots/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("XIC_BLESS").is_some() {
        std::fs::write(&path, &got).unwrap();
    }
    let wanted = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(got, wanted, "{path} (XIC_BLESS=1 approves)");
}

#[test]
fn an_empty_workspace() {
    matches(&mut desktop(0), "empty");
}

#[test]
fn a_lone_window_is_full_width_and_ringed() {
    matches(&mut desktop(1), "lone");
}

#[test]
fn only_windows_on_screen_are_in_the_scene() {
    matches(&mut desktop(4), "strip");
}

#[test]
fn a_stacked_column_after_consuming() {
    let mut desktop = desktop(2);
    // Alt is the second modifier of Mod+Alt.
    chord(&mut desktop, LOGO | 0x08, key::H);
    matches(&mut desktop, "stacked");
}

#[test]
fn the_overlay_adds_the_damage_and_the_frame_cost_on_top() {
    let mut desktop = desktop(2);
    let plain = {
        let mut scene = Scene::default();
        desktop.compose(&mut scene, |_, _, _, _| {});
        scene.dump()
    };
    chord(&mut desktop, LOGO | SHIFT, key::O);
    assert!(desktop.overlay_shown() && desktop.dirty());
    desktop.frame_cost(Duration::from_micros(321));
    assert!(desktop.dirty());
    // The first frame with it counts everything as redrawn.
    matches(&mut desktop, "overlay-first");
    // Moving focus redraws only the edges the two rings are on.
    chord(&mut desktop, LOGO, key::H);
    matches(&mut desktop, "overlay-focus");
    chord(&mut desktop, LOGO | SHIFT, key::O);
    chord(&mut desktop, LOGO, key::L);
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    assert_eq!(scene.dump(), plain, "off, it leaves nothing behind");
}

#[test]
fn a_frame_cost_asks_for_no_frame() {
    let mut desktop = desktop(1);
    desktop.show_overlay(true);
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    desktop.frame_cost(Duration::from_micros(9));
    assert!(!desktop.dirty() && !desktop.animating());
}

#[test]
fn fullscreen_has_no_ring() {
    let mut desktop = desktop(2);
    chord(&mut desktop, LOGO | SHIFT, key::F);
    matches(&mut desktop, "fullscreen");
}
