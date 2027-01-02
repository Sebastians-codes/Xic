//! The line one bends: its places taken with the mouse or moved by keys, and how much there is of each
//! light below it.

use std::sync::Arc;

use qxtui::core::Ui;

use super::{Msg, Shots, Tool};
use crate::curve::{Counts, Curves, OF, counted};
use crate::history::Doc;
use crate::layers::Kind;
use crate::scene::small;
use crate::view::At;

/// How many steps of light are told apart where they are seen.
pub const FINE: usize = 64;
/// The picture from whose pixels they are counted is no longer than that.
const FROM: f32 = 480.0;
/// Each of its keys moves a place by one of so many.
const STEP: f32 = 1.0 / 255.0;

/// How much there is of each light in what lies below the line, for all and for each colour.
#[derive(Default)]
pub struct Below {
    of: Option<Doc>,
    is_busy: bool,
    pub seen: Option<[[f32; FINE]; 4]>,
}

/// What of a line is worked on.
#[derive(Default)]
pub struct Bend {
    /// Which one, and which of its places.
    pub line: usize,
    pub place: usize,
    /// The lines as they were when the hand took hold of that place.
    from: Option<Curves>,
}

impl Bend {
    pub fn is_held(&self) -> bool {
        self.from.is_some()
    }
}

/// As it is seen: of the most there is 1, and what there is little of is not lost beside it.
fn seen(many: &Counts) -> [[f32; FINE]; 4] {
    let wide = 256 / FINE;
    let each = many.map(|many| -> [f32; FINE] {
        std::array::from_fn(|nth| many[nth * wide..][..wide].iter().sum::<u32>() as f32)
    });
    let all = std::array::from_fn(|nth| each.iter().map(|of| of[nth]).sum::<f32>());
    [all, each[0], each[1], each[2]].map(|of| {
        let mut sorted = of;
        sorted.sort_by(f32::total_cmp);
        // a page of white has nearly all of its light in one step: that is not the measure
        let most = sorted[FINE - 3].max(1.0);
        of.map(|much| (much / most).min(1.0).powf(0.6))
    })
}

impl Shots {
    /// The layer of lines that is chosen.
    fn curved(&self) -> Option<usize> {
        let nth = self.chosen?;
        matches!(self.history.now.layers.get(nth)?.kind, Kind::Curves(_)).then_some(nth)
    }

    /// The highest of them, for whoever goes on with what was begun.
    pub fn last_curved(&self) -> Option<usize> {
        let layers = &self.history.now.layers;
        self.curved()
            .or_else(|| layers.iter().rposition(|layer| matches!(layer.kind, Kind::Curves(_))))
    }

    pub fn curves(&self) -> Curves {
        match self.curved().map(|nth| &self.history.now.layers[nth].kind) {
            Some(Kind::Curves(curves)) => curves.clone(),
            _ => Curves::default(),
        }
    }

    /// The place that is chosen, or the one next to where it was.
    pub fn place_of(&self, curves: &Curves) -> usize {
        self.bend.place.min(curves.of[self.bend.line].len() - 1)
    }

    /// From which light to which the chosen place leads.
    pub fn says_place(&self) -> String {
        let curves = self.curves();
        let [x, y] = curves.of[self.bend.line][self.place_of(&curves)].map(|v| (v * 255.0).round());
        format!("{x} → {y}")
    }

    /// Chooses which line it is that one bends.
    pub fn line(&mut self, nth: usize) {
        (self.bend.line, self.bend.place) = (nth.min(OF.len() - 1), 0);
    }

    fn set_curves(&mut self, curves: Curves) {
        if let Some(nth) = self.curved() {
            self.history.now.layers[nth].kind = Kind::Curves(curves);
        }
    }

    /// Takes hold of the line at a place. One that is `near` enough to one it goes through is that.
    pub fn take_curve(&mut self, at: At, near: At) {
        self.history.begin();
        if self.curved().is_none() {
            let nth = self.history.now.push(Kind::Curves(Curves::default()), self.chosen);
            (self.chosen, self.on_mask) = (Some(nth), false);
        }
        let mut curves = self.curves();
        let line = self.bend.line;
        let off = |place: &At| {
            let [x, y] = [0, 1].map(|side| (place[side] - at[side]) / near[side]);
            x.hypot(y)
        };
        let nearest = curves.of[line].iter().map(off).enumerate();
        let nearest = nearest.min_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, off)| *off <= 1.0);
        let place = nearest.map(|(nth, _)| nth).or_else(|| curves.add(line, at));
        let Some(place) = place else {
            self.said = Some(("There are as many places as one line can have".into(), true));
            return self.history.drop_it();
        };
        self.bend.place = place;
        self.bend.from = Some(curves.clone());
        self.set_curves(curves);
    }

    /// Moves what it has hold of. Far `off` the line that place is none of it.
    pub fn bend_to(&mut self, at: At, off: bool) {
        let Some(mut curves) = self.bend.from.clone() else { return };
        let (line, place) = (self.bend.line, self.bend.place);
        if !(off && curves.remove(line, place)) {
            curves.put(line, place, at);
        }
        self.set_curves(curves);
    }

    /// Lets go of it. Answers whether it had hold of anything.
    pub fn let_line_go(&mut self) -> bool {
        let Some(from) = self.bend.from.take() else { return false };
        let line = self.bend.line;
        if self.curves().of[line].len() < from.of[line].len() {
            self.bend.place = self.bend.place.saturating_sub(1);
        }
        self.history.settle();
        true
    }

    /// Takes a place out of the line, or answers that there is none to take out.
    pub fn unbend(&mut self, place: usize) -> bool {
        let mut curves = self.curves();
        if !curves.remove(self.bend.line, place) {
            return false;
        }
        self.bend.place = place - 1;
        self.history.begin();
        self.set_curves(curves);
        self.history.settle()
    }

    /// The place at a place, if there is one so `near`.
    pub fn place_at(&self, at: At, near: At) -> Option<usize> {
        let is_at = |place: &At| {
            let [x, y] = [0, 1].map(|side| (place[side] - at[side]) / near[side]);
            x.hypot(y) <= 1.0
        };
        self.curves().of[self.bend.line].iter().position(is_at)
    }

    /// The next place of the line, or the one before.
    pub fn step_place(&mut self, by: isize) {
        let curves = self.curves();
        let most = curves.of[self.bend.line].len() - 1;
        self.bend.place = self.place_of(&curves).saturating_add_signed(by).min(most);
    }

    /// Moves the chosen place by so many steps of light.
    pub fn nudge_line(&mut self, by: [i8; 2], much: i16) {
        let (mut curves, line) = (self.curves(), self.bend.line);
        let place = self.place_of(&curves);
        let was = curves.of[line][place];
        let by = by.map(|by| f32::from(by) * f32::from(much) * STEP);
        curves.put(line, place, [was[0] + by[0], was[1] - by[1]]);
        let (mut nth, over) = (self.curved(), self.chosen);
        let id = nth.map_or(self.history.now.next, |_| self.layer().id);
        // where there is none it comes with the first of these
        self.history.step_on(43 + 64 * id, |_, doc| {
            let kind = Kind::Curves(curves);
            match nth {
                Some(nth) => doc.layers[nth].kind = kind,
                None => nth = Some(doc.push(kind, over)),
            }
        });
        self.chosen = nth;
    }

    /// Has the line be straight again, or all of them where it is that of all colours.
    pub fn straighten(&mut self) {
        let mut curves = self.curves();
        match self.bend.line {
            0 => curves = Curves::default(),
            line => curves.of[line] = Curves::default().of[line].clone(),
        }
        self.bend.place = 0;
        self.history.begin();
        self.set_curves(curves);
        self.history.settle();
    }

    /// The picture with no more layers than those the line changes, or will: those below the one it is in,
    /// or up to the chosen one.
    fn lies_over(&self) -> Doc {
        let now = &self.history.now;
        let (end, group) = match self.curved() {
            Some(nth) => (nth, now.layers[nth].within),
            None => now.over(self.chosen),
        };
        let layers = now.below(end).split_off(now.reached(group));
        Doc { layers, pick: None, stand: None, next: 0, ..now.clone() }
    }

    /// Has it go from black to white, all together or `each` colour by itself, once that is counted.
    pub fn stretch(&mut self, ui: &mut Ui<Self>, each: bool) {
        let Ok(base) = &self.base else { return };
        let (base, fonts, of) = (Arc::clone(base), self.fonts.clone(), self.lies_over());
        let doc = Box::new(self.history.now.clone());
        ui.spawn(move |_| {
            let many = counted(&small(&base, &of, fonts.as_deref(), FROM));
            Msg::Stretched(doc, Box::new(many), each)
        });
    }

    pub fn has_counted(&mut self, doc: &Doc, many: &Counts, each: bool) {
        if self.history.now != *doc {
            return;
        }
        let curves = self.curves().stretched(many, each);
        if curves == self.curves() {
            self.said = Some(("It goes from black to white already".into(), false));
            return;
        }
        match self.curved() {
            Some(nth) => _ = self.history.step(|doc| doc.layers[nth].kind = Kind::Curves(curves)),
            None => self.add(Kind::Curves(curves)),
        }
        self.bend.place = 0;
    }

    /// Has it be known how much there is of each light below the line, as soon as nothing moves.
    pub fn want_below(&mut self, ui: &mut Ui<Self>) {
        if self.below.is_busy || self.has_hand() {
            return;
        }
        let doc = self.lies_over();
        if self.below.of.as_ref() == Some(&doc) {
            return;
        }
        let Ok(base) = &self.base else { return };
        let (base, fonts) = (Arc::clone(base), self.fonts.clone());
        self.below.of = Some(doc.clone());
        self.below.is_busy = true;
        ui.spawn(move |_| {
            Msg::Below(Box::new(counted(&small(&base, &doc, fonts.as_deref(), FROM))))
        });
    }

    pub fn has_below(&mut self, many: &Counts) {
        self.below.is_busy = false;
        self.below.seen = Some(seen(many));
    }

    /// What is taken up with the tool is the line there is, if there is one.
    pub fn take_line(&mut self) {
        if self.tool == Tool::Curves {
            self.chosen = self.last_curved();
            self.bend.place = 0;
        }
    }
}
