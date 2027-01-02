//! The colour one draws with: mixed on the wheel, pulled by its parts, typed, and had again.

use super::*;

/// A window with room for the wheel.
fn wide() -> Rig {
    Rig::of(150, 46, Ok(Base::new(Pixels { w: 800, h: 400, of: vec![GREY; 800 * 400] })))
}

impl Rig {
    /// The cell of the wheel so far from its middle, as parts of how far it reaches to each side.
    fn on_wheel(&self, [across, down]: At) -> (i32, i32) {
        let (x, y) = self.on_board(Thing::Wheel);
        let rect = self.ui.rect(self.app.parts.beside);
        let laid = Laid::of(Side::Panel, self.app.plan, [rect.w, rect.h], &self.app.shows());
        let area = laid.place(Thing::Wheel).unwrap();
        let along = |from: i32, long: i32, part: f32| {
            from + ((long - 1) as f32 * (part + 1.0) / 2.0).round() as i32
        };
        (along(x, area.w, across), along(y, area.h, down))
    }

    fn mix(&mut self, from: At, to: At) {
        let (from, to) = (self.on_wheel(from), self.on_wheel(to));
        self.mouse_at(MouseKind::Press, from, 0, FREE);
        self.mouse_at(MouseKind::Motion, to, 0, FREE);
        self.mouse_at(MouseKind::Release, to, 0, FREE);
    }
}

#[test]
fn a_colour_is_mixed_on_the_wheel() {
    let mut rig = wide();
    rig.typed("b");
    // green is a third of the way around, and the middle of it is how full and how light it is
    rig.mix([0.0, -0.95], [0.76, 0.44]);
    let [r, g, b] = rig.app.ink();
    assert!(g > 230 && g > r.max(b) + 100, "{r} {g} {b}");
    rig.mix([0.0, 0.0], [0.9, -0.9]);
    let [r, g, b] = rig.app.ink();
    assert!(g == 255 && r.max(b) < 60, "{r} {g} {b}");
    rig.mix([0.0, 0.0], [-0.9, -0.9]);
    assert_eq!(rig.app.ink(), [255; 3]);
    // white has no hue, and has not lost the one it had
    rig.mix([0.0, 0.0], [0.9, -0.9]);
    let [r, g, b] = rig.app.ink();
    assert!(g == 255 && r.max(b) < 60, "{r} {g} {b}");
    assert!(!rig.app.history.can_go_back(), "nothing was drawn yet");
    rig.drag((10, 5), (30, 12));
    assert_eq!(rig.marks()[0].color, rig.app.ink());
}

#[test]
fn the_chosen_one_is_mixed_again_in_one_step() {
    let mut rig = wide();
    rig.typed("b");
    rig.drag((10, 5), (30, 12));
    let was = rig.marks()[0].color;
    rig.mix([0.0, -0.95], [0.0, 0.95]);
    let now = rig.marks()[0].color;
    assert!(now != was && now[0] < 120 && now[2] > 200, "{now:?}");
    let (x, y) = rig.on_wheel([0.0; 2]);
    rig.mouse_at(MouseKind::WheelUp, (x, y), 0, FREE);
    assert_ne!(rig.marks()[0].color, now);
    rig.ctrl('z');
    if rig.marks()[0].color != was {
        rig.ctrl('z');
    }
    assert_eq!(rig.marks()[0].color, was);
    // what is seen is the one that is chosen, whatever is drawn next
    rig.key(Key::Escape);
    rig.typed("3");
    assert_eq!(rig.app.shade(), COLORS[2]);
    rig.app.chosen = Some(1);
    assert_eq!(rig.app.shade(), was);
}

#[test]
fn a_part_of_it_is_pulled_by_what_it_says() {
    let mut rig = wide();
    rig.typed("b");
    let (x, y) = rig.on_board(Thing::Dial(Dial::Ink(2)));
    let [turn, full, light] = rig.app.mixes();
    rig.mouse_at(MouseKind::Press, (x + 2, y), 0, FREE);
    assert_eq!(rig.app.mixes(), [turn, full, light], "a press alone changes nothing");
    rig.mouse_at(MouseKind::Motion, (x - 8, y), 0, FREE);
    rig.mouse_at(MouseKind::Release, (x - 8, y), 0, FREE);
    let [.., less] = rig.app.mixes();
    assert!((15..30).contains(&(light - less)), "{light} {less}");
    assert!(rig.has(&format!("{less} %")));
}

#[test]
fn a_colour_is_typed_and_those_one_drew_with_are_had_again() {
    let mut rig = wide();
    rig.typed("b#");
    assert!(rig.has("Which colour?"), "{}", rig.text());
    rig.ctrl('a');
    rig.typed("3c8");
    rig.key(Key::Enter);
    assert!(rig.app.ink() == [51, 204, 136] && rig.has("#33cc88"), "{}", rig.text());
    rig.typed("#");
    rig.ctrl('a');
    rig.typed("no");
    rig.key(Key::Enter);
    assert!(rig.app.ink() == [51, 204, 136] && rig.has("no colour"), "{}", rig.text());
    // those one only passes are not kept
    rig.mix([0.0, 0.0], [0.5, 0.0]);
    rig.mix([0.0, 0.0], [0.3, 0.3]);
    assert_eq!(rig.app.used, [[51, 204, 136]]);
    let drawn = rig.app.ink();
    rig.drag((10, 5), (30, 12));
    assert_eq!(rig.app.used, [drawn, [51, 204, 136]]);
    rig.key(Key::Escape);
    rig.press_on(Thing::Used(1));
    assert_eq!(rig.app.ink(), [51, 204, 136]);
    for nth in 0..9 {
        rig.app.take_ink([nth, 3, 200]);
        rig.app.lay_ink();
    }
    assert!(rig.app.used.len() == super::super::ink::USED && rig.app.used[0] == [8, 3, 200]);
}

#[test]
fn without_room_for_a_wheel_there_are_its_three_parts() {
    let mut rig = Rig::of(110, 30, Ok(Base::new(Pixels { w: 80, h: 40, of: vec![GREY; 3200] })));
    rig.typed("b");
    let rect = rig.ui.rect(rig.app.parts.beside);
    let laid = Laid::of(Side::Panel, rig.app.plan, [rect.w, rect.h], &rig.app.shows());
    let has = [Thing::Wheel, Thing::Dial(Dial::Ink(0))].map(|thing| laid.place(thing).is_some());
    assert!(has[0] || has[1], "{}", rig.text());
    let wheel = has[0].then(|| laid.place(Thing::Wheel).unwrap());
    assert!(wheel.is_none_or(|area| area.h >= 7 && area.w == 2 * area.h));
}
