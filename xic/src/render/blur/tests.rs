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
    ceiling: 100,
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
        fullscreen: false,
        wallpaper: 0,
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

/// The damage of a frame going from `old` to `new`, blurs spread.
fn spread(old: &Scene, new: &Scene) -> Vec<Rect> {
    let mut damage = Vec::new();
    cpu::damage(Some(old), new, &mut damage);
    Spread::default().spread(Some(old), new, &mut damage);
    damage
}

#[test]
fn a_change_under_within_reach_damages_the_whole_blurred_area_and_one_beyond_does_not() {
    let near = rect(100, 50, 4, 4);
    assert_eq!(spread(&scene(near, 2, 3), &scene(near, 9, 3)), [near, BAR]);
    let far = rect(100, 100, 4, 4);
    assert_eq!(spread(&scene(far, 2, 3), &scene(far, 9, 3)), [far]);
    // What overlaps is joined: nothing is drawn twice.
    let across = rect(0, 20, 10, 30);
    let joined = spread(&scene(across, 2, 3), &scene(across, 9, 3));
    assert_eq!(joined, [rect(0, 0, 400, 50)]);
}

#[test]
fn a_small_change_over_a_blurred_surface_draws_only_that_rect() {
    let own = rect(10, 10, 20, 20);
    assert_eq!(spread(&scene(LOW, 2, 3), &scene(LOW, 2, 4)), [own]);
}

#[test]
fn a_picture_that_changes_changes_those_over_it_that_see_it() {
    let panel = rect(0, 30, 100, 100);
    let far = rect(300, 200, 50, 50);
    let window = rect(100, 0, 20, 20);
    let stacked = |colour| {
        let mut scene = scene(window, colour, 3);
        scene.elements.push(backdrop(2, panel));
        scene.elements.push(backdrop(3, far));
        scene
    };
    // The window is under the bar and out of the panel's reach: the panel
    // changes only because the bar's picture, which it sees, does.
    let damage = spread(&stacked(2), &stacked(9));
    assert_eq!(damage, [rect(0, 0, 400, 130)]);
}

#[test]
fn a_picture_no_longer_held_is_made_anew() {
    let mut blurs = seen();
    let mut work = Vec::new();
    blurs.plan(&scene(LOW, 2, 3), |_| false, &mut work);
    assert_eq!(work.len(), 1);
}

/// Two pieces cut from the wallpaper's picture, over a window of `window`,
/// which lies on a wallpaper of `paper`.
fn frosted(paper: u32, window: u32, pieces: [Rect; 2]) -> Scene {
    let monitor = rect(0, 0, 400, 300);
    let content = Content::Frosted(Frosted {
        monitor,
        drawn: monitor,
        blur: BLUR,
    });
    let mut elements = vec![fill(monitor, paper), fill(rect(0, 0, 200, 200), window)];
    elements.extend(pieces.map(|piece| Element::new(content, piece, 0)));
    Scene {
        fullscreen: false,
        wallpaper: 1,
        size: monitor.size,
        elements,
    }
}

const PIECES: [Rect; 2] = [rect(10, 10, 50, 50), rect(300, 200, 40, 40)];

#[test]
fn one_picture_of_the_wallpaper_serves_all_that_are_seen_through_to_it() {
    let mut blurs = Blurs::default();
    let mut work = Vec::new();
    blurs.plan(&frosted(1, 2, PIECES), |_| true, &mut work);
    let [only] = work[..] else {
        panic!("{work:?}");
    };
    assert_eq!((only.backdrop.key, only.at), (wallpaper(), 1));
    assert_eq!(only.backdrop.area, rect(0, 0, 400, 300));
    // What lies between changes, or they move: it is the same picture.
    assert_eq!(made(&mut blurs, &frosted(1, 9, PIECES)), []);
    let moved = [rect(20, 10, 50, 50), PIECES[1]];
    assert_eq!(made(&mut blurs, &frosted(1, 9, moved)), []);
    assert_eq!(made(&mut blurs, &frosted(7, 9, moved)).len(), 1);
}

#[test]
fn a_wallpaper_that_changes_changes_only_the_pieces_seen_of_it() {
    let small = |colour| {
        let mut scene = frosted(1, 2, PIECES);
        // A corner of the wallpaper, far from the pieces.
        scene.elements.insert(1, fill(rect(390, 0, 10, 10), colour));
        scene.wallpaper = 2;
        scene
    };
    let damage = spread(&small(5), &small(6));
    assert_eq!(damage, [rect(390, 0, 10, 10), PIECES[0], PIECES[1]]);
    // Nothing of what lies over the wallpaper is in it.
    let under = spread(&frosted(1, 2, PIECES), &frosted(1, 9, PIECES));
    assert_eq!(under, [rect(0, 0, 200, 200)]);
}

#[test]
fn accepts_a_blur_over_a_changed_piece_and_rejects_one_beside_it() {
    let with = |paper, area| {
        let mut scene = frosted(paper, 2, PIECES);
        scene.wallpaper = 0;
        // Where nothing but the pieces changes.
        scene.elements[0].colour = 1;
        scene.elements.insert(0, fill(rect(390, 0, 10, 10), paper));
        scene.wallpaper = 1;
        scene.elements.push(backdrop(1, area));
        scene
    };
    let over = rect(300, 230, 40, 40);
    let mut blurs = Blurs::default();
    assert_eq!(made(&mut blurs, &with(3, over)).len(), 2);
    assert_eq!(made(&mut blurs, &with(4, over)).len(), 2);
    let beside = rect(100, 100, 40, 40);
    assert_eq!(made(&mut blurs, &with(4, beside)), [beside]);
    assert_eq!(made(&mut blurs, &with(5, beside)).len(), 1);
}
