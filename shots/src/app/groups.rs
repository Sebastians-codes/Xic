//! What is done with groups, and with the list all layers stand in: which of them one sees there, and how
//! one of them comes to lie elsewhere.

use super::Shots;
use crate::history::Doc;
use crate::layers::{Kind, Layer};
use crate::mix::Blend;

impl Shots {
    /// The layers as they stand in the list, the highest first. Those of a group that is shut are not there.
    pub fn rows(&self) -> Vec<usize> {
        let layers = &self.history.now.layers;
        let is_there = |nth: &usize| layers[*nth].within.is_none_or(|id| !self.is_shut(id));
        (0..layers.len()).rev().filter(is_there).collect()
    }

    /// The number a layer is known by. None has the one of a layer that is not there.
    pub fn id(&self, nth: usize) -> u32 {
        self.history.now.layers.get(nth).map_or(u32::MAX, |layer| layer.id)
    }

    /// Whether one does not see what is in a group. One in the hand is a row like any other.
    pub fn is_shut(&self, id: u32) -> bool {
        self.shut.contains(&id) || self.carried == Some(id)
    }

    /// Shows what is in a group, or no more than that it is there.
    pub fn fold(&mut self, nth: usize) {
        let now = &self.history.now;
        let Some(layer) = now.layers.get(nth).filter(|layer| layer.is_group()) else { return };
        let (id, before) = (layer.id, self.shut.len());
        self.shut.retain(|shut| *shut != id);
        if self.shut.len() == before {
            let is_inside = self.chosen.is_some_and(|chosen| now.group_of(chosen) == Some(nth));
            self.shut.push(id);
            if is_inside {
                // what one works on is to be seen
                self.choose(nth, false);
            }
        }
    }

    /// What is meant by a layer that is taken on the picture: the group it is in, as that goes together,
    /// unless one works on something in there already.
    pub fn meant(&self, nth: usize) -> usize {
        let now = &self.history.now;
        let Some(group) = now.group_of(nth) else { return nth };
        let is_inside = self.chosen.is_some_and(|chosen| now.group_of(chosen) == Some(group));
        if is_inside && !self.is_shut(now.layers[group].id) { nth } else { group }
    }

    /// The numbers of the layers that are marked: the chosen one, and those that were marked beside it.
    pub fn marked(&self) -> Vec<u32> {
        let now = &self.history.now;
        let Some(chosen) = self.chosen.and_then(|nth| now.layers.get(nth)) else {
            return Vec::new();
        };
        // those that were marked beside another one are not any more
        let with = self.with.iter().filter(|_| self.with_which == chosen.id);
        let with = with.filter(|id| **id != chosen.id && now.nth(**id).is_some());
        with.copied().chain([chosen.id]).collect()
    }

    /// Marks one more layer, or all from the chosen one to it. One that is marked already is not any more.
    pub fn mark_with(&mut self, nth: usize, all: bool) {
        let (Some(layer), from) = (self.history.now.layers.get(nth), self.active()) else { return };
        let id = layer.id;
        self.chosen = Some(from);
        let mut with = self.marked();
        with.retain(|of| *of != self.layer().id);
        let rows = self.rows();
        let at = |nth: usize| rows.iter().position(|row| *row == nth);
        match (at(from), at(nth)) {
            (Some(a), Some(b)) if all => {
                let layers = &self.history.now.layers;
                with = rows[a.min(b)..=a.max(b)].iter().map(|row| layers[*row].id).collect();
            }
            _ if with.contains(&id) => with.retain(|of| *of != id),
            _ => with.push(id),
        }
        (self.with, self.with_which, self.on_mask) = (with, self.layer().id, false);
    }

    /// Why what is marked can't be a group, if it can't.
    pub fn no_group(&self) -> Option<&'static str> {
        let (now, marked) = (&self.history.now, self.marked());
        let layers: Vec<&Layer> =
            now.layers.iter().filter(|layer| marked.contains(&layer.id)).collect();
        let (groups, rest): (Vec<&Layer>, Vec<&Layer>) =
            layers.into_iter().partition(|layer| layer.is_group());
        let is_in = |id: Option<u32>| rest.iter().all(|layer| layer.within == id);
        match (&groups[..], &rest[..]) {
            ([], []) => Some("Choose a layer first. Shift and a click choose more of them"),
            ([], [one, ..]) if one.within.is_some() && is_in(one.within) => {
                Some("That is in a group already: Ctrl+Shift+G takes a layer out of it")
            }
            ([_], []) | ([_, _, ..], _) => Some("A group can't lie in another one"),
            ([group], _) if is_in(Some(group.id)) => Some("That is in this group already"),
            _ => None,
        }
    }

    /// Has what is marked be one group, or go into the group that is among it.
    pub fn group(&mut self) {
        if let Some(why) = self.no_group() {
            return self.tell(why);
        }
        let (marked, mut at) = (self.marked(), None);
        self.history.step(|doc| at = doc.group(&marked));
        if let Some(nth) = at {
            self.choose(nth, false);
        }
    }

    /// Takes a layer out of its group, or has a group be none any more.
    pub fn ungroup(&mut self) {
        let (now, nth) = (&self.history.now, self.active());
        let is_group = now.layers[nth].is_group();
        if !is_group && now.group_of(nth).is_none() {
            return self.tell("This layer is in no group");
        }
        if now.layers.len() == 1 {
            return self.tell("It is all there is: there has to be something");
        }
        let is_empty = is_group && now.parts(nth).len() == 1;
        let mut at = 0;
        self.history.step(|doc| at = doc.ungroup(nth));
        match is_empty {
            true => (self.chosen, self.on_mask) = (None, false),
            false => self.choose(at, false),
        }
    }

    /// Has what is in the chosen group lie over each other first, so that it changes nothing below that, or
    /// no more.
    pub fn part(&mut self) {
        if self.layer().blend != Blend::Normal {
            return self.tell("A group that lies over the rest in another way is by itself anyway");
        }
        self.alter(|layer| {
            if let Kind::Group(is_apart) = &mut layer.kind {
                *is_apart = !*is_apart;
            }
        });
    }

    /// One further up or down, into a group and out of it.
    pub fn order(&mut self, up: bool) {
        let nth = self.active();
        let Some((to, within)) = self.history.now.step(nth, up, |id| self.is_shut(id)) else {
            return;
        };
        let mut at = nth;
        self.history.step(|doc| at = doc.shift(nth, to, within));
        self.chosen = Some(at);
    }

    /// Has the chosen layer, which is in the hand, lie where another one is. Answers whether anything is
    /// elsewhere in the list now.
    pub fn carry_over(&mut self, to: usize) -> bool {
        let (nth, now) = (self.active(), &self.history.now);
        let id = now.layers[nth].id;
        if now.layers[nth].is_group() && now.parts(nth).len() > 1 && !self.is_shut(id) {
            self.carried = Some(id);
            if to < nth {
                // what is below it has come up to where it was
                return true;
            }
        }
        self.history.begin();
        let shut = [self.shut.clone(), self.carried.into_iter().collect()].concat();
        let does = |doc: &mut Doc| doc.carry_over(nth, to, |id| shut.contains(&id));
        let at = does(&mut self.history.now);
        self.chosen = Some(at);
        at != nth
    }

    /// The layer is let go of.
    pub fn put_down(&mut self) {
        self.carried = None;
        self.history.settle();
    }

    /// A group once more, with all that is in it.
    pub fn double_group(&mut self, nth: usize) {
        let now = &self.history.now;
        let (parts, group) = (now.parts(nth), now.layers[nth].clone());
        let own = parts.filter(|own| *own != nth);
        let own: Vec<Layer> =
            own.filter_map(|own| self.copied(own, now.layers[own].mask.clone())).collect();
        let mut at = 0;
        self.history.step(|doc| {
            at = doc.insert(Layer { name: Some(group.name()), ..group }, (nth + 1, None));
            let id = doc.layers[at].id;
            for layer in own {
                at = doc.insert(layer, (at, Some(id))) + 1;
            }
        });
        self.choose(at, false);
    }
}
