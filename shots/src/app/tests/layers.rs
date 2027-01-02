//! What a picture is made of, and what is chosen of it, by hand and by keys.

use super::*;
use crate::app::dial::Bristle;
use crate::app::signs::Draws;
use crate::filter::Filter;
use crate::layers::Placed;
use crate::marks::corners;
use crate::mask::{Lays, Map, Piece};
use crate::shape::Shape;

const PLAIN: u32 = 0;

/// How much of a pixel is there.
fn alpha(of: u32) -> u32 {
    of >> 24
}

/// How far two pictures are apart at most, in any part of any pixel.
fn far(a: &Pixels, b: &Pixels) -> u8 {
    assert_eq!((a.w, a.h), (b.w, b.h));
    let apart = |(a, b): (&u32, &u32)| {
        a.to_be_bytes().iter().zip(b.to_be_bytes()).map(|(a, b)| a.abs_diff(b)).max().unwrap()
    };
    a.of.iter().zip(&b.of).map(apart).max().unwrap()
}

/// Whether two colours are about the same.
fn is_like(a: u32, b: u32) -> bool {
    a.to_be_bytes().iter().zip(b.to_be_bytes()).all(|(a, b)| a.abs_diff(b) <= 3)
}

impl Rig {
    /// With a green picture of 200 by 100 in the middle of it, as layer 1.
    fn pasted() -> Self {
        let mut rig = Self::new();
        rig.ctrl('v');
        rig.jobs();
        assert_eq!(rig.names(), ["Picture", "Pasted"]);
        rig
    }

    /// A mouse from a place of the picture to another.
    fn pull(&mut self, from: At, to: At, held: [bool; 2]) {
        let [from, to] = [from, to].map(|at| self.cell(at));
        self.drag_with(from, to, 0, held);
    }

    /// The same to the pixel: cells are too large for what is small.
    fn pull_exactly(&mut self, from: At, to: At, held: [bool; 2]) {
        let held = super::hand::Held { shift: held[0], ctrl: held[1] };
        let [from, to] = [from, to].map(|at| self.app.view.shown(at));
        self.app.press(from, held);
        self.app.moved([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0], held);
        self.app.moved(to, held);
        self.app.let_go(&mut self.ui);
        self.settle();
    }

    /// Has the layers be there and not what there is to set.
    fn listed(mut self) -> Self {
        self.key(Key::Tab);
        assert!(self.app.lists);
        self
    }

    /// Everything, as it would be saved.
    pub fn made(&self) -> Pixels {
        let base = self.app.base.as_ref().unwrap();
        finished(base, &self.app.history.now, self.app.fonts.as_deref())
    }

    /// What is seen at a place of the picture, as it would be saved.
    pub(super) fn at(&self, [x, y]: At) -> u32 {
        let of = self.made();
        of.of[y as usize * of.w + x as usize]
    }

    /// What is chosen of it, if anything is.
    fn bounds(&self) -> Option<Area> {
        self.app.history.now.pick.as_ref()?.bounds(self.app.all()[1])
    }

    fn placed(&self, nth: usize) -> &Placed {
        match &self.layers()[nth].kind {
            Kind::Placed(placed) => placed,
            other => panic!("{other:?}"),
        }
    }

    /// Opens a menu of the bar and takes one of its rows, and then one of the menu beside that.
    fn menu(&mut self, rows: &[&str]) {
        for row in rows {
            self.click_on(row);
        }
    }
}

#[test]
fn a_piece_is_chosen_added_to_and_taken_from() {
    let mut rig = Rig::new();
    rig.typed("q");
    rig.drag((20, 5), (40, 15));
    let [a, b] = [rig.place((20, 5)), rig.place((40, 15))];
    assert_eq!(rig.bounds(), Some([a, b]));
    rig.drag_with((50, 5), (60, 10), 0, SHIFT);
    let far = rig.place((60, 10));
    assert_eq!(rig.bounds().unwrap()[1], [far[0], b[1]]);
    // the right half of the first one goes
    rig.drag_with((30, 3), (45, 18), 0, CTRL);
    rig.drag_with((45, 3), (65, 18), 0, CTRL);
    let middle = rig.place((30, 3))[0];
    assert_eq!(rig.bounds(), Some([a, [middle, b[1]]]));
    // all but that
    rig.ctrl('i');
    assert_eq!(rig.bounds(), Some(rig.app.all()));
    assert!(!rig.app.picks_at(rig.place((25, 8))) && rig.app.picks_at(rig.place((35, 8))));
    rig.key(Key::Escape);
    assert!(rig.bounds().is_none() && !rig.app.is_closed);
    for _ in 0..6 {
        rig.ctrl('z');
    }
    assert!(!rig.app.history.can_go_back(), "a step each");

    rig.ctrl('a');
    assert_eq!(rig.bounds(), Some(rig.app.all()));
    rig.press(KeyEvent { ctrl: true, shift: true, ..KeyEvent::of_char('a') });
    assert!(rig.bounds().is_none());
    // it is moved without what it holds, and a click lets go of it
    rig.drag((20, 5), (40, 15));
    rig.drag((30, 10), (35, 10));
    assert_eq!(rig.bounds(), Some([a, b].map(|at| [at[0] + 50.0, at[1]])));
    rig.click((70, 18));
    assert!(rig.bounds().is_none() && rig.layers().len() == 1);
}

#[test]
fn every_way_to_choose_has_its_shape() {
    let mut rig = Rig::new();
    rig.typed("q");
    rig.press_on(Thing::By(1));
    rig.drag((20, 5), (40, 15));
    let [a, b] = [rig.place((20, 5)), rig.place((40, 15))];
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    assert!(rig.app.picks_at(middle) && !rig.app.picks_at([a[0] + 8.0, a[1] + 8.0]));
    rig.press_on(Thing::By(2));
    rig.mouse(MouseKind::Press, (20, 5), 0, FREE);
    for at in [(40, 5), (40, 15), (38, 15), (20, 6)] {
        rig.mouse(MouseKind::Motion, at, 0, FREE);
    }
    rig.mouse(MouseKind::Release, (20, 6), 0, FREE);
    // right of the line from the foot back to where it began, and not left of it
    assert!(rig.app.picks_at([b[0] - 20.0, middle[1]]));
    assert!(!rig.app.picks_at([a[0] + 20.0, b[1] - 20.0]));
    // soft, the edge is not where it ends
    rig.press_on(Thing::By(0));
    rig.key(Key::Escape);
    rig.drag((20, 5), (40, 15));
    rig.key(Key::Down);
    for _ in 0..3 {
        rig.press(KeyEvent { shift: true, ..KeyEvent::of(Key::Right) });
    }
    let pick = rig.app.history.now.pick.clone().unwrap();
    assert!(matches!(pick.of[..], [Piece::Box(..), Piece::Soften(far)] if far > 5.0), "{pick:?}");
    rig.ctrl('z');
    let pick = rig.app.history.now.pick.clone().unwrap();
    assert_eq!(pick.of.len(), 1, "what was slid is one step");
}

#[test]
fn what_is_chosen_goes_into_a_layer_of_its_own() {
    let mut rig = Rig::halves();
    rig.typed("q");
    rig.pull([100.0, 110.0], [200.0, 210.0], FREE);
    rig.ctrl('j');
    assert_eq!(rig.names(), ["Picture", "Piece"]);
    assert!(rig.app.tool == Tool::Move && rig.app.chosen == Some(1) && rig.bounds().is_none());
    assert_eq!(rig.at([150.0, 150.0]), SAND);
    rig.pull([150.0, 150.0], [550.0, 150.0], FREE);
    assert_eq!([rig.at([550.0, 150.0]), rig.at([150.0, 150.0])], [SAND; 2]);
    assert_eq!(rig.at([650.0, 150.0]), GREY);
    rig.ctrl('z');
    rig.ctrl('z');
    assert!(rig.layers().len() == 1 && rig.bounds().is_some());

    // cut out, there is nothing where it was
    rig.press(KeyEvent { ctrl: true, shift: true, ..KeyEvent::of_char('j') });
    rig.pull([150.0, 150.0], [550.0, 150.0], FREE);
    assert_eq!((rig.at([550.0, 150.0]), alpha(rig.at([150.0, 150.0]))), (SAND, 0));
    rig.ctrl('z');
    rig.ctrl('z');
    // it is taken by its own corners, and all of the picture is there without its mask
    rig.press(KeyEvent { ctrl: true, shift: true, ..KeyEvent::of_char('j') });
    let [a, _, b, _] = rig.placed(1).corners();
    let area = rig.app.layer().mask.as_ref().unwrap().bounds([800.0, 400.0]).unwrap();
    assert!(sides(area)[0] < 110.0 && [a, b] == area, "{a:?} {b:?} {area:?}");
    rig.pull_exactly(b, [b[0] + 100.0, b[1] + 100.0], FREE);
    assert!((rig.placed(1).scale - 2.0).abs() < 0.1 && rig.placed(1).corners()[0] == a);
    assert_eq!(rig.at([b[0] + 80.0, b[1] + 80.0]), SAND);
    rig.act(Act::Unmask);
    assert!(sides([rig.placed(1).corners()[0], rig.placed(1).corners()[2]])[0] > 1500.0);
    for _ in 0..3 {
        rig.ctrl('z');
    }
    // by hand it is the same, all at once
    rig.typed("v");
    rig.pull([150.0, 150.0], [550.0, 150.0], FREE);
    assert_eq!((rig.at([550.0, 150.0]), alpha(rig.at([150.0, 150.0]))), (SAND, 0));
    rig.ctrl('z');
    assert!(rig.layers().len() == 1 && rig.at([150.0, 150.0]) == SAND && rig.bounds().is_some());
    // a click on it is no cut
    let at = rig.cell([150.0, 150.0]);
    rig.click(at);
    assert!(rig.layers().len() == 1 && rig.bounds().is_some());
}

#[test]
fn what_is_chosen_goes_into_another_layer() {
    let mut rig = Rig::pasted().listed();
    assert_eq!(rig.at([400.0, 200.0]), GREEN);
    rig.press_on(Thing::Layer(0));
    rig.typed("q");
    rig.pull([100.0, 110.0], [200.0, 210.0], FREE);
    rig.app.choose(0, false);
    rig.menu(&["Select", "Move it to"]);
    assert!(rig.has("A new layer"), "{}", rig.text());
    rig.key(Key::Escape);
    rig.key(Key::Escape);
    rig.act(Act::CarryTo(rig.layers()[1].id));
    rig.jobs();
    assert_eq!(rig.names(), ["Picture", "Pasted"]);
    assert_eq!(rig.app.chosen, Some(1));
    // there as it was, but in the other layer
    assert_eq!([rig.at([150.0, 150.0]), rig.at([400.0, 200.0])], [GREY, GREEN]);
    rig.press_on(Thing::Eye(1));
    assert_eq!((alpha(rig.at([150.0, 150.0])), rig.at([400.0, 200.0])), (0, GREY));
}

#[test]
fn layers_are_merged() {
    let mut rig = Rig::pasted();
    rig.typed("b");
    rig.pull([20.0, 30.0], [100.0, 90.0], FREE);
    assert_eq!(rig.names(), ["Picture", "Pasted", "Box"]);
    let before = rig.made();
    rig.ctrl('e');
    rig.jobs();
    assert_eq!(rig.names(), ["Picture", "Pasted"]);
    let after = rig.made();
    assert!(far(&before, &after) <= 1, "it looks as it did: {}", far(&before, &after));
    rig.ctrl('z');
    assert_eq!(rig.names(), ["Picture", "Pasted", "Box"]);
    rig.press(KeyEvent { ctrl: true, shift: true, ..KeyEvent::of_char('e') });
    rig.jobs();
    assert_eq!(rig.names(), ["Merged"]);
    let after = rig.made();
    assert!(far(&before, &after) <= 1);

    // what can't be merged says why, and all stays as it is
    let mut rig = Rig::new();
    rig.ctrl('e');
    assert!(rig.has("nothing below"), "{}", rig.text());
    rig.press(KeyEvent { ctrl: true, shift: true, ..KeyEvent::of_char('e') });
    assert!(rig.has("one already"), "{}", rig.text());
    rig.act(Act::Add(New::Light));
    rig.act(Act::Add(New::Paint));
    rig.ctrl('e');
    assert!(rig.has("merge that one first") && rig.layers().len() == 3, "{}", rig.text());
    rig.typed("u");
    rig.drag((20, 5), (40, 9));
    rig.ctrl('e');
    assert!(rig.has("stays by itself"), "{}", rig.text());
}

#[test]
fn what_is_painted_over_heals() {
    // a stain on sand that is not all the same
    let of = (0..800 * 400).map(|at| {
        let (x, y) = (at % 800, at / 800);
        let stain = (x as f32 - 300.0).hypot(y as f32 - 200.0) < 20.0;
        if stain { 0xff30_2010 } else { SAND - (x / 3 % 3 * 0x0002_0202) as u32 }
    });
    let mut rig = Rig::of(100, 40, Ok(Base::new(Pixels { w: 800, h: 400, of: of.collect() })));
    rig.typed("a");
    rig.pull([500.0, 300.0], [600.0, 300.0], FREE);
    rig.typed("J");
    rig.app.slide(Dial::Brush(Bristle::Size), 70);
    rig.pull([290.0, 200.0], [310.0, 200.0], FREE);
    // it is right over the picture and not over what was drawn
    assert_eq!(rig.names(), ["Picture", "Healed", "Arrow"]);
    let lays = |rig: &Rig| match &rig.layers()[1].kind {
        Kind::Paint(strokes) => strokes.last().unwrap().lays,
        other => panic!("{other:?}"),
    };
    assert_eq!(lays(&rig), Lays::Healed(None));
    let is_sand = |rig: &Rig| is_like(rig.at([300.0, 200.0]), SAND - 0x0002_0202);
    assert!(is_sand(&rig), "{:x}", rig.at([300.0, 200.0]));
    rig.jobs();
    assert!(matches!(lays(&rig), Lays::Healed(Some(_))), "{:?}", lays(&rig));
    assert!(is_sand(&rig), "{:x}", rig.at([300.0, 200.0]));
    // what was found is no step by itself
    rig.ctrl('z');
    assert!(rig.names() == ["Picture", "Arrow"] && rig.at([300.0, 200.0]) == 0xff30_2010);
    rig.ctrl('y');
    assert!(matches!(lays(&rig), Lays::Healed(Some(_))));
    // on a mask it is a brush like any other
    rig.app.choose(1, false);
    rig.act(Act::Mask);
    rig.pull([290.0, 200.0], [310.0, 200.0], FREE);
    assert!(rig.layers()[1].mask.is_some());
}

#[test]
fn a_brush_makes_it_lighter_or_darker() {
    let mut rig = Rig::new();
    rig.typed("H");
    assert!(rig.app.tool == Tool::Lighten && rig.has("lighter"), "{}", rig.text());
    rig.pull([290.0, 200.0], [310.0, 200.0], FREE);
    let light = rig.at([300.0, 200.0]);
    assert!(light > GREY && rig.names() == ["Picture", "Lit"], "{light:x}");
    rig.pull([290.0, 200.0], [310.0, 200.0], FREE);
    assert!(rig.at([300.0, 200.0]) > light && rig.layers().len() == 2);
    rig.typed("f");
    rig.ctrl('z');
    rig.ctrl('z');
    rig.pull([290.0, 200.0], [310.0, 200.0], FREE);
    assert!(rig.at([300.0, 200.0]) < GREY);
}

#[test]
fn what_is_hidden_stays_so_whatever_is_done_with_the_layers() {
    // one pixel in two is white: of what is hidden nothing but the middle of both can be seen
    let of = (0..800 * 400).map(|at| if at % 2 == 0 { 0xffff_ffff } else { 0xff00_0000 });
    let mut rig = Rig::of(100, 40, Ok(Base::new(Pixels { w: 800, h: 400, of: of.collect() })));
    let shows = |rig: &Rig| {
        let all = (0..8).map(|by| rig.at([300.0 + by as f32, 200.0]));
        all.into_iter().any(|of| alpha(of) > 0 && !(60..200).contains(&(of & 0xff)))
    };
    assert!(shows(&rig));
    rig.typed("u");
    rig.pull([200.0, 110.0], [500.0, 310.0], FREE);
    assert!(!shows(&rig));
    // nothing lets it through: no mask, no opacity, no blend
    rig.act(Act::Mask);
    rig.app.slide(Dial::Much, 0);
    rig.act(Act::Over(Blend::Multiply));
    assert!(!shows(&rig) && rig.layers()[1].is_plain());
    // neither does a piece of the picture that is taken elsewhere, nor the picture once more over it
    rig.app.choose(0, false);
    rig.ctrl('a');
    rig.ctrl('j');
    rig.act(Act::Order(true));
    assert!(!shows(&rig), "{:?}", rig.names());
    // and no copy has it, wherever that goes
    let back = rig.app.history.now.clone();
    for (key, shift) in [('j', false), ('j', true), ('d', false)] {
        rig.app.choose(0, false);
        if key == 'j' {
            rig.typed("q");
            rig.pull([250.0, 150.0], [450.0, 250.0], FREE);
        }
        rig.press(KeyEvent { ctrl: true, shift, ..KeyEvent::of_char(key) });
        rig.app.choose(1, false);
        for _ in 0..3 {
            rig.act(Act::Order(true));
        }
        rig.app.slide(Dial::Turned, 90);
        rig.app.slide(Dial::Turned, 0);
        rig.app.history.step(|doc| doc.layers.last_mut().unwrap().carry(&Map::shift([0.0, 180.0])));
        let of = |x: f32| rig.at([x, 380.0]) & 0xff;
        let all: Vec<u32> = (0..8).map(|by| of(300.0 + by as f32)).collect();
        assert!(all.iter().all(|of| (60..200).contains(of)), "{key} {shift}: {all:?}");
        rig.app.history.step(|doc| doc.clone_from(&back));
    }
    rig.press(KeyEvent { ctrl: true, shift: true, ..KeyEvent::of_char('e') });
    rig.jobs();
    assert!(!shows(&rig) && rig.names() == ["Merged"], "{:?}", rig.names());
}

#[test]
fn what_is_hidden_stays_so_as_the_picture_is_seen_from_another_side() {
    // stripes that are there still when it is tilted, and are gone in the mean of a square
    let of = (0..800 * 400).map(|at| if at % 16 < 8 { 0xffff_ffff } else { 0xff00_0000 });
    let mut rig = Rig::of(100, 40, Ok(Base::new(Pixels { w: 800, h: 400, of: of.collect() })));
    let shows = |rig: &Rig, y: f32| {
        let all = (0..32).map(|by| rig.at([300.0 + by as f32, y]) & 0xff);
        all.into_iter().any(|of| !(50..210).contains(&of))
    };
    rig.typed("u");
    rig.pull([200.0, 110.0], [500.0, 310.0], FREE);
    let plain = rig.app.history.now.clone();
    for tilts in [[0, 30], [-25, 0], [20, -35]] {
        let shape = Shape { tilts, lean: 40, ..Shape::default() };
        rig.app.history.step(|doc| {
            doc.clone_from(&plain);
            doc.lie([800.0, 400.0], shape);
        });
        assert!(shows(&rig, 25.0) && !shows(&rig, 200.0), "{tilts:?}");
        // what is taken out of it there has no more than one sees
        rig.app.choose(0, false);
        rig.typed("q");
        rig.pull([270.0, 170.0], [370.0, 230.0], FREE);
        rig.ctrl('j');
        let mut piece = rig.layers()[1].clone();
        assert_eq!(rig.names()[1], "Piece");
        piece.carry(&Map::shift([0.0, -175.0]));
        rig.app.history.step(|doc| doc.layers.push(piece));
        assert!(!shows(&rig, 25.0), "{tilts:?}");
        // nor is there more of it as all is set back
        rig.app.history.step(|doc| doc.lie([800.0, 400.0], Shape::default()));
        assert!(!shows(&rig, 200.0), "{tilts:?}");
    }
}

#[test]
fn a_mask_hides_shows_and_goes() {
    let mut rig = Rig::pasted().listed();
    let middle = [400.0, 200.0];
    rig.press_on(Thing::Sign(Act::Mask, Draws::Mask));
    assert!(rig.app.on_mask && rig.app.tool == Tool::Brush && rig.layers()[1].mask.is_some());
    rig.app.slide(Dial::Brush(Bristle::Size), 60);
    rig.app.slide(Dial::Brush(Bristle::Soft), 0);
    rig.typed("e");
    assert!(rig.app.on_mask, "the eraser goes over the mask too");
    let at = rig.cell(middle);
    rig.click(at);
    assert_eq!((rig.at(middle), rig.at([320.0, 170.0])), (GREY, GREEN));
    rig.typed("h");
    rig.click(at);
    assert_eq!(rig.at(middle), GREEN);
    rig.ctrl('z');
    assert_eq!(rig.at(middle), GREY);
    rig.act(Act::MaskTurn);
    assert_eq!((rig.at(middle), rig.at([320.0, 170.0])), (GREEN, GREY));
    rig.act(Act::MaskOn);
    assert_eq!(rig.at([320.0, 170.0]), GREEN);
    rig.act(Act::MaskOn);
    // what it shows is chosen, and a mask is made of what is chosen
    rig.act(Act::PickMask);
    rig.act(Act::Unmask);
    assert!(rig.layers()[1].mask.is_none() && !rig.app.on_mask && rig.app.picks_at(middle));
    rig.act(Act::Mask);
    assert!(rig.bounds().is_none());
    assert_eq!((rig.at(middle), rig.at([320.0, 170.0])), (GREEN, GREY));
    // it goes along with the layer
    rig.typed("v");
    rig.pull(middle, [500.0, 300.0], FREE);
    assert_eq!((rig.at([500.0, 300.0]), rig.at(middle)), (GREEN, GREY));
    // a gradient hides one end of it
    rig.act(Act::Unmask);
    rig.act(Act::Mask);
    rig.typed("d");
    assert!(rig.app.on_mask);
    rig.pull([420.0, 290.0], [580.0, 290.0], SHIFT);
    let green = |rig: &Rig, x: f32| rig.at([x, 290.0]) >> 8 & 0xff;
    assert!(green(&rig, 405.0) < 100 && green(&rig, 595.0) > 180, "{:x}", rig.at([405.0, 290.0]));
}

#[test]
fn one_paints_on_a_layer_of_its_own() {
    let mut rig = Rig::new();
    rig.typed("h2");
    rig.app.slide(Dial::Brush(Bristle::Size), 40);
    rig.app.slide(Dial::Brush(Bristle::Soft), 0);
    rig.pull([100.0, 110.0], [300.0, 110.0], FREE);
    rig.pull([100.0, 210.0], [300.0, 210.0], FREE);
    assert_eq!(rig.names(), ["Picture", "Paint"]);
    let yellow = word(COLORS[1], 255);
    assert_eq!([rig.at([200.0, 110.0]), rig.at([200.0, 210.0])], [yellow; 2]);
    assert_eq!(rig.at([200.0, 160.0]), GREY);
    // with Shift it goes on from where it ended
    let at = rig.cell([300.0, 310.0]);
    rig.mouse(MouseKind::Press, at, 0, SHIFT);
    rig.mouse(MouseKind::Release, at, 0, SHIFT);
    assert_eq!(rig.at([300.0, 260.0]), yellow);
    rig.typed("e");
    rig.pull([200.0, 90.0], [200.0, 230.0], FREE);
    assert_eq!([rig.at([200.0, 110.0]), rig.at([200.0, 210.0])], [GREY; 2]);
    assert!(rig.layers()[1].mask.is_none(), "it takes away what was painted");
    for _ in 0..4 {
        rig.ctrl('z');
    }
    assert!(rig.layers().len() == 1 && !rig.app.history.can_go_back());

    // only where something is chosen, and half of it
    rig.typed("q");
    rig.pull([100.0, 110.0], [200.0, 210.0], FREE);
    rig.typed("h5");
    rig.app.slide(Dial::Brush(Bristle::Much), 50);
    rig.pull([50.0, 150.0], [300.0, 150.0], FREE);
    assert_eq!(rig.at([250.0, 150.0]), GREY);
    assert!(is_like(rig.at([150.0, 150.0]), 0xffad_adad), "{:x}", rig.at([150.0, 150.0]));
    // on the picture itself the eraser hides
    let mut rig = Rig::new();
    rig.typed("e");
    rig.app.slide(Dial::Brush(Bristle::Soft), 0);
    rig.pull([100.0, 110.0], [300.0, 110.0], FREE);
    assert!(alpha(rig.at([200.0, 110.0])) == 0 && rig.layers().len() == 1);
}

#[test]
fn a_piece_is_painted_elsewhere() {
    let mut rig = Rig::halves();
    rig.typed("j");
    rig.app.slide(Dial::Brush(Bristle::Soft), 0);
    let goal = rig.cell([600.0, 210.0]);
    rig.click(goal);
    assert!(rig.has("First hold Ctrl") && rig.layers().len() == 1, "{}", rig.text());
    let source = rig.cell([200.0, 210.0]);
    rig.mouse(MouseKind::Press, source, 0, CTRL);
    rig.mouse(MouseKind::Release, source, 0, CTRL);
    rig.pull([600.0, 210.0], [650.0, 210.0], FREE);
    assert_eq!([rig.at([600.0, 210.0]), rig.at([650.0, 210.0])], [SAND; 2]);
    assert_eq!(rig.at([600.0, 310.0]), GREY);
}

#[test]
fn a_gradient_is_drawn_and_pulled() {
    let mut rig = Rig::new();
    rig.typed("d4");
    rig.pull([100.0, 210.0], [700.0, 210.0], SHIFT);
    assert_eq!(rig.names(), ["Picture", "Gradient"]);
    let blue = word(COLORS[3], 255);
    assert!(is_like(rig.at([50.0, 210.0]), blue) && is_like(rig.at([750.0, 210.0]), GREY));
    // to black, and of another colour
    rig.click_on("to black");
    assert!(is_like(rig.at([750.0, 210.0]), 0xff00_0000), "{:x}", rig.at([750.0, 210.0]));
    rig.typed("1");
    assert!(is_like(rig.at([50.0, 210.0]), word(COLORS[0], 255)));
    rig.pull([700.0, 210.0], [300.0, 210.0], FREE);
    assert!(rig.layers().len() == 2 && is_like(rig.at([350.0, 210.0]), 0xff00_0000));
    // a click is none
    let mut rig = Rig::new();
    rig.typed("d");
    rig.click((20, 8));
    assert!(rig.layers().len() == 1 && !rig.app.history.can_go_back());
}

#[test]
fn filters_lie_over_the_layers_below_and_can_be_changed() {
    let mut rig = Rig::halves();
    rig.typed("x");
    rig.jobs();
    let first = Thing::Small(Dial::Filter, 0);
    rig.press_on(first);
    assert_eq!((rig.layers().len(), rig.app.chosen), (2, Some(1)));
    for (nth, (filter, name, _)) in FILTERS.into_iter().enumerate() {
        rig.press_on(Thing::Small(Dial::Filter, nth));
        assert!(rig.layers().len() == 2 && rig.app.filter() == Some(filter), "{name}");
        for (at, _) in filter.slides().iter().enumerate() {
            let dial = Dial::Set(filter, at);
            let [least, most, _] = dial.range();
            for to in [least, most] {
                rig.app.slide(dial, to);
                assert_eq!(rig.app.slid(dial), to, "{name}: {}", dial.name());
            }
            let (x, y) = rig.on_board(Thing::Dial(dial));
            rig.mouse_at(MouseKind::Press, (x, y), 2, FREE);
            assert_eq!(rig.app.slid(dial), dial.range()[2], "{name}: {}", dial.name());
        }
    }
    // it does nothing where it is not chosen to
    let mut rig = Rig::halves();
    rig.typed("q");
    rig.pull([0.0, 10.0], [400.0, 210.0], FREE);
    rig.act(Act::Add(New::Filter(Filter::Mosaic)));
    assert!(rig.layers()[1].mask.is_some() && rig.bounds().is_none());
    // the layer below another one is not changed by it
    rig.ctrl('v');
    rig.jobs();
    rig.app.choose(1, false);
    rig.key(Key::Delete);
    assert_eq!(rig.names(), ["Picture", "Pasted"]);
}

#[test]
fn light_and_colour_are_layers_too() {
    let mut rig = Rig::new().listed();
    rig.act(Act::Add(New::Light));
    assert!(rig.app.tool == Tool::Light && rig.app.chosen == Some(1));
    rig.app.slide(Dial::Tune(Knob::Exposure), 60);
    assert!(rig.at([100.0, 100.0]) & 0xff > 0x70 && rig.app.history.now.tune == Tune::default());
    rig.press_on(Thing::Eye(1));
    assert_eq!(rig.at([100.0, 100.0]), GREY);
    rig.ctrl('q');
    rig.key(Key::Escape);
    // where one is chosen that has no light, it is the picture's, and that is chosen
    rig.act(Act::Add(New::Paint));
    rig.typed("g");
    assert_eq!((rig.app.chosen, rig.app.active()), (None, 0));
    rig.app.slide(Dial::Tune(Knob::Exposure), -60);
    assert!(rig.at([100.0, 100.0]) & 0xff < 0x40 && !rig.app.history.now.tune.is_plain());
    rig.ctrl('z');
    // and where nothing has one it is a layer of its own
    rig.act(Act::Layer(0, false));
    rig.act(Act::Drop);
    rig.act(Act::Layer(0, false));
    rig.act(Act::Drop);
    assert_eq!(rig.names(), ["Paint"]);
    rig.typed("g");
    rig.app.slide(Dial::Tune(Knob::Exposure), 60);
    assert_eq!(rig.names(), ["Paint", "Light"]);
    let mut rig = Rig::new();
    rig.typed("q");
    rig.pull([100.0, 110.0], [200.0, 210.0], FREE);
    rig.act(Act::Add(New::Colour));
    rig.typed("3");
    assert_eq!(rig.at([150.0, 150.0]), word(COLORS[2], 255));
    assert_eq!(rig.at([250.0, 150.0]), GREY);
}

#[test]
fn a_layer_lies_over_the_others_in_its_way() {
    let mut rig = Rig::pasted();
    let middle = [400.0, 200.0];
    rig = rig.listed();
    rig.press_on(Thing::Blend);
    rig.click_on("Multiply");
    assert_eq!(rig.layers()[1].blend, Blend::Multiply);
    let [_, r, g, _] = rig.at(middle).to_be_bytes();
    assert!(r < 3 && g.abs_diff((0x5a * 0xc0 / 255) as u8) < 3, "{r} {g}");
    let (x, y) = rig.on_board(Thing::Dial(Dial::Much));
    rig.mouse_at(MouseKind::WheelDown, (x + 12, y), 0, FREE);
    rig.mouse_at(MouseKind::WheelDown, (x + 12, y), 0, FREE);
    assert_eq!(rig.layers()[1].much, 92);
    rig.mouse_at(MouseKind::Press, (x + 12, y), 2, FREE);
    assert_eq!(rig.layers()[1].much, 100);
    for (blend, _) in crate::mix::BLENDS {
        rig.act(Act::Over(blend));
        assert!(rig.layers()[1].blend == blend && alpha(rig.at(middle)) == 255);
    }
}

#[test]
fn layers_go_up_and_down_by_keys_and_in_the_hand() {
    let mut rig = Rig::pasted();
    rig.typed("b");
    rig.pull([20.0, 30.0], [100.0, 90.0], FREE);
    rig.key(Key::Tab);
    let [low, high] = [1, 2].map(|nth| rig.on_board(Thing::Layer(nth)));
    rig.mouse_at(MouseKind::Press, high, 0, FREE);
    rig.mouse_at(MouseKind::Motion, low, 0, FREE);
    rig.mouse_at(MouseKind::Release, low, 0, FREE);
    assert_eq!(
        (rig.names(), rig.app.chosen),
        (["Picture", "Box", "Pasted"].map(String::from).to_vec(), Some(1))
    );
    rig.ctrl('z');
    assert_eq!(rig.names(), ["Picture", "Pasted", "Box"]);
    rig.typed("[");
    assert_eq!(rig.names(), ["Picture", "Box", "Pasted"]);
    rig.typed("]]]]");
    assert_eq!(rig.names(), ["Picture", "Pasted", "Box"]);
    // and it gets a name
    rig.key(Key::F2);
    rig.ctrl('a');
    rig.typed("sun");
    rig.key(Key::Enter);
    assert_eq!(rig.names(), ["Picture", "Pasted", "sun"]);
    assert!(rig.has("sun") && !rig.app.is_closed, "{}", rig.text());
}

#[test]
fn a_picture_is_laid_on_it_from_a_file() {
    let folder = std::env::temp_dir().join(format!("shots-laid-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("leaf.png");
    let leaf = Pixels { w: 1600, h: 400, of: vec![GREEN; 1600 * 400] };
    std::fs::write(&path, leaf.png().unwrap()).unwrap();
    let mut rig = Rig::new();
    rig.act(Act::Ask);
    rig.ui.dispatch_paste(&mut rig.app, path.to_str().unwrap());
    rig.key(Key::Enter);
    rig.jobs();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(rig.names(), ["Picture", "leaf"]);
    // as large as there is room for it
    assert_eq!((rig.placed(1).scale, rig.placed(1).middle), (0.4, [400.0, 200.0]));
    assert_eq!([rig.at([90.0, 200.0]), rig.at([70.0, 200.0])], [GREEN, GREY]);
    rig.act(Act::Ask);
    rig.typed("no");
    rig.key(Key::Enter);
    rig.jobs();
    assert!(rig.layers().len() == 2 && rig.has("No such file"), "{}", rig.text());
}

#[test]
fn a_layer_is_sized_turned_and_mirrored() {
    let mut rig = Rig::pasted();
    let [first, _, last, _] = rig.placed(1).corners();
    assert_eq!([first, last], [[300.0, 150.0], [500.0, 250.0]]);
    rig.pull_exactly(last, [last[0] + 200.0, last[1] + 100.0], FREE);
    let placed = rig.placed(1).clone();
    assert!((placed.scale - 2.0).abs() < 0.1, "{}", placed.scale);
    let corner = placed.corners()[0];
    assert!((corner[0] - first[0]).abs() < 0.1 && (corner[1] - first[1]).abs() < 0.1);
    rig.ctrl('z');
    // by what is above it, a quarter round
    let above = rig.app.handles()[4];
    rig.pull_exactly(above, [400.0 + 120.0, 200.0], SHIFT);
    let turn = rig.placed(1).turn.to_degrees();
    assert!((turn - 90.0).abs() < 0.1, "{turn}");
    assert_eq!([rig.at([400.0, 120.0]), rig.at([320.0, 200.0])], [GREEN, GREY]);
    rig.app.slide(Dial::Turned, 0);
    rig.app.slide(Dial::Large, 50);
    assert_eq!([rig.at([440.0, 200.0]), rig.at([460.0, 200.0])], [GREEN, GREY]);
    rig.act(Act::Fit);
    assert_eq!(rig.placed(1).scale, 4.0);
    rig.act(Act::Flip(true));
    assert!(rig.placed(1).is_mirrored);
    rig.act(Act::Flip(true));
    assert!(!rig.placed(1).is_mirrored);
    // the picture itself stays where it is
    rig.app.choose(0, false);
    rig.act(Act::Fit);
    assert!(rig.has("Choose a layer"), "{}", rig.text());
    rig.key(Key::Right);
    assert_eq!(rig.layers()[0].kind, Kind::Photo);
}

#[test]
fn only_what_is_chosen_is_kept() {
    let mut rig = Rig::halves();
    rig.typed("q");
    rig.pull([300.0, 110.0], [500.0, 210.0], FREE);
    let area = rig.bounds().unwrap();
    rig.act(Act::CropPick);
    assert!(rig.app.kept() == area && rig.bounds().is_none());
    let [w, h] = sides(area);
    assert!(rig.has(&format!("{w} × {h}")), "{}", rig.text());
    // what was chosen beyond the picture is not there
    rig.ctrl('z');
    rig.drag((3, 5), (40, 12));
    rig.act(Act::CropPick);
    assert_eq!(rig.app.kept()[0][0], 0.0);
}

#[test]
fn a_right_click_opens_what_can_be_done_there() {
    let mut rig = Rig::pasted();
    let at = rig.cell([400.0, 200.0]);
    rig.mouse(MouseKind::Press, at, 2, FREE);
    rig.mouse(MouseKind::Release, at, 2, FREE);
    assert!(rig.has("Merge down") && rig.has("Rename"), "{}", rig.text());
    rig.key(Key::Escape);
    assert!(!rig.has("Merge down") && !rig.app.is_closed);
    rig.typed("q");
    rig.drag((20, 5), (40, 15));
    rig.mouse(MouseKind::Press, (30, 10), 2, FREE);
    rig.mouse(MouseKind::Release, (30, 10), 2, FREE);
    assert!(rig.has("Crop to it"), "{}", rig.text());
    rig.click_on("Copy to a new layer");
    assert_eq!(rig.names(), ["Picture", "Pasted", "Piece"]);
}

#[test]
fn as_many_layers_are_seen_as_there_is_room_for() {
    let mut rig = Rig::new().listed();
    for _ in 0..9 {
        rig.act(Act::Add(New::Paint));
    }
    let seen = |rig: &Rig| {
        let Parts { above, beside, .. } = rig.app.parts;
        let id = if rig.app.plan.is_wide { beside } else { above };
        let rect = rig.ui.rect(id);
        let laid = Laid::of(Side::Panel, rig.app.plan, [rect.w, rect.h], &rig.app.shows());
        laid.all.iter().filter(|(_, thing)| matches!(thing, Thing::Layer(_))).count()
    };
    rig.press_on(Thing::Layer(9));
    rig.act(Act::Layer(0, false));
    // the chosen one is among those that are seen
    assert!(rig.app.first > 0 && seen(&rig) == 5, "{} {}", rig.app.first, seen(&rig));
    rig.on_board(Thing::Layer(0));
    let (x, y) = rig.on_board(Thing::Layer(2));
    rig.mouse_at(MouseKind::WheelUp, (x, y), 0, FREE);
    assert_eq!(rig.app.first, 4);
    // in a larger window there is room for all of them
    rig.ui.resize(150, 60);
    rig.settle();
    assert_eq!((rig.app.first, seen(&rig)), (0, 10));
}

#[test]
fn the_panel_comes_and_goes() {
    let mut rig = Rig::new();
    let is_there = |rig: &Rig| (rig.app.has_panel, rig.app.lists);
    assert_eq!(is_there(&rig), (true, false));
    for goal in [(true, true), (false, false), (true, false)] {
        rig.key(Key::Tab);
        assert_eq!(is_there(&rig), goal);
    }
    let base = Base::new(Pixels { w: 800, h: 400, of: vec![GREY; 800 * 400] });
    let mut rig = Rig::of(150, 46, Ok(base));
    let wide = rig.ui.rect(rig.app.parts.stage).w;
    assert!(rig.has("Layers") && rig.has("Normal"), "{}", rig.text());
    rig.press_on(Thing::Sign(Act::Panel, Draws::Panel));
    let now = rig.ui.rect(rig.app.parts.stage).w;
    assert!(now > wide + 30 && !rig.has("Normal"), "{wide} {now}\n{}", rig.text());
    rig.key(Key::Tab);
    assert_eq!(rig.ui.rect(rig.app.parts.stage).w, wide);
}

#[test]
fn what_lies_in_another_way_keeps_its_layers() {
    let mut rig = Rig::pasted();
    rig.typed("q");
    rig.pull([310.0, 170.0], [390.0, 230.0], FREE);
    rig.act(Act::Mask);
    rig.act(Act::Turn(Turn::Right));
    // it was left of the middle, and is above it now
    assert_eq!([rig.at([200.0, 350.0]), rig.at([200.0, 450.0])], [GREEN, GREY]);
    rig.act(Act::Turn(Turn::Left));
    assert_eq!([rig.at([350.0, 200.0]), rig.at([450.0, 200.0])], [GREEN, GREY]);
    assert_eq!(rig.placed(1).corners(), corners([[300.0, 150.0], [500.0, 250.0]]));
    assert_ne!(PLAIN, rig.at([350.0, 200.0]));
}

#[test]
fn a_layer_is_pulled_into_shape_by_its_corners() {
    let mut rig = Rig::pasted();
    rig.typed("v");
    let corners_of = |rig: &Rig| rig.placed(1).corners();
    let was = corners_of(&rig);
    assert_eq!(was[0], [300.0, 150.0]);
    rig.pull_exactly(was[1], [560.0, 100.0], CTRL);
    let now = corners_of(&rig);
    let near = |a: At, b: At| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.1;
    assert!(near(now[1], [560.0, 100.0]) && [0, 2, 3].iter().all(|nth| near(now[*nth], was[*nth])));
    assert!(rig.at([540.0, 125.0]) == GREEN && rig.at([460.0, 110.0]) == GREY);
    // pulled by its corner it gets larger and keeps its shape
    rig.pull_exactly(now[2], [now[2][0] + 50.0, now[2][1] + 40.0], FREE);
    let larger = corners_of(&rig);
    assert!(near(larger[0], now[0]) && larger[1][0] > now[1][0] + 10.0, "{larger:?}");
    rig.ctrl('z');
    // in the other way it is the other way round
    rig.press_on(Thing::Tool(Tool::Move));
    rig.typed("f");
    assert!(rig.app.pulls());
    rig.pull_exactly(now[3], [280.0, 300.0], FREE);
    assert!(near(corners_of(&rig)[3], [280.0, 300.0]));
    // where it can't go it stays, and neither that nor a click is a step
    let (so_far, shape) = (rig.app.history.now.clone(), corners_of(&rig));
    rig.pull_exactly(shape[0], [700.0, 380.0], FREE);
    rig.pull_exactly(shape[2], shape[2], FREE);
    assert!(rig.app.history.now == so_far);
    rig.act(Act::Unpull);
    assert!(rig.placed(1).pulled.is_none());
    let [a, _, b, _] = corners_of(&rig);
    assert_eq!([b[0] - a[0], b[1] - a[1]], [200.0, 100.0]);
    for _ in 0..3 {
        rig.ctrl('z');
    }
    assert_eq!(corners_of(&rig), was);
}

#[test]
fn what_is_seen_of_a_piece_is_what_is_pulled() {
    let mut rig = Rig::halves();
    rig.typed("q");
    let [a, b] = [[320.0, 100.0], [480.0, 220.0]];
    rig.pull_exactly(a, b, FREE);
    rig.ctrl('j');
    // it has a mask that hides all but that, and is a picture of its own once it is pulled
    assert!(rig.layers()[1].mask.is_some() && rig.placed(1).piece.is_some());
    rig.pull_exactly(b, [520.0, 260.0], CTRL);
    let placed = rig.placed(1);
    assert!(rig.layers()[1].mask.is_none() && placed.piece.is_none());
    assert_eq!(placed.base.size(), [160.0, 120.0]);
    let corners = placed.corners();
    assert!((corners[2][0] - 520.0).abs() < 0.1 && (corners[0][0] - 320.0).abs() < 0.1);
    assert_eq!((rig.at([330.0, 110.0]), rig.at([505.0, 245.0])), (SAND, GREY));
    rig.ctrl('z');
    assert!(rig.layers()[1].mask.is_some());

    // a text is a picture first, and then it is pulled like any other
    rig.typed("t");
    rig.click(rig.cell([100.0, 300.0]));
    rig.typed("hello");
    rig.key(Key::Enter);
    let nth = rig.app.active();
    assert!(rig.app.mark().is_some(), "{:?}", rig.names());
    let (before, name) = (rig.made(), rig.app.layer().name());
    rig.act(Act::Bake);
    rig.jobs();
    assert_eq!((rig.app.active(), rig.app.layer().name()), (nth, name));
    assert!(far(&before, &rig.made()) <= 2);
    rig.typed("v");
    let corners = rig.placed(nth).corners();
    rig.pull_exactly(corners[1], [corners[1][0] + 30.0, corners[1][1] - 30.0], CTRL);
    assert!(rig.placed(nth).pulled.is_some());
}

#[test]
fn what_is_hidden_is_not_to_be_had_by_pulling_over_it() {
    let mut rig = Rig::new();
    let of: Vec<u32> = (0..800 * 400).map(|at| if at % 2 == 0 { SAND } else { GREEN }).collect();
    rig.app.base = Ok(Arc::new(Base::new(Pixels { w: 800, h: 400, of: of.clone() })));
    rig.app.fetch = Arc::new(move || {
        Ok(Arc::new(Base::new(Pixels { w: 200, h: 100, of: of[..20_000].to_vec() })))
    });
    rig.typed("u");
    rig.pull_exactly([340.0, 160.0], [460.0, 240.0], FREE);
    rig.key(Key::Escape);
    rig.ctrl('v');
    rig.jobs();
    rig.typed("v");
    let [_, b, ..] = rig.placed(2).corners();
    rig.pull_exactly(b, [b[0] + 40.0, b[1] - 50.0], CTRL);
    assert!(rig.placed(2).pulled.is_some());
    let made = rig.made();
    for y in 170..230 {
        for pixel in &made.of[y * made.w + 350..][..100] {
            assert!(*pixel != SAND && *pixel != GREEN);
        }
    }
}
