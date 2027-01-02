//! Layers that go together, by hand and by keys.

use super::*;
use crate::marks::corners;
use crate::mix::Blend;

impl Rig {
    /// The layers from the lowest, and in brackets those of a group before that.
    pub fn tree(&self) -> String {
        let now = &self.app.history.now;
        let mut says = String::new();
        for (nth, layer) in now.layers.iter().enumerate() {
            let parts = now.parts(nth);
            let is_end = layer.is_group() && parts.len() > 1;
            if nth > 0 && !is_end {
                says += " ";
            }
            if now.group_of(nth).is_some_and(|group| now.parts(group).start == nth) {
                says += "(";
            }
            if layer.is_group() {
                says += if is_end { ")" } else { "()" };
            } else {
                says += &layer.name();
            }
        }
        says
    }

    /// Three arrows beside each other on the picture, each a layer: 1, 2 and 3.
    fn arrows() -> Self {
        let mut rig = Self::new();
        rig.typed("b");
        for nth in 0..3 {
            rig.drag_with((10 + nth * 22, 4), (26 + nth * 22, 10), 0, CTRL);
        }
        for (nth, name) in ["a", "b", "c"].into_iter().enumerate() {
            rig.app.history.now.layers[nth + 1].name = Some(name.into());
        }
        rig.app.history.settle();
        rig.key(Key::Escape);
        rig.typed("v");
        // what there is to set is not there, but the layers are
        rig.key(Key::Tab);
        assert!(rig.app.lists);
        assert_eq!(rig.tree(), "Picture a b c");
        rig
    }

    /// The same with two of them in a group, which is chosen.
    fn two() -> Self {
        let mut rig = Self::arrows();
        rig.press_on(Thing::Layer(2));
        rig.press_with(Thing::Layer(1), SHIFT);
        rig.ctrl('g');
        assert_eq!(rig.tree(), "Picture (a b) c");
        assert_eq!(rig.app.chosen, Some(3));
        rig
    }

    fn press_with(&mut self, of: Thing, held: [bool; 2]) {
        let at = self.on_board(of);
        self.mouse_at(MouseKind::Press, at, 0, held);
        self.mouse_at(MouseKind::Release, at, 0, held);
    }

    /// Takes a layer in the list and lets go of it over another row of it.
    fn carry_row(&mut self, of: Thing, rows: i32) {
        let (x, y) = self.on_board(of);
        self.mouse_at(MouseKind::Press, (x, y), 0, FREE);
        for step in 1..=rows.abs() {
            self.mouse_at(MouseKind::Motion, (x, y + step * rows.signum()), 0, FREE);
        }
        self.mouse_at(MouseKind::Release, (x, y + rows), 0, FREE);
    }

    fn middle_of(&self, nth: usize) -> At {
        let [a, b] = self.app.history.now.area(nth).unwrap();
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
    }
}

#[test]
fn what_is_marked_in_the_list_becomes_a_group_and_is_none_again() {
    let mut rig = Rig::arrows();
    let before = rig.made();
    rig.press_on(Thing::Layer(1));
    rig.press_with(Thing::Layer(3), CTRL);
    assert!(rig.has("group them"), "{}", rig.text());
    rig.ctrl('g');
    // they lie where the highest of them lay
    assert_eq!(rig.tree(), "Picture b (a c)");
    assert!(before == rig.made(), "a group by itself changes nothing");
    rig.ctrl('g');
    assert!(rig.app.said.as_ref().is_some_and(|(says, _)| says.contains("can't lie in another")));
    // a layer more goes into it
    rig.press_with(Thing::Layer(1), SHIFT);
    rig.ctrl('g');
    assert_eq!(rig.tree(), "Picture (a c b)");
    rig.press(KeyEvent { ctrl: true, shift: true, ..KeyEvent::of_char('g') });
    assert_eq!(rig.tree(), "Picture a c b");
    for _ in 0..3 {
        rig.ctrl('z');
    }
    assert_eq!(rig.tree(), "Picture a b c");
    // one that is marked twice is not
    rig.press_on(Thing::Layer(1));
    rig.press_with(Thing::Layer(3), CTRL);
    rig.press_with(Thing::Layer(3), CTRL);
    assert_eq!(rig.app.marked().len(), 1);
    rig.press_with(Thing::Layer(2), SHIFT);
    rig.key(Key::Delete);
    assert_eq!(rig.tree(), "Picture c");
}

#[test]
fn a_group_is_shut_and_opened_and_keys_step_into_it_and_out() {
    let mut rig = Rig::two();
    assert_eq!(rig.app.rows(), [4, 3, 2, 1, 0]);
    rig.press_on(Thing::Fold(3));
    assert_eq!(rig.app.rows(), [4, 3, 0]);
    // a shut one is stepped over, an open one is gone through
    rig.press_on(Thing::Layer(4));
    rig.typed("[");
    assert_eq!(rig.tree(), "Picture c (a b)");
    rig.typed("]");
    rig.press_on(Thing::Fold(3));
    let mut seen = Vec::new();
    for _ in 0..5 {
        rig.typed("[");
        seen.push(rig.tree());
    }
    let down = [
        "Picture (a b c)",
        "Picture (a c b)",
        "Picture (c a b)",
        "Picture c (a b)",
        "c Picture (a b)",
    ];
    assert_eq!(seen, down);
    for of in down.iter().rev().skip(1) {
        rig.typed("]");
        assert_eq!(rig.tree(), *of);
    }
    rig.typed("]");
    assert_eq!(rig.tree(), "Picture (a b) c");
    // what one works on is to be seen
    rig.app.choose(1, false);
    rig.press_on(Thing::Fold(3));
    assert_eq!((rig.app.chosen, rig.app.rows().len()), (Some(3), 3));
}

#[test]
fn a_layer_is_dragged_into_a_group_and_a_group_past_others() {
    let mut rig = Rig::two();
    // from above over the group's own row, which is below it then
    rig.carry_row(Thing::Layer(4), 1);
    assert_eq!(rig.tree(), "Picture (a b c)");
    rig.ctrl('z');
    assert_eq!(rig.tree(), "Picture (a b) c", "all of it is one step");
    rig.carry_row(Thing::Layer(4), 3);
    assert_eq!(rig.tree(), "Picture (c a b)");
    rig.carry_row(Thing::Layer(1), 1);
    assert_eq!(rig.tree(), "c Picture (a b)");
    rig.ctrl('z');
    rig.ctrl('z');
    // up over its own group it is out of it
    rig.carry_row(Thing::Layer(2), -1);
    assert_eq!(rig.tree(), "Picture (a) b c");
    rig.ctrl('z');
    // a group has all that is in it along
    rig.carry_row(Thing::Layer(3), -1);
    assert_eq!(rig.tree(), "Picture c (a b)");
    assert!(rig.app.carried.is_none() && rig.app.rows().len() == 5);
    rig.carry_row(Thing::Fold(4), 2);
    assert_eq!(rig.tree(), "(a b) Picture c", "{:?}", rig.app.rows());
    rig.ctrl('z');
    rig.ctrl('z');
    assert_eq!(rig.tree(), "Picture (a b) c");
}

#[test]
fn a_group_goes_with_the_hand_as_one() {
    let mut rig = Rig::two();
    let (at, other) = (rig.middle_of(1), rig.middle_of(2));
    // one of its boxes is taken by its edge, and the other one goes along
    let [a, _] = rig.app.history.now.area(1).unwrap();
    rig.key(Key::Escape);
    let from = rig.cell([a[0] + 2.0, at[1]]);
    rig.drag(from, (from.0 + 5, from.1 + 4));
    assert_eq!(rig.app.chosen, Some(3), "it is the group that is meant");
    let by = |from: At, to: At| [to[0] - from[0], to[1] - from[1]];
    assert_eq!(by(at, rig.middle_of(1)), [50.0, 80.0]);
    assert_eq!(by(other, rig.middle_of(2)), [50.0, 80.0]);
    rig.key(Key::Right);
    assert_eq!(by(at, rig.middle_of(1)), [51.0, 80.0]);
    // by a corner it gets larger, and the lines too
    let area = rig.app.history.now.area(3).unwrap();
    let handles = rig.app.handles();
    assert_eq!(handles, corners(area), "a box can't be turned");
    let wide = rig.marks()[0].wide;
    let half = [0, 1].map(|side| (area[0][side] + area[1][side]) / 2.0);
    let [from, to] = [area[1], half].map(|at| rig.app.view.shown(at));
    rig.app.press(from, super::hand::Held::default());
    rig.app.moved(to, super::hand::Held::default());
    rig.app.let_go(&mut rig.ui);
    let now = rig.app.history.now.area(3).unwrap();
    assert!((sides(now)[0] / sides(area)[0] - 0.5).abs() < 0.02, "{area:?} {now:?}");
    assert!((rig.marks()[0].wide / wide - 0.5).abs() < 0.01);
    rig.ctrl('z');
    // one that is chosen in there goes by itself
    rig.press_on(Thing::Layer(1));
    let before = rig.middle_of(2);
    rig.key(Key::Right);
    assert_eq!(rig.middle_of(2), before);
    let [a, _] = rig.app.history.now.area(2).unwrap();
    let from = rig.cell([a[0] + 2.0, before[1]]);
    rig.click(from);
    assert_eq!(rig.app.chosen, Some(2), "so does the next one that is taken there");
}

#[test]
fn what_a_group_has_of_its_own_counts_for_all_in_it() {
    let mut rig = Rig::two();
    let full = rig.made();
    rig.press_on(Thing::Eye(3));
    let none = rig.made();
    rig.press_on(Thing::Eye(3));
    rig.app.slide(Dial::Much, 50);
    let half = rig.made();
    let [x, y] = rig.app.history.now.area(1).unwrap()[0].map(|v| v as usize + 2);
    for (a, (b, c)) in
        full.of.iter().zip(none.of.iter().zip(&half.of)).skip(y * full.w + x).take(200)
    {
        let parts = [a, b, c].map(|of| of.to_be_bytes().map(i32::from));
        for nth in 0..4 {
            let middle = (parts[0][nth] + parts[1][nth]) / 2;
            assert!((middle - parts[2][nth]).abs() <= 2, "{parts:?}");
        }
    }
    // merged it lies as it did, and is one
    rig.ctrl('e');
    rig.jobs();
    assert_eq!(rig.tree(), "Picture Group c");
    assert_eq!(rig.app.layer().much, 50);
    let now = rig.made();
    let far = now.of.iter().zip(&half.of).map(|(a, b)| {
        a.to_be_bytes().iter().zip(b.to_be_bytes()).map(|(a, b)| a.abs_diff(b)).max().unwrap()
    });
    assert!(far.max().unwrap() <= 2);
}

#[test]
fn light_in_a_group_that_is_apart_is_that_of_no_more_than_the_group() {
    let mut rig = Rig::halves();
    rig.ctrl('v');
    rig.jobs();
    rig.ctrl('g');
    rig.act(Act::Add(New::Light));
    assert_eq!(rig.tree(), "Picture (Pasted Light)");
    rig.app.slide(Dial::Tune(Knob::Exposure), 60);
    let at = |of: &Pixels, [x, y]: [usize; 2]| of.of[y * of.w + x];
    let (beside, on) = ([20, 20], [400, 200]);
    let bright = rig.made();
    assert!(at(&bright, beside) != SAND && at(&bright, on) != GREEN);
    rig.app.choose(3, false);
    rig.act(Act::Apart);
    let apart = rig.made();
    assert_eq!((at(&apart, beside), at(&apart, on)), (SAND, at(&bright, on)));
    // and so it is where it lies over the rest in another way
    rig.act(Act::Apart);
    rig.act(Act::Over(Blend::Multiply));
    assert_eq!(at(&rig.made(), beside), SAND);
}

#[test]
fn what_is_hidden_stays_so_in_a_group_and_below_one() {
    let mut rig = Rig::halves();
    // a fine pattern that can be told from its middle
    let of = (0..800 * 400).map(|at| if at % 2 == 0 { SAND } else { GREEN }).collect();
    rig.app.base = Ok(Arc::new(Base::new(Pixels { w: 800, h: 400, of })));
    rig.typed("u");
    rig.drag((20, 4), (40, 12));
    let area = rig.app.history.now.area(1).unwrap();
    let is_gone = |rig: &Rig| {
        let of = rig.made();
        let y = ((area[0][1] + area[1][1]) / 2.0) as usize;
        let row = &of.of[y * of.w + area[0][0] as usize + 4..][..100];
        row.iter().all(|pixel| *pixel != SAND && *pixel != GREEN)
    };
    assert!(is_gone(&rig));
    rig.ctrl('g');
    rig.app.slide(Dial::Much, 10);
    assert!(is_gone(&rig), "a group that is faint hides no less");
    rig.ctrl('a');
    rig.act(Act::Clear);
    assert!(is_gone(&rig), "nor does one with a mask");
    rig.act(Act::PickNone);
    // the picture goes into a group, is doubled, and what is hidden is in neither
    rig.act(Act::Layer(0, false));
    rig.ctrl('g');
    rig.ctrl('j');
    rig.jobs();
    let many = rig.layers().len();
    rig.act(Act::Eye(0));
    assert!(many == 6 && rig.tree() == "(Picture) (Picture) (Hidden)", "{}", rig.tree());
    assert!(is_gone(&rig));
    rig.app.choose(5, false);
    rig.key(Key::Delete);
    assert!(rig.app.history.now.hidden().next().is_none(), "{}", rig.tree());
    assert!(is_gone(&rig), "the double never had it");
}

#[test]
fn what_is_new_goes_into_the_group_one_works_in() {
    let mut rig = Rig::two();
    rig.act(Act::Add(New::Paint));
    assert_eq!(rig.tree(), "Picture (a b Paint) c");
    rig.app.choose(1, false);
    rig.act(Act::Add(New::Light));
    assert_eq!(rig.tree(), "Picture (a Light b Paint) c");
    rig.app.choose(6, false);
    rig.act(Act::Add(New::Group));
    assert_eq!(rig.tree(), "Picture (a Light b Paint) c ()");
    rig.typed("b");
    rig.drag_with((70, 14), (80, 18), 0, CTRL);
    assert_eq!(rig.tree(), "Picture (a Light b Paint) c (Box)");
    // once more with all in it
    rig.app.choose(5, false);
    rig.ctrl('j');
    assert_eq!(rig.tree(), "Picture (a Light b Paint) (a Light b Paint) c (Box)");
    assert!(rig.app.layer().is_group() && rig.app.active() == 10);
    rig.key(Key::Delete);
    assert_eq!(rig.tree(), "Picture (a Light b Paint) c (Box)");
}
