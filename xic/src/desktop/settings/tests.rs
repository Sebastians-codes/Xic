use layout::{Size, Tune, ViewMode};

use super::*;
use crate::backend::Event;
use crate::desktop::Options;
use crate::render::scene::{Content, Scene};
use layout::{Action, Horizontal};

/// With the windows still: their growing in is not what these look at.
fn desktop() -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo: 2,
        alt_is_mod: false,
    });
    desktop.change(Change::Animations(false));
    desktop.handle(Event::Resized(Size { w: 1000, h: 800 }), Duration::ZERO);
    desktop
}

fn picture(desktop: &mut Desktop) -> Scene {
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    scene
}

#[test]
fn accepts_a_value_of_each_kind() {
    let tune = |t| Ok(Change::Layout(t));
    assert_eq!(read("gaps", "0"), tune(Tune::Gaps(0)));
    assert_eq!(read("default-width", "1"), tune(Tune::DefaultWidth(1.0)));
    let shares = Tune::Presets(vec![0.25, 0.5]);
    assert_eq!(read("presets", "0.25, 0.5"), tune(shares));
    let mode = Tune::ViewMode(ViewMode::Center);
    assert_eq!(read("view-mode", "center"), tune(mode));
    let cooldown = Tune::WheelCooldown(Duration::from_millis(20));
    assert_eq!(read("wheel-cooldown-ms", "20"), tune(cooldown));
    assert_eq!(
        read("focus-ring", "#ff8000"),
        Ok(Change::FocusRing(0xff8000))
    );
    assert_eq!(read("background", "000000"), Ok(Change::Background(0)));
    assert_eq!(read("overlay", "on"), Ok(Change::Overlay(true)));
    assert_eq!(read("corner-radius", "20"), Ok(Change::CornerRadius(20)));
    let layers = Ok(Change::LayerCornerRadius(0));
    assert_eq!(read("layer-corner-radius", "0"), layers);
    assert_eq!(read("active-opacity", "1"), Ok(Change::ActiveOpacity(1.0)));
    let inactive = Ok(Change::InactiveOpacity(0.9));
    assert_eq!(read("inactive-opacity", "0.9"), inactive);
}

#[test]
fn rejects_unknown_settings_and_values_out_of_range() {
    let unknown = read("gap", "4").unwrap_err();
    assert!(unknown.contains("unknown setting \"gap\""), "{unknown}");
    for (key, value) in [
        ("gaps", "-1"),
        ("gaps", "257"),
        ("gaps", "four"),
        ("gaps", ""),
        ("default-width", "0"),
        ("default-width", "1.5"),
        ("min-width", "NaN"),
        ("width-step", "inf"),
        ("presets", ""),
        ("presets", "0.5,0.5"),
        ("presets", "0.6,0.5"),
        ("presets", "0.5,"),
        ("wheel-cooldown-ms", "10001"),
        ("view-mode", "left"),
        ("spring-stiffness", "99"),
        ("spring-stiffness", "inf"),
        ("background", "fff"),
        ("background", "+12345"),
        ("focus-ring", "gggggg"),
        ("focus-ring-width", "65"),
        ("client-ring", "e1e1e1"),
        ("client-ring", "none"),
        ("overlay", "1"),
        ("corner-radius", "-1"),
        ("corner-radius", "129"),
        ("layer-corner-radius", "1.5"),
        ("active-opacity", "0"),
        ("active-opacity", "1.01"),
        ("inactive-opacity", "NaN"),
        ("scale", "0.9"),
        ("scale", "3.1"),
        ("scale", "NaN"),
    ] {
        let said = read(key, value).expect_err(value);
        assert!(said.starts_with(&format!("{key} takes ")), "{said}");
    }
}

#[test]
fn every_setting_listed_takes_the_value_shown() {
    let desktop = desktop();
    let list = desktop.settings();
    assert_eq!(list.lines().count(), keys().count());
    for line in list.lines() {
        let (key, rest) = line.split_once(' ').unwrap();
        let (value, takes) = rest.split_once("    (").unwrap();
        assert!(read(key, value).is_ok(), "{line}");
        assert!(takes.ends_with(')'), "{line}");
    }
}

#[test]
fn a_change_is_listed_and_seen_in_the_picture() {
    let mut desktop = desktop();
    let before = picture(&mut desktop);
    for (key, value) in [
        ("gaps", "20"),
        ("background", "112233"),
        ("focus-ring", "445566"),
        ("focus-ring-width", "9"),
    ] {
        desktop.change(read(key, value).unwrap());
        assert!(desktop.dirty(), "{key}");
        let listed = format!("{key} {value} ");
        assert!(desktop.settings().contains(&listed), "{listed}");
        desktop.compose(&mut Scene::default(), |_, _, _, _| {});
    }
    desktop.handle(Event::Frame, Duration::from_secs(5));
    let after = picture(&mut desktop);
    assert_eq!(after.elements[0].colour, 0x112233);
    let ring = |s: &Scene| {
        let found = s
            .elements
            .iter()
            .find(|e| matches!(e.content, Content::Border(_)));
        found.map(|e| (e.content, e.colour))
    };
    assert_eq!(ring(&after), Some((Content::Border(9), 0x445566)));
    assert_ne!(before.elements, after.elements);
    desktop.change(read("focus-ring-width", "0").unwrap());
    assert_eq!(ring(&picture(&mut desktop)), None);
}

#[test]
fn corners_and_opacity_are_listed_and_seen_in_the_picture() {
    let mut desktop = desktop();
    let plain = picture(&mut desktop);
    assert!(
        plain
            .elements
            .iter()
            .all(|e| e.corner_radius == 0 && e.opacity == 1.0)
    );
    for (key, value) in [
        ("corner-radius", "12"),
        ("active-opacity", "0.95"),
        ("inactive-opacity", "0.9"),
    ] {
        desktop.change(read(key, value).unwrap());
        assert!(desktop.dirty(), "{key}");
        let listed = format!("{key} {value} ");
        assert!(desktop.settings().contains(&listed), "{listed}");
        desktop.compose(&mut Scene::default(), |_, _, _, _| {});
    }
    let shown = picture(&mut desktop);
    // The background and the workspace's number are no window's.
    assert!(
        shown.elements[..2]
            .iter()
            .all(|e| e.corner_radius == 0 && e.opacity == 1.0)
    );
    // Two demo windows of a fill and a number each, then the focus ring.
    let of = |opacity: f32| {
        let those = shown.elements.iter().filter(|e| e.opacity == opacity);
        those.map(|e| e.corner_radius).collect::<Vec<_>>()
    };
    assert_eq!((of(0.95), of(0.9)), (vec![12, 12], vec![12, 12]));
    let ring = shown.elements.last().expect("a ring");
    assert!(matches!(ring.content, Content::Border(_)), "{ring:?}");
    // Inside a demo window, so as round as the window.
    assert_eq!((ring.opacity, ring.corner_radius), (1.0, 12));
}

#[test]
fn a_ring_colour_is_both_ends_until_the_other_is_given() {
    let mut desktop = desktop();
    let ring = |desktop: &mut Desktop| picture(desktop).elements.last().copied().unwrap();
    let set = |desktop: &mut Desktop, key, value| {
        desktop.change(read(key, value).unwrap());
        assert!(desktop.settings().contains(&format!("{key} {value} ")));
    };
    set(&mut desktop, "focus-ring", "112233");
    assert_eq!(ring(&mut desktop).content, Content::Border(3));
    set(&mut desktop, "focus-ring-end", "445566");
    set(&mut desktop, "focus-ring-angle", "90");
    set(&mut desktop, "focus-ring-opacity", "0.5");
    let found = ring(&mut desktop);
    let gradient = Content::Gradient {
        width: 3,
        middle: None,
        end: 0x445566,
        angle: 90,
    };
    assert_eq!((found.content, found.colour), (gradient, 0x112233));
    assert_eq!(found.opacity, 0.5);
    // A theme that sends one colour gets a plain ring.
    set(&mut desktop, "focus-ring", "778899");
    assert_eq!(ring(&mut desktop).content, Content::Border(3));
}

#[test]
fn a_shadow_is_drawn_as_its_settings_say() {
    let mut desktop = desktop();
    let shadows = |desktop: &mut Desktop| {
        let scene = picture(desktop);
        let shadows = scene.elements.into_iter();
        shadows
            .filter(|e| matches!(e.content, Content::Shadow { .. }))
            .collect::<Vec<_>>()
    };
    assert_eq!(shadows(&mut desktop), []);
    for (key, value) in [
        ("shadow", "on"),
        ("shadow-radius", "10"),
        ("shadow-offset", "-4"),
        ("shadow-colour", "102030"),
        ("shadow-strength", "0.5"),
        ("shadow-inactive", "0"),
    ] {
        desktop.change(read(key, value).unwrap());
        assert!(desktop.settings().contains(&format!("{key} {value} ")));
    }
    let found = shadows(&mut desktop);
    let content = Content::Shadow {
        blur: 10,
        offset: -4,
    };
    assert_eq!(found.len(), 2);
    assert!(
        found
            .iter()
            .all(|e| e.content == content && e.colour == 0x102030)
    );
    assert_eq!(found.iter().filter(|e| e.opacity == 0.5).count(), 1);
}

#[test]
fn rejects_shadow_and_gradient_values_out_of_range() {
    for (key, value) in [
        ("focus-ring-end", "red"),
        ("focus-ring-angle", "361"),
        ("focus-ring-opacity", "0"),
        ("focus-fade-ms", "2001"),
        ("shadow", "yes"),
        ("shadow-radius", "129"),
        ("shadow-offset", "-65"),
        ("shadow-offset", "65"),
        ("shadow-strength", "1.1"),
        ("shadow-inactive", "-0.1"),
    ] {
        let said = read(key, value).expect_err(value);
        assert!(said.starts_with(&format!("{key} takes ")), "{said}");
    }
}

#[test]
fn the_focus_moving_wakes_until_the_ring_has_arrived_and_no_longer() {
    let mut desktop = desktop();
    desktop.change(Change::Animations(true));
    let rings = |desktop: &mut Desktop| {
        let scene = picture(desktop);
        let rings = scene.elements.iter();
        let rings = rings.filter(|e| matches!(e.content, Content::Border(_)));
        rings.map(|e| e.opacity).collect::<Vec<_>>()
    };
    let at = |ms| Duration::from_millis(ms);
    desktop.handle(Event::Frame, at(10_000));
    assert!(!desktop.animating());
    assert_eq!(rings(&mut desktop), [1.0]);
    desktop.apply(Action::FocusColumn(Horizontal::Left));
    assert!(desktop.animating());
    desktop.handle(Event::Frame, at(10_060));
    let between = rings(&mut desktop);
    assert_eq!(between.len(), 2, "{between:?}");
    assert!(between.iter().all(|o| *o > 0.0 && *o < 1.0), "{between:?}");
    desktop.handle(Event::Frame, at(11_000));
    assert!(!desktop.animating());
    assert_eq!(rings(&mut desktop), [1.0]);
}

/// The colour of the ring in the picture as it is `ms` after the start.
fn ring_at(desktop: &mut Desktop, ms: u64) -> (u32, u32) {
    desktop.handle(Event::Frame, Duration::from_millis(ms));
    let scene = picture(desktop);
    let ring = scene.elements.iter().find_map(|e| match e.content {
        Content::Gradient { end, .. } => Some((e.colour, end)),
        Content::Border(_) => Some((e.colour, e.colour)),
        _ => None,
    });
    ring.expect("a ring")
}

/// A ring of one colour, black, on a desktop that animates, at rest.
fn black_ring() -> Desktop {
    let mut desktop = desktop();
    desktop.change(Change::ColourFadeMs(100));
    desktop.change(Change::FocusRing(0));
    desktop.change(Change::Animations(true));
    desktop.handle(Event::Frame, Duration::from_secs(10));
    desktop
}

#[test]
fn colours_fade_to_the_new_ones_once_and_then_nothing() {
    let mut desktop = black_ring();
    desktop.set_time(Duration::from_secs(10));
    desktop.change(Change::FocusRing(0xffffff));
    desktop.change(Change::FocusRingEnd(0x0000ff));
    assert!(desktop.animating());
    assert_eq!(ring_at(&mut desktop, 10_000), (0, 0), "not yet gone");
    let (start, end) = ring_at(&mut desktop, 10_050);
    assert!(start > 0 && start < 0xffffff, "{start:06x}");
    assert!(end > 0 && end < 0x0000ff, "{end:06x}");
    assert_eq!(ring_at(&mut desktop, 10_100), (0xffffff, 0x0000ff));
    assert!(!desktop.animating());
}

#[test]
fn a_colour_set_again_fades_nothing() {
    let mut desktop = black_ring();
    desktop.change(Change::FocusRing(0));
    desktop.change(Change::ShadowColour(0));
    assert!(!desktop.animating());
}
