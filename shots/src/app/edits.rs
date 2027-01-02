//! What is done with layers, with their masks, and with what is chosen of the picture.

use std::path::PathBuf;
use std::sync::Arc;

use qxtui::core::Ui;

use super::dial::{Bristle, Dial};
use super::tools::Tool;
use super::{BESIDE, Msg, OWN, Shots};
use crate::base::Base;
use crate::filter::Filter;
use crate::history::Doc;
use crate::layers::{Fill, Kind, Layer, Placed, fitting};
use crate::marks::What;
use crate::mask::{Held, Map, Mask, Piece};
use crate::mix::Blend;
use crate::open;
use crate::pixels::{Pixels, Rgb};
use crate::scene::merged;
use crate::tune::Tune;
use crate::view::{At, sides};

/// What can lie over the picture without being drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum New {
    Paint,
    Light,
    Colour,
    Filter(Filter),
}

/// What came of layers that were merged: their picture and where its middle is.
pub type Merged = (Box<Doc>, Vec<usize>, Option<(Arc<Base>, At)>);

/// Hue, fullness and lightness: turns of 360 and parts of 100.
pub fn told([r, g, b]: Rgb) -> [i16; 3] {
    let of = [r, g, b].map(|part| f32::from(part) / 255.0);
    let (most, least) = (of[0].max(of[1]).max(of[2]), of[0].min(of[1]).min(of[2]));
    let (light, apart) = ((most + least) / 2.0, most - least);
    if apart < 0.001 {
        return [0, 0, (light * 100.0).round() as i16];
    }
    let full = apart / (1.0 - (2.0 * light - 1.0).abs());
    let turn = match () {
        () if most == of[0] => ((of[1] - of[2]) / apart).rem_euclid(6.0),
        () if most == of[1] => (of[2] - of[0]) / apart + 2.0,
        () => (of[0] - of[1]) / apart + 4.0,
    };
    [
        (turn * 60.0).round() as i16 % 360,
        (full * 100.0).round() as i16,
        (light * 100.0).round() as i16,
    ]
}

pub fn mixed([turn, full, light]: [i16; 3]) -> Rgb {
    let (full, light) = (f32::from(full) / 100.0, f32::from(light) / 100.0);
    let reach = full * light.min(1.0 - light);
    [0.0, 8.0, 4.0].map(|by| {
        let at = (by + f32::from(turn) / 30.0) % 12.0;
        let part = light - reach * (at - 3.0).min(9.0 - at).clamp(-1.0, 1.0);
        (part * 255.0 + 0.5) as u8
    })
}

impl Shots {
    /// The layer that is worked on: the chosen one, or else the picture.
    pub fn active(&self) -> usize {
        let now = &self.history.now;
        self.chosen.or_else(|| now.lit(None)).unwrap_or(0).min(now.layers.len() - 1)
    }

    pub fn layer(&self) -> &Layer {
        &self.history.now.layers[self.active()]
    }

    fn tell(&mut self, says: &str) {
        self.said = Some((says.into(), true));
    }

    /// Chooses one of the layers, and takes the tool that is for it.
    pub fn choose(&mut self, nth: usize, on_mask: bool) {
        let Some(layer) = self.history.now.layers.get(nth) else { return };
        let on_mask = on_mask && layer.mask.is_some();
        let tool = match &layer.kind {
            _ if on_mask && (self.tool.paints() || self.tool == Tool::Fade) => self.tool,
            _ if on_mask => Tool::Brush,
            Kind::Light(_) => Tool::Light,
            Kind::Filter(..) => Tool::Filter,
            Kind::Paint(_) if self.tool.paints() => self.tool,
            Kind::Paint(_) if self.tool != Tool::Move => Tool::Brush,
            Kind::Photo if !self.tool.draws() && self.tool != Tool::Filter => self.tool,
            _ => Tool::Move,
        };
        self.take(tool);
        (self.chosen, self.on_mask) = (Some(nth), on_mask);
    }

    /// Lays something over the chosen layer, or over all.
    pub fn add(&mut self, kind: Kind) {
        let over = self.chosen;
        let mut nth = 0;
        self.history.step(|doc| nth = doc.push(kind, over));
        self.choose(nth, false);
    }

    /// Has there be a light that can be slid: where nothing has one, it is that of all.
    pub fn light_up(&mut self) {
        if self.history.now.lit(self.chosen).is_none() {
            self.add_new(New::Light);
        }
    }

    pub fn add_new(&mut self, new: New) {
        self.add(match new {
            New::Paint => Kind::Paint(Vec::new()),
            New::Light => Kind::Light(Tune::default()),
            New::Colour => Kind::Fill(Fill::Plain(self.ink())),
            New::Filter(filter) => Kind::Filter(filter, filter.rest()),
        });
    }

    /// Changes the chosen layer: a step of its own.
    pub fn alter(&mut self, does: impl FnOnce(&mut Layer)) {
        let nth = self.active();
        self.history.step(|doc| does(&mut doc.layers[nth]));
    }

    pub fn see(&mut self, nth: usize) {
        self.history.step(|doc| {
            if let Some(layer) = doc.layers.get_mut(nth) {
                layer.is_seen = !layer.is_seen;
            }
        });
    }

    pub fn over(&mut self, blend: Blend) {
        if self.layer().hides() {
            return self.tell("What hides something lies over it as it is");
        }
        self.alter(|layer| layer.blend = blend);
    }

    /// The same mask with something more done to it: one that is not there showed all.
    pub fn mask_with(&mut self, does: impl FnOnce(&Mask) -> Mask) -> bool {
        if self.layer().hides() {
            self.tell("What hides something has no mask, so that nothing of it shows");
            return false;
        }
        self.alter(|layer| {
            let was = layer.mask.take().map_or_else(|| Mask::plain(true), |mask| (*mask).clone());
            layer.mask = Some(Held::new(does(&was)));
        });
        true
    }

    /// Gives the layer a mask, of what is chosen if something is. One that it has is worked on, or is
    /// not any more.
    pub fn mask(&mut self) {
        let nth = self.active();
        if let Some(pick) = self.history.now.pick.clone() {
            if self.mask_with(|mask| mask.and(&pick)) {
                self.history.also(|doc| doc.pick = None);
                self.chosen = Some(nth);
            }
        } else if self.layer().mask.is_some() {
            self.choose(nth, !self.on_mask);
        } else if self.mask_with(Mask::clone) {
            self.choose(nth, true);
        }
    }

    /// Has the mask count or not, have it the other way round, or go.
    pub fn mask_is_on(&mut self) {
        if self.layer().mask.is_some() {
            self.mask_with(|mask| Mask { is_on: !mask.is_on, ..mask.clone() });
        }
    }

    pub fn mask_turned(&mut self) {
        if self.mask_with(|mask| mask.with(Piece::Turn)) {
            let nth = self.active();
            self.history.also(|doc| doc.layers[nth].be_whole());
        }
    }

    pub fn unmask(&mut self) {
        self.alter(|layer| {
            layer.mask = None;
            layer.be_whole();
        });
        self.on_mask = false;
    }

    /// What is chosen is that from now on.
    pub fn pick(&mut self, pick: Option<Mask>) {
        self.history.step(|doc| doc.pick = pick.map(Held::new));
    }

    pub fn pick_turned(&mut self) {
        let pick = self.history.now.pick.as_ref();
        self.pick(Some(pick.map_or_else(|| Mask::plain(true), |pick| pick.with(Piece::Turn))));
    }

    pub fn pick_mask(&mut self) {
        match self.layer().mask.clone() {
            Some(mask) => self.pick(Some((*mask).clone())),
            None => self.tell("This layer has no mask"),
        }
    }

    /// How soft the edge is of what is chosen, in pixels of the picture.
    pub fn edge_wide(&self) -> f32 {
        let [w, h] = self.all()[1];
        f32::from(self.edge) / 100.0 * w.max(h) * 0.06
    }

    pub fn soften(&mut self, much: i16) {
        self.edge = much;
        let far = self.edge_wide();
        let Some(pick) = self.history.now.pick.clone() else { return };
        let mut pick = (*pick).clone();
        if let Some(Piece::Soften(_)) = pick.of.last() {
            pick.of.pop();
        }
        if far > 0.0 {
            pick.of.push(Piece::Soften(far));
        }
        let kind = Dial::Edge.kind();
        self.history.step_on(kind, |_, doc| doc.pick = Some(Held::new(pick)));
    }

    /// Keeps what is chosen and no more around it than that takes.
    pub fn crop_to_pick(&mut self) {
        let all = self.all()[1];
        let Some(area) = self.history.now.pick.as_ref().and_then(|pick| pick.bounds(all)) else {
            return self.tell("Nothing is chosen");
        };
        self.history.step(|doc| (doc.cut, doc.pick) = (Some(area), None));
        self.is_whole = true;
        self.look();
    }

    /// Takes what is chosen out of the layer that is worked on. It is hidden and not gone.
    pub fn clear_pick(&mut self) -> bool {
        let Some(pick) = self.history.now.pick.clone() else { return false };
        self.mask_with(|mask| {
            let on = if mask.is_on { mask.clone() } else { Mask::plain(true) };
            on.with(Piece::In(pick, false))
        })
    }

    /// The opened picture as one that lies on it: the same, in the same place.
    fn photo_placed(&self) -> Option<Kind> {
        let base = self.base.as_ref().ok()?;
        let (of, shape) = (base.size(), self.history.now.shape);
        let middle = shape.place(of, of.map(|side| side / 2.0));
        let turn = f32::from(shape.quarters) * 90.0 + f32::from(shape.lean) / 10.0;
        let placed = Placed::new(Arc::clone(base), "Picture".into(), middle);
        Some(Kind::Placed(Placed {
            turn: crate::layers::even(turn.to_radians()),
            is_mirrored: shape.is_mirrored,
            tune: self.history.now.tune,
            ..placed
        }))
    }

    /// The layer once more with another mask, as one that can go anywhere.
    fn copied(&self, nth: usize, mask: Option<Held<Mask>>) -> Option<Layer> {
        let now = &self.history.now;
        let layer = Layer { mask, ..now.layers.get(nth)?.clone() };
        let kind = match &layer.kind {
            Kind::Photo | Kind::Placed(_) if now.hidden().next().is_some() => {
                // what is hidden of it would be there to read wherever it goes: it takes along what
                // is seen and no more
                let plain = Layer { much: 100, blend: Blend::Normal, ..layer.clone() };
                let mut doc = now.clone();
                doc.layers[nth] = Layer { is_seen: true, ..plain };
                let base = self.base.as_ref().ok()?;
                let (base, middle) = merged(base, &doc, self.fonts.as_deref(), &[nth])?;
                let kind = Kind::Placed(Placed::new(base, layer.name(), middle));
                return Some(Layer { kind, mask: None, ..layer });
            }
            Kind::Photo => self.photo_placed()?,
            kind => kind.clone(),
        };
        Some(Layer { kind, ..layer })
    }

    /// Makes a layer of its own of what is chosen of this one, and may take it out there. It lies
    /// right over this one or over another. Answers where.
    pub fn carve(&mut self, cuts: bool, over: Option<usize>) -> Option<usize> {
        let nth = self.active();
        let layer = self.layer();
        let Some(pick) = self.history.now.pick.clone() else {
            self.tell("Nothing is chosen: take the select tool and drag over it");
            return None;
        };
        if layer.is_change() || layer.hides() {
            self.tell("There is nothing in this layer that could be taken out of it");
            return None;
        }
        let mask = layer.mask.as_ref().map_or_else(|| Mask::plain(true), |mask| (**mask).clone());
        let own = mask.and(&pick);
        let area = own.bounds(self.all()[1]);
        let Some(mut piece) = self.copied(nth, Some(Held::new(own))) else {
            self.tell("There is nothing of this layer in what is chosen");
            return None;
        };
        piece.name = Some("Piece".into());
        if let (Kind::Placed(placed), true, Some(area)) =
            (&mut piece.kind, piece.mask.is_some(), area)
        {
            placed.only(area);
        }
        let over = over.unwrap_or(nth);
        let mut at = 0;
        self.history.step(|doc| {
            if cuts {
                let on = if mask.is_on { mask } else { Mask::plain(true) };
                doc.layers[nth].mask = Some(Held::new(on.with(Piece::In(pick, false))));
            }
            doc.pick = None;
            at = doc.insert(piece, over);
        });
        self.take(Tool::Move);
        (self.chosen, self.on_mask) = (Some(at), false);
        Some(at)
    }

    /// Takes what is chosen over into another layer, which is one picture then.
    pub fn carry_to(&mut self, ui: &mut Ui<Self>, id: u32) {
        let Some(over) = self.history.now.nth(id) else { return };
        if let Some(at) = self.carve(true, Some(over)) {
            self.merge(ui, vec![at - 1, at]);
        }
    }

    pub fn double(&mut self) {
        if self.history.now.pick.is_some() {
            self.carve(false, None);
            return;
        }
        let nth = self.active();
        let Some(mut layer) = self.copied(nth, self.layer().mask.clone()) else { return };
        let by = [BESIDE / self.view.scale; 2];
        let next = self.next_number();
        if let Kind::Mark(mark) = &mut layer.kind {
            mark.shift(by);
            if let What::Number(_, number) = &mut mark.what {
                *number = next;
            }
            layer.carry_mask(&Map::shift(by));
        }
        let mut at = 0;
        self.history.step(|doc| at = doc.insert(layer, nth));
        self.choose(at, false);
    }

    /// One further up or down among the layers.
    pub fn order(&mut self, up: bool) {
        let nth = self.active();
        let to = if up { nth + 1 } else { nth.wrapping_sub(1) };
        self.reorder(nth, to, true);
    }

    /// Has a layer lie at another place. `is_step`: by itself, and not as a part of a drag.
    pub fn reorder(&mut self, from: usize, to: usize, is_step: bool) {
        let many = self.history.now.layers.len();
        if from == to || from >= many || to >= many {
            return;
        }
        let does = |doc: &mut Doc| {
            let layer = doc.layers.remove(from);
            doc.layers.insert(to, layer);
        };
        match is_step {
            true => _ = self.history.step(does),
            false => does(&mut self.history.now),
        }
        self.chosen = Some(to);
    }

    /// Goes some pixels with the chosen layer.
    pub fn carry(&mut self, by: At) {
        let Some(layer) = self.chosen.and_then(|nth| self.history.now.layers.get_mut(nth)) else {
            return;
        };
        let map = Map::shift(by);
        match &mut layer.kind {
            Kind::Mark(mark) => {
                mark.shift(by);
                layer.carry_mask(&map);
            }
            _ => layer.carry(&map),
        }
    }

    /// Mirrors the chosen layer where it lies.
    pub fn flip(&mut self, across: bool) {
        let Some(nth) = self.chosen.filter(|_| self.layer().is_free()) else {
            return self.tell("Choose a layer that lies on the picture first");
        };
        let Some([a, b]) = self.layer().area() else { return };
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let map = Map::of(|[x, y]| match across {
            true => [2.0 * middle[0] - x, y],
            false => [x, 2.0 * middle[1] - y],
        });
        self.history.step(|doc| doc.layers[nth].carry(&map));
    }

    /// Has the chosen layer fill the picture, in its middle.
    pub fn fit(&mut self) {
        let Some(nth) = self.chosen.filter(|_| self.layer().is_free()) else {
            return self.tell("Choose a layer that lies on the picture first");
        };
        let Some(area @ [a, b]) = self.layer().area() else { return };
        let kept = self.kept();
        let [room, of] = [sides(kept), sides(area)];
        let grows = (room[0] / of[0].max(1.0)).min(room[1] / of[1].max(1.0));
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let to = [0, 1].map(|side| (kept[0][side] + kept[1][side]) / 2.0 - middle[side]);
        let is_mark = matches!(self.layer().kind, Kind::Mark(_));
        // a mark has the width it has
        let map = Map::around(middle, 0.0, if is_mark { 1.0 } else { grows }).then(&Map::shift(to));
        self.history.step(|doc| doc.layers[nth].carry(&map));
    }

    /// Has the chosen layer and the one below it be one.
    pub fn merge_down(&mut self, ui: &mut Ui<Self>) {
        let (nth, layers) = (self.active(), &self.history.now.layers);
        let below = (0..nth).rev().find(|below| !layers[*below].hides());
        let why = match below {
            _ if layers[nth].hides() => "What hides something stays by itself: merge all instead",
            None => "There is nothing below this layer",
            Some(below) if layers[below].is_change() => {
                "Below it lies what changes the layers under it: merge that one first"
            }
            Some(below) if !layers[below].is_seen || !layers[nth].is_seen => {
                "Only what is seen can be merged"
            }
            Some(below) => return self.merge(ui, vec![below, nth]),
        };
        self.tell(why);
    }

    /// Has all that is seen be one picture.
    pub fn merge_all(&mut self, ui: &mut Ui<Self>) {
        let layers = &self.history.now.layers;
        let is_in = |nth: &usize| layers[*nth].is_seen && !layers[*nth].hides();
        let which: Vec<usize> = (0..layers.len()).filter(is_in).collect();
        let hides = layers.iter().any(|layer| layer.is_seen && layer.hides());
        match which.len() {
            0 => self.tell("Nothing is seen"),
            1 if !hides => self.tell("It is one already"),
            _ => self.merge(ui, which),
        }
    }

    fn merge(&mut self, ui: &mut Ui<Self>, which: Vec<usize>) {
        let Ok(base) = &self.base else { return };
        let (base, fonts) = (Arc::clone(base), self.fonts.clone());
        let doc = Box::new(self.history.now.clone());
        self.said = Some(("Merging…".into(), false));
        ui.spawn(move |_| {
            let of = merged(&base, &doc, fonts.as_deref(), &which);
            Msg::Merged((doc, which, of))
        });
    }

    pub fn has_merged(&mut self, (doc, which, of): Merged) {
        self.said = None;
        if self.history.now != *doc {
            return self.tell("Not merged: something else was changed meanwhile");
        }
        let Some(((base, middle), first)) = of.zip(which.first().copied()) else {
            return self.tell("Not merged: nothing is seen of these layers");
        };
        let is_in = |nth: usize| which.contains(&nth);
        let is_picture = |layer: &Layer| matches!(layer.kind, Kind::Photo | Kind::Placed(_));
        // what hides goes only when nothing is left that it has to hide something in
        let rest = doc.layers.iter().enumerate().filter(|(nth, _)| !is_in(*nth));
        let is_all = !rest.clone().any(|(_, layer)| is_picture(layer)) && {
            rest.clone().all(|(_, layer)| !layer.is_seen || layer.hides())
        };
        let has_photo = which.iter().any(|nth| doc.layers[*nth].kind == Kind::Photo);
        let name = if is_all { "Merged".into() } else { doc.layers[first].name() };
        let mut at = 0;
        self.history.step(|doc| {
            if has_photo {
                // its light is in it now
                doc.tune = Tune::default();
            }
            let was = std::mem::take(&mut doc.layers);
            let mut of = Some(Kind::Placed(Placed::new(base, name, middle)));
            for (nth, layer) in was.into_iter().enumerate() {
                if nth == first
                    && let Some(kind) = of.take()
                {
                    let pick = doc.pick.take();
                    at = doc.push(kind, None);
                    doc.pick = pick;
                } else if !(is_in(nth) || is_all && layer.hides() && layer.is_seen) {
                    doc.layers.push(layer);
                }
            }
        });
        self.chosen = None;
        self.choose(at, false);
    }

    /// Has the picture in a file lie on this one.
    pub fn place_file(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        self.said = Some(("Opening…".into(), false));
        ui.spawn(move |_| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            Msg::Placed(open::picture(&path).map(|of| (Arc::new(Base::new(of)), name)))
        });
    }

    /// The same with what is on the clipboard.
    pub fn paste_picture(&mut self, ui: &mut Ui<Self>) {
        let fetch = Arc::clone(&self.fetch);
        ui.spawn(move |_| {
            Msg::Placed(fetch().map(|of: Pixels| (Arc::new(Base::new(of)), "Pasted".into())))
        });
    }

    pub fn place(&mut self, of: Result<(Arc<Base>, String), String>) {
        let (base, name) = match of {
            Ok(of) => of,
            Err(why) => return self.said = Some((why, true)),
        };
        self.said = None;
        let kept = self.kept();
        let middle = [0, 1].map(|side| (kept[0][side] + kept[1][side]) / 2.0);
        let scale = fitting(base.size(), kept);
        self.add(Kind::Placed(Placed { scale, ..Placed::new(base, name, middle) }));
    }

    /// How wide the brush is, in pixels of the picture.
    pub fn brush_wide(&self) -> f32 {
        f32::from(self.brush[Bristle::Size as usize]) * self.unit()
    }

    /// How far what the hand has is slid.
    pub fn slid_in_hand(&self, dial: Dial) -> i16 {
        match dial {
            Dial::Brush(of) => self.brush[of as usize],
            Dial::Alike => self.alike,
            Dial::Edge => self.edge,
            Dial::Ink(nth) => self.tells[nth],
            _ => 0,
        }
    }

    pub fn slide_in_hand(&mut self, dial: Dial, to: i16) {
        let [least, most, _] = dial.range();
        let to = to.clamp(least, most);
        match dial {
            Dial::Brush(of) => self.brush[of as usize] = to,
            Dial::Alike => self.alike = to,
            Dial::Edge => self.soften(to),
            Dial::Ink(nth) => {
                self.tells[nth] = to;
                let color = mixed(self.tells);
                (self.own, self.color) = (Some(color), OWN);
                self.recolor(color, true);
            }
            _ => {}
        }
    }

    /// Has the chosen mark, or the chosen colour that lies over the picture, be of another one.
    pub fn recolor(&mut self, color: Rgb, slides: bool) {
        let Some(nth) = self.chosen else { return };
        let does = |_: &Doc, doc: &mut Doc| match doc.layers.get_mut(nth).map(|of| &mut of.kind) {
            Some(Kind::Mark(mark)) => mark.color = color,
            Some(Kind::Fill(Fill::Plain(of))) => *of = color,
            Some(Kind::Fill(Fill::Fade(_, [of, _], _))) => *of = color,
            _ => {}
        };
        match slides {
            true => self.history.step_on(Dial::Ink(0).kind(), does),
            false => _ = self.history.step(|doc| does(&Doc::default(), doc)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_the_same_by_its_hue() {
        for color in super::super::COLORS {
            let back = mixed(told(color));
            let far = color.iter().zip(back).map(|(a, b)| a.abs_diff(b)).max();
            assert!(far < Some(5), "{color:?} {back:?}");
        }
        assert_eq!((told([255, 0, 0]), mixed([120, 100, 50])), ([0, 100, 50], [0, 255, 0]));
    }
}
