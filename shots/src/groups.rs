//! Layers that go together. A group is a layer of its own, and right below it are those that are in it:
//! what it has of its own, as its mask, counts for all of them. None lies in another. Pure.

use std::ops::Range;

use crate::history::Doc;
use crate::layers::{Kind, Layer};
use crate::marks::{Mark, What};
use crate::mask::Map;
use crate::mix::Blend;
use crate::view::{Area, At, around_all};

impl Layer {
    pub fn is_group(&self) -> bool {
        matches!(self.kind, Kind::Group(_))
    }

    /// A group of which nothing is seen but what is in it: that lies as if there were none.
    pub fn is_bond(&self) -> bool {
        self.kind == Kind::Group(false) && self.is_plain()
    }

    /// A group whose layers lie over each other first and then, as one, over what is below. What changes
    /// all below it changes nothing else there.
    pub fn is_apart(&self) -> bool {
        self.kind == Kind::Group(true) || self.is_group() && self.blend != Blend::Normal
    }

    /// Goes along with what is moved, or made so many times as large and turned around a place.
    fn reshape(&mut self, map: &Map, (around, grows): (At, f32)) {
        match &mut self.kind {
            // the picture itself lies where it does, and so does what is seen of it
            Kind::Photo => {}
            // what is drawn is as wide as it looks then
            Kind::Mark(mark) if grows != 1.0 => {
                mark.grow(around, grows);
                self.carry_mask(map);
            }
            _ => self.carry(map),
        }
    }

    /// Whether it can be turned by so much as one likes.
    fn turns(&self) -> bool {
        match &self.kind {
            Kind::Mark(Mark { what, .. }) => {
                matches!(what, What::Arrow(_) | What::Line(_) | What::Pen { .. })
            }
            _ => true,
        }
    }
}

impl Doc {
    /// Where the group is that a layer is in.
    pub fn group_of(&self, nth: usize) -> Option<usize> {
        let id = self.layers.get(nth)?.within?;
        let by = self.layers[nth + 1..].iter().position(|layer| layer.id == id)?;
        Some(nth + 1 + by)
    }

    /// All that goes where a layer goes: itself, and below it what is in it.
    pub fn parts(&self, nth: usize) -> Range<usize> {
        let Some(id) = self.layers.get(nth).map(|layer| layer.id) else { return nth..nth };
        let below = self.layers[..nth].iter().rev();
        nth - below.take_while(|layer| layer.within == Some(id)).count()..nth + 1
    }

    /// The same of the group it is in, if it is in one.
    pub fn whole(&self, nth: usize) -> Range<usize> {
        self.parts(self.group_of(nth).unwrap_or(nth))
    }

    /// Whether it is to be seen: a group that is hidden hides all that is in it.
    pub fn is_seen(&self, nth: usize) -> bool {
        self.layers.get(nth).is_some_and(|layer| layer.is_seen)
            && self.group_of(nth).is_none_or(|group| self.layers[group].is_seen)
    }

    /// Whether a layer is laid down by itself, where those are that `has` says. What is in a group is
    /// laid down by that, unless it is no more than a bond.
    pub fn is_laid(&self, nth: usize, has: impl Fn(usize) -> bool) -> bool {
        match self.layers[nth].is_group() {
            true => !self.layers[nth].is_bond(),
            false => self.group_of(nth).is_none_or(|of| !has(of) || self.layers[of].is_bond()),
        }
    }

    /// The layers below one, each to be seen or not as it is there.
    pub fn below(&self, nth: usize) -> Vec<Layer> {
        let of = |nth: usize| Layer { is_seen: self.is_seen(nth), ..self.layers[nth].clone() };
        (0..nth.min(self.layers.len())).map(of).collect()
    }

    /// Where something new goes that is to lie over a layer, or over all, and in which group: what lies
    /// over a group is the highest in it.
    pub fn over(&self, over: Option<usize>) -> (usize, Option<u32>) {
        match over.and_then(|nth| Some((nth, self.layers.get(nth)?))) {
            Some((nth, layer)) if layer.is_group() => (nth, Some(layer.id)),
            Some((nth, layer)) => (nth + 1, layer.within),
            None => (self.layers.len(), None),
        }
    }

    /// The first of the layers that are changed by something in that group: in one that lies apart it is
    /// the lowest in it.
    pub fn reached(&self, group: Option<u32>) -> usize {
        let of = group.and_then(|id| self.nth(id)).filter(|nth| self.layers[*nth].is_apart());
        of.map_or(0, |nth| self.parts(nth).start)
    }

    /// Has a layer, with all that is in it, lie right below the one that is at `to` now, and in a group or
    /// in none. Answers where it is then.
    pub fn shift(&mut self, nth: usize, to: usize, within: Option<u32>) -> usize {
        let parts = self.parts(nth);
        let many = parts.len();
        let to = if to >= parts.end { to - many } else { to.min(parts.start) };
        let mut of: Vec<Layer> = self.layers.drain(parts).collect();
        if let [layer] = &mut of[..]
            && !layer.is_group()
        {
            layer.within = within;
        }
        self.layers.splice(to..to, of);
        to + many - 1
    }

    /// Where one step up or down leads, as [`Doc::shift`] takes it. Of a group that `is_shut` one does not
    /// see what is in it, and steps over all of it.
    pub fn step(
        &self,
        nth: usize,
        up: bool,
        is_shut: impl Fn(u32) -> bool,
    ) -> Option<(usize, Option<u32>)> {
        let own = self.parts(nth);
        let layer = self.layers.get(nth)?;
        if let Some(group) = self.group_of(nth) {
            let first = self.parts(group).start;
            return Some(match up {
                true if nth + 1 == group => (group + 1, None),
                true => (nth + 2, layer.within),
                false if nth == first => (nth, None),
                false => (nth - 1, layer.within),
            });
        }
        let beside = if up { own.end } else { own.start.checked_sub(1)? };
        let beside = self.whole(beside);
        // the group is the last of what is in it
        let other = self.layers.get(beside.end.checked_sub(1)?).filter(|_| !beside.is_empty())?;
        if other.is_group() && !layer.is_group() && !is_shut(other.id) {
            return Some((if up { own.end } else { beside.end - 1 }, Some(other.id)));
        }
        Some((if up { beside.end } else { beside.start }, None))
    }

    /// Has a layer that is in the hand lie where another one is. A group is one row as long as it is
    /// carried, and goes past another one as soon as it is past all of its rows, so that none jumps back
    /// and forth below the hand. Answers where it is then.
    pub fn carry_over(&mut self, nth: usize, to: usize, is_shut: impl Fn(u32) -> bool) -> usize {
        if to >= self.layers.len() || self.parts(nth).contains(&to) {
            return nth;
        }
        let (up, whole, on) = (to > nth, self.whole(to), &self.layers[to]);
        let is_shut = on.is_group() && is_shut(on.id);
        let (to, within) = match () {
            () if self.layers[nth].is_group() => {
                let is_past = if up { to + 1 == whole.end } else { to == whole.start || is_shut };
                (if up == is_past { whole.end } else { whole.start }, None)
            }
            () if up && on.is_group() => (to + 1, None),
            () if up => (to + 1, on.within),
            () if is_shut => (whole.start, None),
            () if on.is_group() => (to, Some(on.id)),
            () => (to, on.within),
        };
        self.shift(nth, to, within)
    }

    /// Has some layers be a group, where the highest of them is, or go into the one that is among them.
    /// Answers where that is.
    pub fn group(&mut self, ids: &[u32]) -> Option<usize> {
        let is_in = |layer: &&Layer| ids.contains(&layer.id);
        let id = match self.layers.iter().filter(is_in).find(|layer| layer.is_group()) {
            Some(group) => group.id,
            None => {
                let highest = self.layers.iter().rposition(|layer| ids.contains(&layer.id))?;
                let end = self.whole(highest).end;
                self.layers.insert(end, Layer::new(self.next, Kind::Group(false)));
                self.next += 1;
                self.next - 1
            }
        };
        // the lowest first and each right below the group, so that they lie as they lay
        let some = self.layers.iter().filter(is_in);
        let some = some.filter(|layer| !layer.is_group() && layer.within != Some(id));
        for one in some.map(|layer| layer.id).collect::<Vec<u32>>() {
            self.shift(self.nth(one)?, self.nth(id)?, Some(id));
        }
        self.nth(id)
    }

    /// Has a group be none any more, or takes a layer out of the one it is in. Answers where it, or the
    /// highest of those that were in it, is then.
    pub fn ungroup(&mut self, nth: usize) -> usize {
        if let Some(group) = self.group_of(nth) {
            return self.shift(nth, group + 1, None);
        }
        let parts = self.parts(nth);
        let is_seen = self.layers[nth].is_seen;
        for layer in &mut self.layers[parts.start..nth] {
            layer.within = None;
            // what nobody saw is not there all at once
            layer.is_seen &= is_seen;
        }
        self.layers.remove(nth);
        nth.saturating_sub(1)
    }

    /// Lets go of groups that are no more.
    pub fn tidy(&mut self) {
        let ids: Vec<u32> =
            self.layers.iter().filter(|layer| layer.is_group()).map(|layer| layer.id).collect();
        for layer in &mut self.layers {
            layer.within = layer.within.filter(|id| ids.contains(id));
        }
    }

    /// Whether each layer that is in a group is where it belongs: right below it, with the others.
    pub fn has_sound_groups(&self) -> bool {
        (0..self.layers.len()).all(|nth| {
            let layer = &self.layers[nth];
            let is_in =
                |group: usize| self.layers[group].is_group() && self.parts(group).contains(&nth);
            layer.within.is_none() || !layer.is_group() && self.group_of(nth).is_some_and(is_in)
        })
    }

    /// Whether it can be moved, or something that is in it.
    pub fn is_free(&self, nth: usize) -> bool {
        self.parts(nth).any(|nth| self.layers[nth].is_free())
    }

    /// Whether all that is in it can be turned.
    pub fn turns(&self, nth: usize) -> bool {
        self.parts(nth).all(|nth| self.layers[nth].turns())
    }

    /// The area a layer lies in, or all that is seen in a group.
    pub fn area(&self, nth: usize) -> Option<Area> {
        let of = |is_in: &dyn Fn(usize) -> bool| {
            around_all(
                self.parts(nth).filter(|nth| is_in(*nth)).filter_map(|nth| self.layers[nth].area()),
            )
        };
        of(&|nth| self.layers[nth].is_seen).or_else(|| of(&|_| true))
    }

    /// Goes some pixels with a layer and all that is in it.
    pub fn go(&mut self, nth: usize, by: At) {
        let map = Map::shift(by);
        for nth in self.parts(nth) {
            match &mut self.layers[nth].kind {
                Kind::Mark(mark) => {
                    mark.shift(by);
                    self.layers[nth].carry_mask(&map);
                }
                _ => self.layers[nth].reshape(&map, ([0.0; 2], 1.0)),
            }
        }
    }

    /// Has a layer and all that is in it be so many times as large, and turned to the right, both around a
    /// place. A mark by itself keeps the width of its lines.
    pub fn reshape(&mut self, nth: usize, around: At, turn: f32, grows: f32) {
        let map = Map::around(around, turn, grows);
        let times = if self.layers[nth].is_group() { grows } else { 1.0 };
        for nth in self.parts(nth) {
            self.layers[nth].reshape(&map, (around, times));
        }
    }

    /// Has it be as in a mirror, and all that is in it.
    pub fn mirror(&mut self, nth: usize, map: &Map) {
        for nth in self.parts(nth) {
            self.layers[nth].reshape(map, ([0.0; 2], 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use qxtui::Size;

    use super::*;
    use crate::base::tests::striped;
    use crate::filter::Filter;
    use crate::layers::Fill;
    use crate::mask::{Held, Mask, Piece};
    use crate::painter::tests::shown;
    use crate::painter::{Ground, Shown};
    use crate::tune::{Knob, Tune};

    /// The same numbers each time, as if thrown.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, many: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 20) as usize % many
        }
    }

    fn mark(what: What, nth: usize) -> Kind {
        let color = [40 * nth as u8, 200, 90];
        Kind::Mark(Mark { what, color, wide: 4.0, is_other: true })
    }

    /// Something of most kinds there are, and two groups.
    fn full() -> Doc {
        let mut doc = Doc::default();
        for nth in 0..7 {
            let at = nth as f32 * 6.0;
            let area = [[at, at], [at + 24.0, at + 18.0]];
            doc.push(
                match nth {
                    0 | 3 => mark(What::Box(area), nth),
                    1 => Kind::Light(Tune::default().with(Knob::Exposure, 40)),
                    2 => Kind::Fill(Fill::Fade(area, [[250, 20, 30], [0; 3]], true)),
                    4 => Kind::Filter(Filter::Blur, Filter::Blur.rest()),
                    5 => mark(What::Spot(area), nth),
                    _ => mark(What::Blur(area), nth),
                },
                None,
            );
        }
        doc.group(&[2, 3]);
        doc.group(&[5, 6]);
        assert!(doc.has_sound_groups());
        doc
    }

    /// Does something to it that can be done to layers and to groups.
    fn change(doc: &mut Doc, dice: &mut Dice) {
        let many = doc.layers.len();
        let (nth, to) = (dice.below(many), dice.below(many));
        match dice.below(9) {
            0 => doc.layers[nth].is_seen ^= true,
            1 if !doc.layers[nth].hides() => doc.layers[nth].much = [100, 100, 50][dice.below(3)],
            2 if !doc.layers[nth].hides() => {
                let of = [Blend::Normal, Blend::Normal, Blend::Multiply];
                doc.layers[nth].blend = of[dice.below(3)];
            }
            3 => {
                if let Kind::Group(is_apart) = &mut doc.layers[nth].kind {
                    *is_apart = !*is_apart;
                }
            }
            4 if !doc.layers[nth].hides() => {
                let half = Mask::of(Piece::Box([[0.0; 2], [20.0, 60.0]], true));
                doc.layers[nth].mask = (dice.below(2) == 0).then(|| Held::new(half));
            }
            5 => _ = doc.carry_over(nth, to, |_| false),
            6 => {
                let step = doc.step(nth, dice.below(2) == 0, |id| id.is_multiple_of(2));
                if let Some((to, within)) = step {
                    doc.shift(nth, to, within);
                }
            }
            7 if doc.layers[nth].is_group() || doc.group_of(nth).is_some() => {
                doc.ungroup(nth);
            }
            8 => {
                let ids = [nth, to].map(|nth| doc.layers[nth].id);
                let is_free = |nth: &usize| !doc.layers[*nth].is_group();
                if [nth, to].iter().all(is_free) {
                    doc.group(&ids);
                }
            }
            _ => doc.go(nth, [3.0, 1.0]),
        }
    }

    #[test]
    fn layers_hang_together_whatever_is_done_with_them() {
        for seed in 1..60 {
            let (mut doc, mut dice) = (full(), Dice(seed * 0x9e37_79b9));
            for _ in 0..80 {
                let (before, many) = (doc.clone(), doc.layers.len());
                change(&mut doc, &mut dice);
                assert!(doc.has_sound_groups(), "{before:?}\n{doc:?}");
                // nothing is lost: only groups come and go
                let some = |doc: &Doc| {
                    let mut ids: Vec<u32> = doc
                        .layers
                        .iter()
                        .filter(|layer| !layer.is_group())
                        .map(|layer| layer.id)
                        .collect();
                    ids.sort_unstable();
                    ids
                };
                assert!(some(&before) == some(&doc) && doc.layers.len().abs_diff(many) <= 1);
            }
        }
    }

    #[test]
    fn what_is_in_the_hand_lies_still_below_it() {
        for seed in 1..200 {
            let (mut doc, mut dice) = (full(), Dice(seed * 0x9e37_79b9));
            (0..12).for_each(|_| change(&mut doc, &mut dice));
            let nth = dice.below(doc.layers.len());
            let (id, is_group) = (doc.layers[nth].id, doc.layers[nth].is_group());
            // a group is one row as long as it is in the hand
            let shut = |of: u32| of.is_multiple_of(3) || of == id;
            let rows = |doc: &Doc| -> Vec<usize> {
                let is_there =
                    |nth: &usize| doc.layers[*nth].within.is_none_or(|within| !shut(within));
                (0..doc.layers.len()).rev().filter(is_there).collect()
            };
            if !rows(&doc).contains(&nth) {
                continue;
            }
            let row = dice.below(rows(&doc).len());
            let mut seen = Vec::new();
            for _ in 0..6 {
                let (nth, to) = (doc.nth(id).unwrap(), rows(&doc)[row]);
                doc.carry_over(nth, to, shut);
                seen.push(doc.layers.iter().map(|layer| layer.id).collect::<Vec<_>>());
            }
            assert_eq!(seen[2], seen[5], "it jumps back and forth: {seed}");
            let now = rows(&doc).iter().position(|nth| doc.layers[*nth].id == id).unwrap();
            assert!(is_group || now == row, "{seed}: it is at {now} and not at {row}");
        }
    }

    #[test]
    fn what_was_kept_of_the_last_picture_is_as_good_as_a_new_one() {
        let base = striped(64, 48);
        for seed in 1..40 {
            let (mut doc, mut dice) = (full(), Dice(seed * 0x9e37_79b9));
            let mut ground = Ground::default();
            for step in 0..40 {
                change(&mut doc, &mut dice);
                let shown =
                    Shown { doc: Arc::new(doc.clone()), room: Size::new(64, 48), ..shown(None) };
                let kept = ground.painted(&base, None, &shown).to_vec();
                let new = Ground::default().painted(&base, None, &shown).to_vec();
                assert!(kept == new, "{seed}, {step}: {doc:?}");
            }
        }
    }

    #[test]
    fn a_group_that_is_only_a_bond_changes_nothing() {
        let base = striped(64, 48);
        let mut doc = full();
        let seen = |doc: &Doc| crate::scene::finished(&base, doc, None).of;
        let bound = seen(&doc);
        for id in [8, 9] {
            let nth = doc.nth(id).unwrap();
            doc.ungroup(nth);
        }
        assert!(!doc.layers.iter().any(Layer::is_group) && seen(&doc) == bound);
    }
}
