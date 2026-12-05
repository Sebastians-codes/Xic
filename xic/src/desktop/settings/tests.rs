use layout::{Size, Tune, ViewMode};

use super::*;
use crate::backend::Event;
use crate::desktop::Options;
use crate::render::scene::{Content, Scene};

fn desktop() -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo: 2,
        alt_is_mod: false,
    });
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
        ("overlay", "1"),
    ] {
        let said = read(key, value).expect_err(value);
        assert!(said.starts_with(&format!("{key} takes ")), "{said}");
    }
}

#[test]
fn every_setting_listed_takes_the_value_shown() {
    let desktop = desktop();
    let list = desktop.settings();
    assert_eq!(list.lines().count(), KEYS.len());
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
