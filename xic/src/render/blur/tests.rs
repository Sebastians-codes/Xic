use layout::{Rect, Size};

use super::*;
use crate::render::scene::{Backdrop, SurfaceKey};
use crate::server::Handle;

fn key(n: u32) -> SurfaceKey {
    SurfaceKey {
        client: Handle::made(n),
        surface: Handle::made(n),
    }
}

fn fill(rect: Rect, colour: u32) -> Element {
    Element::new(Content::Fill, rect, colour)
}

fn backdrop(n: u32, area: Rect) -> Element {
    strong(n, area, BLUR)
}

fn strong(n: u32, area: Rect, blur: Blur) -> Element {
    let key = key(n);
    let content = Content::Backdrop(Backdrop { key, area, blur });
    Element::new(content, area, 0)
}

const BLUR: Blur = Blur {
    on: true,
    passes: 1,
    offset: 5,
};
/// What asks for blur: a bar across the top.
const BAR: Rect = rect(0, 0, 400, 40);

const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect {
        loc: layout::Point { x, y },
        size: Size { w, h },
    }
}

/// A window of `colour` at `window` under the bar's blur, and the bar's own
/// content of colour `own` over it.
fn scene(window: Rect, colour: u32, own: u32) -> Scene {
    Scene {
        size: Size { w: 400, h: 300 },
        elements: vec![
            fill(rect(0, 0, 400, 300), 1),
            fill(window, colour),
            backdrop(1, BAR),
            fill(rect(10, 10, 20, 20), own),
        ],
    }
}

/// The areas made anew for `scene`, after `blurs` has seen what it has.
fn made(blurs: &mut Blurs, scene: &Scene) -> Vec<Rect> {
    let mut work = Vec::new();
    blurs.plan(scene, |_| true, &mut work);
    work.iter().map(|w| w.backdrop.area).collect()
}

const LOW: Rect = rect(100, 200, 50, 50);

fn seen() -> Blurs {
    let mut blurs = Blurs::default();
    assert_eq!(made(&mut blurs, &scene(LOW, 2, 3)), [BAR]);
    blurs
}

#[test]
fn rejects_making_a_picture_anew_when_nothing_under_it_changed() {
    let mut blurs = seen();
    assert_eq!(made(&mut blurs, &scene(LOW, 2, 3)), []);
    // Its own content over the blur changes.
    assert_eq!(made(&mut blurs, &scene(LOW, 2, 4)), []);
    // What changes under is further than the blur reaches.
    assert_eq!(BLUR.reach(), 20);
    assert_eq!(made(&mut blurs, &scene(LOW, 5, 4)), []);
}

#[test]
fn accepts_a_change_under_the_area_or_within_the_blurs_reach_of_it() {
    // Right under it, and just within reach below it.
    for window in [rect(100, 10, 50, 50), rect(100, 59, 50, 50)] {
        let mut blurs = Blurs::default();
        made(&mut blurs, &scene(window, 2, 3));
        assert_eq!(made(&mut blurs, &scene(window, 7, 3)), [BAR], "{window:?}");
        assert_eq!(made(&mut blurs, &scene(window, 7, 3)), []);
    }
    let mut blurs = Blurs::default();
    made(&mut blurs, &scene(rect(100, 60, 50, 50), 2, 3));
    assert_eq!(made(&mut blurs, &scene(rect(100, 60, 50, 50), 7, 3)), []);
}

#[test]
fn accepts_a_window_moving_in_under_the_blur() {
    let mut blurs = seen();
    assert_eq!(made(&mut blurs, &scene(rect(100, 20, 50, 50), 2, 3)), [BAR]);
    // And out again.
    assert_eq!(made(&mut blurs, &scene(LOW, 2, 3)), [BAR]);
}

#[test]
fn accepts_another_area_strength_or_monitor_size_and_a_picture_forgotten() {
    let mut blurs = seen();
    let mut wider = scene(LOW, 2, 3);
    wider.elements[2] = backdrop(1, rect(0, 0, 400, 41));
    assert_eq!(made(&mut blurs, &wider).len(), 1);
    wider.elements[2] = strong(1, rect(0, 0, 400, 41), Blur { offset: 6, ..BLUR });
    assert_eq!(made(&mut blurs, &wider).len(), 1);
    wider.size = Size { w: 500, h: 300 };
    assert_eq!(made(&mut blurs, &wider).len(), 1);
    blurs.forget();
    assert_eq!(made(&mut blurs, &wider).len(), 1);
}

#[test]
fn one_picture_serves_all_pieces_of_a_surfaces_region() {
    let mut pieces = scene(LOW, 2, 3);
    pieces.elements.insert(3, pieces.elements[2]);
    pieces.elements[3].rect = rect(0, 30, 100, 10);
    let mut blurs = Blurs::default();
    assert_eq!(made(&mut blurs, &pieces), [BAR]);
    assert_eq!(made(&mut blurs, &pieces), []);
}

#[test]
fn a_picture_made_anew_makes_those_over_it_that_see_it_anew_too() {
    let panel = rect(0, 30, 100, 100);
    let far = rect(300, 200, 50, 50);
    let stacked = |colour| {
        let mut scene = scene(rect(100, 0, 20, 20), colour, 3);
        scene.elements.push(backdrop(2, panel));
        scene.elements.push(backdrop(3, far));
        scene
    };
    let mut blurs = Blurs::default();
    assert_eq!(made(&mut blurs, &stacked(2)), [BAR, panel, far]);
    assert_eq!(made(&mut blurs, &stacked(9)), [BAR, panel]);
}

#[test]
fn a_change_within_reach_damages_the_whole_blurred_area_and_one_beyond_does_not() {
    let scene = scene(LOW, 2, 3);
    let near = rect(100, 50, 4, 4);
    let mut damage = vec![near];
    spread(&scene, &mut damage);
    assert_eq!(damage, [near, BAR]);
    let far = rect(100, 100, 4, 4);
    let mut damage = vec![far];
    spread(&scene, &mut damage);
    assert_eq!(damage, [far]);
    // What overlaps is joined: nothing is drawn twice.
    let mut damage = vec![rect(0, 20, 10, 30)];
    spread(&scene, &mut damage);
    assert_eq!(damage, [rect(0, 0, 400, 50)]);
}

#[test]
fn a_picture_no_longer_held_is_made_anew() {
    let mut blurs = seen();
    let mut work = Vec::new();
    blurs.plan(&scene(LOW, 2, 3), |_| false, &mut work);
    assert_eq!(work.len(), 1);
}
