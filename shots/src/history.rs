//! What was done to the picture, to take it back and do it again. Pure.

use crate::layers::{Kind, Layer};
use crate::marks::{Mark, What};
use crate::mask::{Held, Mask, Stroke};
use crate::shape::{Shape, around};
use crate::stand::Stand;
use crate::tune::Tune;
use crate::view::{Area, At};

/// All that was done to a picture, which itself stays as it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    /// How it lies. All else is in the pixels of the picture that lies so.
    pub shape: Shape,
    /// The piece that is kept, where not all of it is.
    pub cut: Option<Area>,
    /// The lowest first. The picture that was opened is one of them, until it is merged with others.
    pub layers: Vec<Layer>,
    /// The light of that picture.
    pub tune: Tune,
    pub stand: Option<Stand>,
    /// How large what comes of it is, in parts of 100.
    pub size: i16,
    /// What is chosen of it: what is made next is made of that.
    pub pick: Option<Held<Mask>>,
    /// The number the next layer is known by.
    pub next: u32,
}

impl Default for Doc {
    fn default() -> Self {
        Self {
            shape: Shape::default(),
            cut: None,
            layers: vec![Layer::new(0, Kind::Photo)],
            tune: Tune::default(),
            stand: None,
            size: 100,
            pick: None,
            next: 1,
        }
    }
}

impl Doc {
    /// Has a picture `of` that size lie in another shape, and all that was laid on it go along.
    pub fn lie(&mut self, of: At, shape: Shape) {
        let was = std::mem::replace(&mut self.shape, shape);
        let map = was.lies(of).back.then(&shape.lies(of).to);
        self.layers.iter_mut().for_each(|layer| layer.carry(&map));
        self.pick = self.pick.as_ref().map(|pick| Held::new(pick.carry(&map)));
        let is_other = (was.lean, was.tilts) != (shape.lean, shape.tilts);
        if is_other && was.quarters == shape.quarters {
            // it is another piece of the picture in any case: as much of it as before
            let [before, now] = [was, shape].map(|shape| shape.size(of));
            let by = |at: At| [0, 1].map(|side| at[side] * now[side] / before[side]);
            self.cut = self.cut.map(|cut| cut.map(by));
        } else {
            self.cut = self.cut.map(|cut| around(cut, |at| map.at(at)));
        }
    }

    /// The same without what was made of its light and with nothing on it.
    pub fn bare(&self) -> Self {
        Self { shape: self.shape, cut: self.cut, size: self.size, ..Self::default() }
    }

    /// Whether the same comes of both: what is chosen is no part of that.
    pub fn is_like(&self, other: &Self) -> bool {
        let plain = |doc: &Self| Self { pick: None, next: 0, ..doc.clone() };
        plain(self) == plain(other)
    }

    /// Where the picture is that was opened.
    pub fn photo(&self) -> Option<usize> {
        self.layers.iter().position(|layer| layer.kind == Kind::Photo)
    }

    /// Where the layer is that is known by a number.
    pub fn nth(&self, id: u32) -> Option<usize> {
        self.layers.iter().position(|layer| layer.id == id)
    }

    /// Lays something right over a layer, or over all. What is chosen becomes its mask, where it can
    /// have one. Answers where it is.
    pub fn push(&mut self, kind: Kind, over: Option<usize>) -> usize {
        let (nth, within) = match (&kind, over) {
            // none lies in another
            (Kind::Group(_), Some(over)) => (self.whole(over).end, None),
            _ => self.over(over),
        };
        let mut layer = Layer { within, ..Layer::new(self.next, kind) };
        self.next += 1;
        if matches!(layer.kind, Kind::Light(_) | Kind::Filter(..) | Kind::Curves(_) | Kind::Fill(_))
        {
            layer.mask = self.pick.take();
        }
        self.layers.insert(nth, layer);
        nth
    }

    /// Has a layer that was made elsewhere be one of them, where and in which group [`Doc::over`] says.
    /// Answers where it is.
    pub fn insert(&mut self, layer: Layer, (nth, within): (usize, Option<u32>)) -> usize {
        self.layers.insert(nth, Layer { id: self.next, within, ..layer });
        self.next += 1;
        nth
    }

    pub fn mark(&self, nth: usize) -> Option<&Mark> {
        match &self.layers.get(nth)?.kind {
            Kind::Mark(mark) => Some(mark),
            _ => None,
        }
    }

    pub fn mark_mut(&mut self, nth: usize) -> Option<&mut Mark> {
        match &mut self.layers.get_mut(nth)?.kind {
            Kind::Mark(mark) => Some(mark),
            _ => None,
        }
    }

    pub fn marks(&self) -> impl Iterator<Item = &Mark> {
        (0..self.layers.len()).filter_map(|nth| self.mark(nth))
    }

    /// Those that are to be seen.
    fn seen(&self) -> impl Iterator<Item = &Mark> {
        let nths = (0..self.layers.len()).filter(|nth| self.is_seen(*nth));
        nths.filter_map(|nth| self.mark(nth))
    }

    /// What is hidden has to be so before anything else is made of the picture.
    pub fn hidden(&self) -> impl Iterator<Item = &Mark> {
        self.seen().filter(|mark| matches!(mark.what, What::Blur(_)))
    }

    /// What is not in the dark.
    pub fn spots(&self) -> impl Iterator<Item = &Mark> {
        self.seen().filter(|mark| matches!(mark.what, What::Spot(_)))
    }

    /// The layer whose light it is that is slid where the `nth` is chosen: its own, if it has one, or
    /// else that of the picture.
    pub fn lit(&self, nth: Option<usize>) -> Option<usize> {
        let has = |nth: &usize| self.layers.get(*nth).is_some_and(Layer::has_light);
        nth.filter(has).or(self.photo()).or_else(|| (0..self.layers.len()).find(has))
    }

    pub fn tune_of(&self, nth: Option<usize>) -> Tune {
        match self.lit(nth).map(|nth| &self.layers[nth].kind) {
            Some(Kind::Light(tune)) => *tune,
            Some(Kind::Placed(placed)) => placed.tune,
            _ => self.tune,
        }
    }

    pub fn tune_mut(&mut self, nth: Option<usize>) -> &mut Tune {
        match self.lit(nth).map(|nth| &mut self.layers[nth].kind) {
            Some(Kind::Light(tune)) => tune,
            Some(Kind::Placed(placed)) => &mut placed.tune,
            _ => &mut self.tune,
        }
    }

    #[cfg(test)]
    pub fn marked(marks: Vec<Mark>) -> Self {
        let mut doc = Self::default();
        marks.into_iter().for_each(|mark| _ = doc.push(Kind::Mark(mark), None));
        doc
    }
}

/// So many steps can be taken back.
const MOST: usize = 500;

#[derive(Debug, Default)]
pub struct History {
    pub now: Doc,
    past: Vec<Doc>,
    ahead: Vec<Doc>,
    /// As it was before what goes on right now.
    before: Option<Doc>,
    /// What the last step did, if the next one that does the same goes on with it.
    last: Option<u32>,
}

impl History {
    /// Goes on with what was done another day, which can't be taken back.
    pub fn of(now: Doc) -> Self {
        Self { now, ..Self::default() }
    }

    /// Something begins that is one step, however often it changes until [`History::settle`].
    pub fn begin(&mut self) {
        if self.before.is_none() {
            self.before = Some(self.now.clone());
        }
    }

    /// As it was before anything was done.
    #[cfg(test)]
    pub fn first(&self) -> &Doc {
        self.past.first().or(self.before.as_ref()).unwrap_or(&self.now)
    }

    /// As it was before what goes on right now.
    pub fn before(&self) -> Option<&Doc> {
        self.before.as_ref()
    }

    /// It is done. Answers whether anything is another than before.
    pub fn settle(&mut self) -> bool {
        self.last = None;
        let Some(before) = self.before.take().filter(|before| *before != self.now) else {
            return false;
        };
        if self.past.len() == MOST {
            self.past.remove(0);
        }
        self.past.push(before);
        self.ahead.clear();
        true
    }

    /// What goes on right now never was.
    pub fn drop_it(&mut self) {
        if let Some(before) = self.before.take() {
            self.now = before;
        }
    }

    /// Does one thing that is a step by itself.
    pub fn step(&mut self, does: impl FnOnce(&mut Doc)) -> bool {
        self.begin();
        does(&mut self.now);
        self.settle()
    }

    /// Does something more that belongs to the last step.
    pub fn also(&mut self, does: impl FnOnce(&mut Doc)) {
        does(&mut self.now);
    }

    /// What is done next belongs to the last step.
    pub fn go_on(&mut self) {
        if self.before.is_none() {
            self.before = self.past.pop();
        }
    }

    /// Does a little of something: all that is done of one `kind`, one after the other, is one step.
    /// `does` is told how all was before the first of them.
    pub fn step_on(&mut self, kind: u32, does: impl FnOnce(&Doc, &mut Doc)) {
        if let Some(before) = &self.before {
            return does(before, &mut self.now);
        }
        if self.last == Some(kind)
            && let Some(before) = self.past.last()
        {
            return does(before, &mut self.now);
        }
        let before = self.now.clone();
        does(&before, &mut self.now);
        self.before = Some(before);
        if self.settle() {
            self.last = Some(kind);
        }
    }

    pub fn back(&mut self) -> bool {
        self.drop_it();
        self.last = None;
        let Some(before) = self.past.pop() else { return false };
        self.ahead.push(std::mem::replace(&mut self.now, before));
        true
    }

    pub fn again(&mut self) -> bool {
        self.drop_it();
        self.last = None;
        let Some(after) = self.ahead.pop() else { return false };
        self.past.push(std::mem::replace(&mut self.now, after));
        true
    }

    /// Has a stroke be another wherever it is, also in what can be taken back: what was still looked for
    /// as it was made is no step by itself.
    pub fn swap(&mut self, was: &Held<Stroke>, now: &Held<Stroke>) {
        let docs = self.past.iter_mut().chain(&mut self.ahead).chain(&mut self.before);
        for doc in docs.chain([&mut self.now]) {
            for layer in &mut doc.layers {
                if let Kind::Paint(strokes) = &mut layer.kind {
                    strokes.iter_mut().filter(|of| *of == was).for_each(|of| *of = now.clone());
                }
            }
        }
    }

    pub fn can_go_back(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_go_again(&self) -> bool {
        !self.ahead.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Turn;
    use crate::view::{holds, sides};

    fn cut(to: f32) -> impl FnOnce(&mut Doc) {
        move |doc| doc.cut = Some([[0.0; 2], [to, to]])
    }

    fn side(history: &History) -> f32 {
        history.now.cut.map_or(0.0, |area| area[1][0])
    }

    #[test]
    fn steps_are_taken_back_and_done_again() {
        let mut history = History::default();
        assert!(history.step(cut(1.0)) && history.step(cut(2.0)));
        assert!(!history.step(cut(2.0)), "nothing is another than before");
        assert!(history.back());
        assert_eq!(side(&history), 1.0);
        assert!(history.again());
        assert_eq!(side(&history), 2.0);
        history.back();
        history.step(cut(3.0));
        assert!(!history.again(), "what comes after something new is gone");
        assert!(history.back() && history.back() && !history.back());
        assert_eq!(history.now, Doc::default());
    }

    #[test]
    fn what_goes_on_is_one_step_or_none() {
        let mut history = History::default();
        history.begin();
        cut(1.0)(&mut history.now);
        history.begin();
        cut(2.0)(&mut history.now);
        history.settle();
        assert!(history.back());
        assert_eq!(side(&history), 0.0);
        history.begin();
        cut(5.0)(&mut history.now);
        history.drop_it();
        assert!(side(&history) == 0.0 && history.can_go_again());
    }

    #[test]
    fn little_steps_of_a_kind_are_one() {
        let mut history = History::default();
        for to in 1..5 {
            history.step_on(7, |before, doc| {
                assert_eq!(before.size, 100);
                doc.size = 100 + to;
            });
        }
        history.step_on(8, |before, doc| doc.size = before.size + 10);
        assert_eq!(history.now.size, 114);
        assert!(history.back() && history.now.size == 104);
        assert!(history.back() && history.now.size == 100 && !history.back());
    }

    #[test]
    fn what_was_drawn_goes_along_and_what_is_hidden_stays_hidden() {
        let of = [400.0, 200.0];
        let word = [[100.0, 50.0], [180.0, 70.0]];
        let mark = |what| Mark { what, color: [0; 3], wide: 4.0, is_other: false };
        let marks = vec![mark(What::Blur(word)), mark(What::Box(word))];
        let mut doc = Doc { cut: Some(word), ..Doc::marked(marks) };
        let corners = [[100.0, 50.0], [180.0, 50.0], [180.0, 70.0], [100.0, 70.0]];
        for (lean, tilts) in [(0, [0, 0]), (80, [0, 0]), (-210, [0, 0]), (30, [-20, 60])] {
            for turn in [Turn::Right, Turn::Mirror, Turn::Left, Turn::Flip] {
                let shape = Shape { lean, tilts, ..doc.shape.turned(turn) };
                doc.lie(of, shape);
                let hidden = doc.mark(1).unwrap().area();
                let grown = [hidden[0].map(|at| at - 0.01), hidden[1].map(|at| at + 0.01)];
                for corner in corners {
                    assert!(holds(grown, doc.shape.lies(of).to.at(corner)), "{shape:?}");
                }
                let [w, h] = sides(doc.mark(2).unwrap().area());
                assert_eq!([w.max(h).round(), w.min(h).round()], [80.0, 20.0]);
            }
        }
    }
}
