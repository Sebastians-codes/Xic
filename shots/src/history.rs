//! What was done to the picture, to take it back and do it again. Pure.

use crate::marks::Mark;
use crate::view::Area;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    /// The piece that is kept, where not all of it is.
    pub cut: Option<Area>,
    /// What was drawn first lies below the rest.
    pub marks: Vec<Mark>,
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
}

impl History {
    /// Something begins that is one step, however often it changes until [`History::settle`].
    pub fn begin(&mut self) {
        if self.before.is_none() {
            self.before = Some(self.now.clone());
        }
    }

    /// As it was before what goes on right now.
    pub fn before(&self) -> Option<&Doc> {
        self.before.as_ref()
    }

    /// It is done. Answers whether anything is another than before.
    pub fn settle(&mut self) -> bool {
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

    pub fn back(&mut self) -> bool {
        self.drop_it();
        let Some(before) = self.past.pop() else { return false };
        self.ahead.push(std::mem::replace(&mut self.now, before));
        true
    }

    pub fn again(&mut self) -> bool {
        self.drop_it();
        let Some(after) = self.ahead.pop() else { return false };
        self.past.push(std::mem::replace(&mut self.now, after));
        true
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
}
