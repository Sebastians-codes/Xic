//! The line one bends: with the mouse, with keys, and by itself.

use super::*;
use crate::curve::Curves;

impl Rig {
    fn lines(&self) -> Option<Curves> {
        self.layers().iter().rev().find_map(|layer| match &layer.kind {
            Kind::Curves(curves) => Some(curves.clone()),
            _ => None,
        })
    }

    /// The cell where the line has a place, from the left and from the foot up.
    fn on_line(&self, at: At) -> (i32, i32) {
        let (x, y) = self.on_board(Thing::Curve);
        let rect = self.ui.rect(self.app.parts.beside);
        let laid = Laid::of(Side::Panel, self.app.plan, [rect.w, rect.h], &self.app.shows());
        let area = laid.place(Thing::Curve).unwrap();
        let along = |part: f32, long: i32| (part * (long - 1) as f32).round() as i32;
        (x + along(at[0], area.w), y + area.h - 1 - along(at[1], area.h))
    }

    fn bend(&mut self, from: At, to: At) {
        let (from, to) = (self.on_line(from), self.on_line(to));
        self.mouse_at(MouseKind::Press, from, 0, FREE);
        self.mouse_at(MouseKind::Motion, to, 0, FREE);
        self.mouse_at(MouseKind::Release, to, 0, FREE);
    }

    fn seen(&self, at: At) -> u32 {
        let base = self.app.base.as_ref().unwrap();
        let [x, y] = at.map(|v| v as usize);
        let of = scene::finished(base, &self.app.history.now, None);
        of.of[y * of.w + x]
    }
}

fn wide() -> Rig {
    let of = (0..800 * 400).map(|at| if at % 800 < 400 { SAND } else { GREY }).collect();
    let mut rig = Rig::of(150, 46, Ok(Base::new(Pixels { w: 800, h: 400, of })));
    rig.typed("G");
    rig.jobs();
    rig
}

#[test]
fn the_line_is_bent_with_the_mouse_and_a_place_pulled_off_it_is_gone() {
    let mut rig = wide();
    assert!(rig.app.tool == Tool::Curves && rig.lines().is_none() && rig.has("Curves"));
    assert!(rig.app.below.seen.is_some());
    rig.bend([0.5, 0.5], [0.5, 0.8]);
    let lines = rig.lines().unwrap();
    assert!(lines.of[0].len() == 3 && lines.of[0][1][1] > 0.7, "{lines:?}");
    assert!(rig.seen([600.0, 200.0]) > GREY && rig.names() == ["Picture", "Curves"]);
    // the same place again, and it is one layer all the time
    let y = lines.of[0][1][1];
    rig.bend([0.5, y], [0.4, 0.3]);
    let lines = rig.lines().unwrap();
    assert!(lines.of[0].len() == 3 && lines.of[0][1][1] < 0.4 && rig.layers().len() == 2);
    let (from, (x, y)) = (rig.on_line(lines.of[0][1]), rig.on_line([0.4, 0.0]));
    rig.mouse_at(MouseKind::Press, from, 0, FREE);
    rig.mouse_at(MouseKind::Motion, (x, y + 9), 0, FREE);
    assert!(rig.lines().unwrap().is_plain());
    // it is there again as long as it is held
    rig.mouse_at(MouseKind::Motion, rig.on_line([0.4, 0.5]), 0, FREE);
    assert_eq!(rig.lines().unwrap().of[0].len(), 3);
    rig.mouse_at(MouseKind::Motion, (x, y + 9), 0, FREE);
    rig.mouse_at(MouseKind::Release, (x, y + 9), 0, FREE);
    assert!(rig.lines().unwrap().is_plain());
    for left in [3, 3, 0] {
        rig.ctrl('z');
        assert_eq!(rig.lines().map_or(0, |lines| lines.of[0].len()), left, "a step each");
    }
}

#[test]
fn one_colour_is_bent_by_itself_and_keys_do_it_too() {
    let mut rig = wide();
    rig.click_on("red");
    for _ in 0..3 {
        rig.press(KeyEvent { shift: true, ..KeyEvent::of(Key::Up) });
    }
    let [_, red, green, blue] = rig.seen([600.0, 200.0]).to_be_bytes();
    assert!(red > 100 && green == 0x5a && blue == 0x5a, "{red}");
    assert!(rig.has("0 → 30"), "{}", rig.text());
    rig.typed(".");
    rig.key(Key::Left);
    assert!(rig.has("254 → 255"), "{}", rig.text());
    rig.ctrl('z');
    assert_eq!(rig.app.history.now.layers.len(), 1, "what keys do at once is one step");
    rig.ctrl('y');
    rig.click_on("Reset");
    assert!(rig.lines().unwrap().is_plain());
    // the tool goes on with the line that is there
    rig.typed("bG");
    assert_eq!(rig.app.chosen, Some(1));
}

#[test]
fn what_is_dull_goes_from_black_to_white() {
    let mut rig = wide();
    rig.click_on("Auto");
    rig.jobs();
    let [dark, bright] = [[600.0, 200.0], [200.0, 200.0]].map(|at| rig.seen(at));
    assert_eq!((dark, bright >> 16 & 255), (0xff00_0000, 255), "{bright:x}");
    rig.click_on("Auto");
    rig.jobs();
    assert!(rig.has("It goes from black to white already") && rig.layers().len() == 2);
    rig.click_on("Balance");
    rig.jobs();
    assert_eq!(rig.seen([200.0, 200.0]), 0xffff_ffff);
}

#[test]
fn it_goes_no_further_than_what_is_chosen() {
    let mut rig = wide();
    rig.typed("q");
    let (from, to) = (rig.cell([100.0, 100.0]), rig.cell([200.0, 200.0]));
    rig.drag(from, to);
    let inside = [150.0, 150.0];
    rig.typed("G");
    rig.bend([0.5, 0.5], [0.5, 0.9]);
    assert!(rig.layers()[1].mask.is_some() && rig.app.history.now.pick.is_none());
    let [within, beside] = [inside, [5.0, 5.0]].map(|at| rig.seen(at));
    assert!(within != SAND && beside == SAND, "{within:x} {beside:x} {inside:?}");
}
