//! The wand: a click, another one, a way over a thing, and what is done to each after.

use super::*;
use crate::mask::{Mask, Piece};

const RED: u32 = 0xffc8_3c32;
const YELLOW: u32 = 0xffe6_c83c;
const BLUE: u32 = 0xff32_50c8;

/// What none of the pictures is: a little more or less of each light, always the same.
fn grained(nth: usize, color: u32) -> u32 {
    let by = ((nth * 7919) ^ (nth >> 3)) % 7;
    let [alpha, rgb @ ..] = color.to_be_bytes();
    let [r, g, b] = rgb.map(|part| (usize::from(part) + by).saturating_sub(3).min(255) as u8);
    u32::from_be_bytes([alpha, r, g, b])
}

/// Areas of a colour each, on a ground.
fn with(ground: u32, all: &[([[usize; 2]; 2], u32)]) -> Rig {
    let color = |nth: usize| {
        let at = [nth % 800, nth / 800];
        let is_in =
            |area: &[[usize; 2]; 2]| (0..2).all(|n| (area[0][n]..area[1][n]).contains(&at[n]));
        all.iter().rev().find(|(area, _)| is_in(area)).map_or(ground, |(_, color)| *color)
    };
    let of = (0..800 * 400).map(|nth| grained(nth, color(nth))).collect();
    let mut rig = Rig::of(100, 40, Ok(Base::new(Pixels { w: 800, h: 400, of })));
    rig.press(KeyEvent::of_char('w'));
    rig.found();
    rig
}

/// A thing of three colours in the middle of it, 300 to 450 by 100 to 300.
fn flag() -> Rig {
    with(
        GREY,
        &[
            ([[300, 100], [350, 300]], RED),
            ([[350, 100], [400, 300]], YELLOW),
            ([[400, 100], [450, 300]], BLUE),
        ],
    )
}

const FLAG: [At; 2] = [[300.0, 100.0], [450.0, 300.0]];

impl Rig {
    /// Until the wand has nothing more to look for.
    fn found(&mut self) {
        (0..4).for_each(|_| self.jobs());
    }

    fn hovers(&mut self, at: At, held: [bool; 2]) {
        let at = self.cell(at);
        self.mouse(MouseKind::Motion, at, 0, held);
        self.found();
    }

    fn waves(&mut self, at: At, held: [bool; 2]) {
        let at = self.cell(at);
        self.mouse(MouseKind::Press, at, 0, held);
        self.mouse(MouseKind::Release, at, 0, held);
        self.found();
    }

    fn paints(&mut self, way: &[At], held: [bool; 2]) {
        let cells: Vec<_> = way.iter().map(|at| self.cell(*at)).collect();
        self.mouse(MouseKind::Press, cells[0], 0, held);
        cells.iter().for_each(|at| self.mouse(MouseKind::Motion, *at, 0, held));
        self.found();
        self.mouse(MouseKind::Release, cells[cells.len() - 1], 0, held);
        self.found();
    }

    fn slides(&mut self, dial: Dial, to: i16) {
        self.app.slide(dial, to);
        self.app.repaint(&mut self.ui);
        self.found();
    }

    fn picked(&self) -> Option<&Mask> {
        self.app.history.now.pick.as_deref()
    }

    /// Whether what is chosen is an area, but for a pixel or two.
    fn has_picked(&self, area: [At; 2]) -> bool {
        self.picked().is_some_and(|pick| is_about(pick, area))
    }
}

fn is_about(mask: &Mask, area: [At; 2]) -> bool {
    let found = mask.bounds([800.0, 400.0]);
    found
        .is_some_and(|found| (0..4).all(|n| (found[n / 2][n % 2] - area[n / 2][n % 2]).abs() < 3.0))
}

#[test]
fn a_click_takes_what_is_alike_and_no_more() {
    let mut rig = Rig::halves();
    rig.press(KeyEvent::of_char('w'));
    assert!(rig.app.tool == Tool::Select && rig.app.by == WAND);
    rig.waves([200.0, 170.0], FREE);
    assert!(rig.has_picked([[0.0, 0.0], [400.0, 400.0]]), "{:?}", rig.picked());
    rig.waves([600.0, 100.0], SHIFT);
    assert!(rig.has_picked([[0.0, 0.0], [800.0, 400.0]]));
    rig.waves([200.0, 170.0], CTRL);
    assert!(rig.has_picked([[400.0, 0.0], [800.0, 400.0]]));
    // it is gone, and there again
    rig.key(Key::Delete);
    assert_eq!((rig.at([600.0, 100.0]) >> 24, rig.at([100.0, 100.0])), (0, SAND));
    rig.ctrl('z');
    assert_eq!(rig.at([600.0, 100.0]), GREY);
    // a click is a step each
    rig.ctrl('z');
    assert!(rig.has_picked([[0.0, 0.0], [800.0, 400.0]]));
    rig.ctrl('z');
    rig.ctrl('z');
    assert_eq!(rig.picked(), None);
}

#[test]
fn how_far_it_reached_can_be_slid_after() {
    let mut rig = Rig::halves();
    rig.press(KeyEvent::of_char('w'));
    rig.found();
    assert!(!rig.app.can_reach(), "there is nothing yet that would reach any further");
    rig.waves([200.0, 170.0], FREE);
    assert!(rig.app.can_reach());
    [60, 80, 100].into_iter().for_each(|to| rig.slides(Dial::Alike, to));
    assert!(rig.has_picked([[0.0, 0.0], [800.0, 400.0]]), "{:?}", rig.picked());
    rig.slides(Dial::Alike, 20);
    assert!(rig.has_picked([[0.0, 0.0], [400.0, 400.0]]));
    // also where its edge was made soft meanwhile
    rig.slides(Dial::Edge, 20);
    assert!(rig.app.can_reach() && matches!(rig.picked().unwrap().of[..], [_, Piece::Soften(_)]));
    rig.slides(Dial::Alike, 100);
    assert!(matches!(rig.picked().unwrap().of[..], [_, Piece::Soften(_)]));
    while rig.picked().is_some() {
        rig.ctrl('z');
    }
    assert!(!rig.app.history.can_go_back(), "sliding it is no step of its own");
}

#[test]
fn another_click_in_the_same_place_takes_the_whole_thing() {
    let mut rig = flag();
    rig.waves([325.0, 200.0], FREE);
    assert!(rig.has_picked([[300.0, 100.0], [350.0, 300.0]]), "{:?}", rig.picked());
    let mut many = 1;
    while !rig.has_picked(FLAG) {
        rig.waves([325.0, 200.0], FREE);
        many += 1;
        assert!(many < 5, "{:?}", rig.picked().unwrap().bounds([800.0, 400.0]));
    }
    // there is no more of it, which is said and changes nothing
    let pick = rig.app.history.now.pick.clone();
    rig.waves([325.0, 200.0], FREE);
    assert!(rig.has_picked(FLAG) && rig.app.history.now.pick == pick);
    assert!(rig.has("That is all of it"), "{}", rig.text());
    for _ in 1..many {
        rig.ctrl('z');
    }
    assert!(rig.has_picked([[300.0, 100.0], [350.0, 300.0]]), "each was a step");
    // and anywhere else it begins again
    rig.waves([425.0, 200.0], FREE);
    assert!(rig.has_picked([[400.0, 100.0], [450.0, 300.0]]));
}

#[test]
fn what_a_click_would_take_is_seen_before() {
    let mut rig = flag();
    rig.hovers([325.0, 200.0], FREE);
    let (ahead, takes) = rig.app.ahead().expect("nothing is seen of it");
    assert!(is_about(&ahead, [[300.0, 100.0], [350.0, 300.0]]) && !takes);
    assert_eq!(rig.picked(), None);
    // the click has nothing more to look for
    rig.click((rig.cell([325.0, 200.0]).0, rig.cell([325.0, 200.0]).1));
    assert!(rig.has_picked([[300.0, 100.0], [350.0, 300.0]]));
    // then it is what another one would add, and only that
    rig.found();
    let (more, _) = rig.app.ahead().expect("nothing is seen of the rest");
    let [from, _] = more.bounds([800.0, 400.0]).unwrap();
    assert!(from[0] > 340.0, "{from:?}");
    // with Ctrl it is what would be gone
    rig.hovers([310.0, 250.0], CTRL);
    assert!(rig.app.ahead().is_some_and(|(_, takes)| takes));
    rig.hovers([100.0, 50.0], CTRL);
    let nothing = rig.app.ahead().map(|(mask, _)| mask.bounds([800.0, 400.0]));
    assert!(nothing.is_none_or(|area| area.is_none()), "nothing of that is chosen");
    // another tool has none of it, and neither has a pointer that is elsewhere
    rig.hovers([425.0, 200.0], FREE);
    assert!(rig.app.ahead().is_some());
    rig.press(KeyEvent::of_char('a'));
    rig.found();
    assert!(rig.app.ahead().is_none());
    rig.press(KeyEvent::of_char('w'));
    rig.hovers([425.0, 200.0], FREE);
    rig.app.wand_points(None);
    assert!(rig.app.ahead().is_none());
}

#[test]
fn painting_over_a_thing_takes_all_of_it() {
    let mut rig = flag();
    let way = [[320.0, 150.0], [360.0, 200.0], [400.0, 220.0], [430.0, 240.0]];
    rig.paints(&way, FREE);
    assert!(rig.has_picked(FLAG), "{:?}", rig.picked().unwrap().bounds([800.0, 400.0]));
    assert!(rig.app.trail().is_none());
    // what it goes over with Ctrl is not of it
    rig.paints(&[[420.0, 120.0], [420.0, 200.0], [425.0, 280.0]], CTRL);
    assert!(rig.has_picked([[300.0, 100.0], [400.0, 300.0]]), "{:?}", rig.picked());
    rig.ctrl('z');
    assert!(rig.has_picked(FLAG));
    rig.ctrl('z');
    assert_eq!(rig.picked(), None, "painting it is one step");
}

#[test]
fn painting_that_is_called_off_leaves_what_was_chosen() {
    let mut rig = flag();
    rig.waves([100.0, 50.0], FREE);
    let before = rig.app.history.now.pick.clone();
    assert!(before.is_some());
    let at = [[320.0, 150.0], [360.0, 200.0], [430.0, 240.0]].map(|at| rig.cell(at));
    rig.mouse(MouseKind::Press, at[0], 0, FREE);
    at.iter().for_each(|at| rig.mouse(MouseKind::Motion, *at, 0, FREE));
    assert!(rig.app.trail().is_some());
    rig.found();
    assert!(rig.has_picked(FLAG), "it is seen while one paints");
    rig.key(Key::Escape);
    rig.found();
    assert!(rig.app.history.now.pick == before && rig.app.trail().is_none());
}

#[test]
fn what_it_took_too_much_of_is_taken_back_up_to_the_edge() {
    // two that are nearly alike, and what is around them
    let (near, other) = (0xff5a_78a0, 0xff6e_82a0);
    let mut rig =
        with(0xfff0_f0e6, &[([[200, 100], [400, 300]], near), ([[400, 100], [600, 300]], other)]);
    rig.waves([300.0, 200.0], FREE);
    rig.slides(Dial::Alike, 60);
    assert!(rig.has_picked([[200.0, 100.0], [600.0, 300.0]]), "{:?}", rig.picked());
    rig.waves([500.0, 200.0], CTRL);
    assert!(rig.has_picked([[200.0, 100.0], [400.0, 300.0]]), "{:?}", rig.picked());
}

#[test]
fn what_is_taken_away_goes_with_its_rim() {
    // a light in the flag that gets less towards its edge
    let blurred = |nth: usize| {
        let (x, y) = (nth % 800, nth / 800);
        let far = (x as f32 - 400.0).hypot(y as f32 - 200.0);
        let much = ((26.0 - far) / 6.0).clamp(0.0, 1.0);
        let is_in = (200..600).contains(&x) && (50..350).contains(&y);
        let below = if is_in { [60.0, 90.0, 190.0] } else { [90.0; 3] };
        let light = [250.0, 240.0, 210.0];
        word([0, 1, 2].map(|n| (below[n] + (light[n] - below[n]) * much) as u8), 255)
    };
    let of = (0..800 * 400).map(|nth| grained(nth, blurred(nth))).collect();
    let mut rig = Rig::of(100, 40, Ok(Base::new(Pixels { w: 800, h: 400, of })));
    rig.press(KeyEvent::of_char('q'));
    rig.press(KeyEvent::of_char('w'));
    rig.found();
    rig.paints(&[[250.0, 100.0], [400.0, 200.0], [550.0, 300.0]], FREE);
    assert!(rig.has_picked([[200.0, 50.0], [600.0, 350.0]]), "{:?}", rig.picked());
    rig.waves([400.0, 200.0], CTRL);
    let pick = rig.picked().unwrap();
    let view = crate::view::View { scale: 1.0, at: [0.0; 2] };
    let cover = pick.cover([800, 400], view, &mut None);
    // of each pixel there is as much left as is not of the light
    let at = |far: usize| cover[200 * 800 + 400 + far];
    let off = |far: usize| {
        (f32::from(at(far)) - ((far as f32 - 20.0) / 6.0).clamp(0.0, 1.0) * 255.0).abs()
    };
    assert!((0..190).all(|far| off(far) < 25.0), "{:?}", (0..40).map(at).collect::<Vec<_>>());
}

#[test]
fn the_last_touch_is_the_one_that_is_meant() {
    let mut rig = flag();
    // what is clicked away was clicked before, and what is painted over as well
    rig.waves([325.0, 200.0], FREE);
    rig.waves([425.0, 200.0], SHIFT);
    assert!(rig.has_picked(FLAG));
    rig.waves([325.0, 200.0], CTRL);
    assert!(rig.has_picked([[400.0, 100.0], [450.0, 300.0]]), "{:?}", rig.picked());
    rig.waves([325.0, 200.0], SHIFT);
    assert!(rig.has_picked(FLAG));
    rig.paints(&[[325.0, 120.0], [325.0, 280.0]], CTRL);
    assert!(rig.has_picked([[400.0, 100.0], [450.0, 300.0]]), "{:?}", rig.picked());
}

#[test]
fn what_is_alike_elsewhere_is_taken_along_where_that_is_wanted() {
    let mut rig = with(GREY, &[([[100, 100], [200, 200]], RED), ([[500, 200], [700, 300]], RED)]);
    rig.waves([150.0, 150.0], FREE);
    assert!(rig.has_picked([[100.0, 100.0], [200.0, 200.0]]));
    rig.click_on("everywhere");
    rig.found();
    assert!(rig.has_picked([[100.0, 100.0], [700.0, 300.0]]), "also what was chosen before");
    rig.click_on("joined");
    rig.found();
    assert!(rig.has_picked([[100.0, 100.0], [200.0, 200.0]]));
}

#[test]
fn it_sees_the_layer_that_is_chosen() {
    let mut rig = Rig::new();
    rig.ctrl('v');
    rig.jobs();
    assert_eq!(rig.names(), ["Picture", "Pasted"]);
    rig.press(KeyEvent::of_char('w'));
    rig.waves([400.0, 200.0], FREE);
    assert!(rig.has_picked([[300.0, 150.0], [500.0, 250.0]]), "{:?}", rig.picked());
    // beside it there is nothing in that layer
    rig.key(Key::Escape);
    rig.waves([100.0, 50.0], FREE);
    assert_eq!(rig.picked(), None);
    // the picture itself is grey also below it
    rig.app.choose(0, false);
    rig.press(KeyEvent::of_char('w'));
    rig.waves([400.0, 200.0], FREE);
    assert!(rig.has_picked([[0.0, 0.0], [800.0, 400.0]]));
}
