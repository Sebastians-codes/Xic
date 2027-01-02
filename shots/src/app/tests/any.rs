//! Whatever is done, in whichever order: it goes on, all hangs together, and all can be taken back.

use super::*;

/// Does something so many times, some at once: a window for each takes its time.
fn at_once(many: usize, does: impl Fn(usize) + Sync) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let nth @ 0.. = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                    && nth < many
                {
                    does(nth);
                }
            });
        }
    });
}

/// The same numbers each time, as if thrown.
struct Dice(u64);

impl Dice {
    fn below(&mut self, many: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % many
    }

    fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

impl Rig {
    /// With something of each kind in it, and a piece of it chosen.
    fn full() -> Self {
        let mut rig = Self::halves();
        rig.ctrl('v');
        rig.jobs();
        rig.act(Act::Mask);
        rig.act(Act::Layer(1, false));
        for letter in "hbud".chars() {
            rig.press(KeyEvent::of_char(letter));
            rig.drag_with((20, 5), (40, 12), 0, CTRL);
        }
        rig.act(Act::Add(New::Light));
        rig.act(Act::Add(New::Filter(FILTERS[2].0)));
        rig.app.choose(1, false);
        rig.press(KeyEvent::of_char('q'));
        rig.drag((30, 6), (50, 15));
        rig.jobs();
        assert_eq!(rig.layers().len(), 8);
        rig
    }

    /// The same with four of its layers in a group, which is chosen.
    fn bound() -> Self {
        let mut rig = Self::full();
        let ids: Vec<u32> = rig.layers()[1..5].iter().map(|layer| layer.id).collect();
        rig.app.choose(1, false);
        (rig.app.with, rig.app.with_which) = (ids.clone(), ids[0]);
        rig.ctrl('g');
        assert!(
            rig.app.layer().is_group() && rig.app.history.now.parts(rig.app.active()).len() == 5
        );
        rig
    }

    /// One of those that are in it is chosen.
    fn inside() -> Self {
        let mut rig = Self::bound();
        let nth = rig.app.active() - 2;
        rig.app.choose(nth, false);
        rig.settle();
        rig
    }

    /// Two are marked that are in no group.
    fn marked() -> Self {
        let mut rig = Self::full();
        rig.app.choose(2, false);
        rig.app.mark_with(3, true);
        rig.settle();
        rig
    }

    /// All hangs together.
    fn check(&self, after: &str) {
        let layers = self.layers();
        assert!(!layers.is_empty(), "{after}");
        assert!(self.app.history.first().is_like(&Doc::default()), "{after}: it can't be undone");
        assert!(self.app.chosen.is_none_or(|nth| nth < layers.len()), "{after}");
        assert!(!self.app.on_mask || self.app.layer().mask.is_some(), "{after}");
        for (nth, layer) in layers.iter().enumerate() {
            assert!(!layers[..nth].iter().any(|other| other.id == layer.id), "{after}");
            assert!(
                !layer.hides() || layer.is_plain(),
                "{after}: what hides lets something through"
            );
        }
        assert!(self.app.history.now.has_sound_groups(), "{after}: {:?}", self.tree());
        let rows = self.app.rows();
        assert!(self.app.chosen.is_none_or(|nth| rows.contains(&nth)), "{after}: out of sight");
        let [w, h] = scene::result(self.app.size(), &self.app.history.now);
        assert!(w > 0 && h > 0, "{after}");
    }
}

#[test]
fn everything_in_the_menus_does_something() {
    // where a layer is chosen, a group, one that is in it, and several
    let rigs: [fn() -> Rig; 4] = [Rig::full, Rig::bound, Rig::inside, Rig::marked];
    let of = |rig: usize| menus::all(&rigs[rig]().app).len();
    let all: Vec<(usize, usize)> =
        (0..rigs.len()).flat_map(|rig| (0..of(rig)).map(move |nth| (rig, nth))).collect();
    assert!(all.len() > 240, "{}", all.len());
    at_once(all.len(), |nth| {
        let (rig, nth) = all[nth];
        let mut rig = rigs[rig]();
        let (name, act) = menus::all(&rig.app).swap_remove(nth);
        let tell = |rig: &Rig| {
            let app = &rig.app;
            let hand = (app.tool, app.by, app.chosen, app.on_mask, app.has_panel, app.lists);
            let hand = (hand, app.shut.clone(), app.others);
            let sight = (app.looks_back, app.view, app.is_closed, app.asks, app.said.clone());
            (hand, sight, app.history.now.clone())
        };
        let (before, text) = (tell(&rig), rig.text());
        rig.act(act);
        rig.jobs();
        rig.jobs();
        rig.check(&name);
        let is_so_already = name.starts_with('●');
        assert!(is_so_already || before != tell(&rig) || text != rig.text(), "{name}: {act:?}");
    });
}

#[test]
fn whatever_is_done_can_be_taken_back() {
    let letters: Vec<char> =
        Tool::ALL.iter().map(|(.., key)| *key).chain("f1234567+-[]yw0".chars()).collect();
    at_once(16, |nth| {
        let seed = nth as u64 + 1;
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(seed));
        let mut rig = match seed % 3 {
            0 if seed.is_multiple_of(2) => Rig::bound(),
            0 => Rig::halves(),
            1 => Rig::full(),
            _ => {
                let of = (0..300 * 500).map(|at| if at % 7 < 3 { SAND } else { GREEN }).collect();
                Rig::of(150, 46, Ok(Base::new(Pixels { w: 300, h: 500, of })))
            }
        };
        let window = rig.ui.size();
        let mut done = Vec::new();
        for _ in 0..150 {
            let held = [dice.below(4) == 0, dice.below(5) == 0];
            let at = |dice: &mut Dice| {
                (dice.below(window.w as usize) as i32, dice.below(window.h as usize) as i32)
            };
            let (from, to) = (at(&mut dice), at(&mut dice));
            let what = match dice.below(9) {
                0 | 1 => {
                    let letter = dice.one_of(&letters);
                    rig.press(KeyEvent::of_char(letter));
                    format!("{letter}")
                }
                2 => {
                    let key = dice.one_of(&[
                        Key::Escape,
                        Key::Delete,
                        Key::Tab,
                        Key::Left,
                        Key::Right,
                        Key::Up,
                        Key::Down,
                        Key::Backspace,
                    ]);
                    rig.press(KeyEvent { shift: held[0], ..KeyEvent::of(key) });
                    format!("{key:?}")
                }
                3 => {
                    let letter = dice
                        .one_of(&['z', 'z', 'y', 'j', 'd', 'e', 'a', 'i', '+', '-', 'c', 'g', 'g']);
                    rig.press(KeyEvent { ctrl: true, shift: held[0], ..KeyEvent::of_char(letter) });
                    format!("ctrl {letter} {}", held[0])
                }
                4 => {
                    let (name, act) = {
                        let all = menus::all(&rig.app);
                        let nth = dice.below(all.len());
                        all[nth].clone()
                    };
                    if matches!(act, Act::Done | Act::Close | Act::Yes) {
                        continue;
                    }
                    rig.act(act);
                    name
                }
                5 => {
                    let dials = rig.app.dials();
                    if dials.is_empty() {
                        continue;
                    }
                    let (dial, to) = (dice.one_of(&dials), dice.below(500) as i16 - 200);
                    rig.app.slide(dial, to);
                    rig.settle();
                    format!("{dial:?} {to}")
                }
                6 => {
                    rig.jobs();
                    "jobs".into()
                }
                _ => {
                    let button = dice.one_of(&[0, 0, 0, 0, 2]);
                    rig.mouse_at(MouseKind::Press, from, button, held);
                    rig.mouse_at(MouseKind::Motion, to, button, held);
                    rig.mouse_at(MouseKind::Release, to, button, held);
                    format!("{button} {from:?} {to:?} {held:?}")
                }
            };
            done.push(what);
            while rig.ui.overlay_count() > 0 {
                rig.key(Key::Escape);
            }
            if rig.app.is_closed {
                break;
            }
            rig.check(&format!("{seed}: {:?}", &done[done.len().saturating_sub(8)..]));
        }
        // what is being written is written
        rig.act(Act::No);
        let now = rig.app.history.now.clone();
        let mut steps = 0;
        while rig.app.history.can_go_back() {
            rig.ctrl('z');
            steps += 1;
        }
        assert!(rig.app.history.now.is_like(&Doc::default()), "{seed}: {done:?}");
        for _ in 0..steps {
            rig.ctrl('y');
        }
        assert!(rig.app.history.now.is_like(&now), "{seed}: {done:?}");
    });
}
