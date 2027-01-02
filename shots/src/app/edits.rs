//! What is done with layers, with their masks, and with what is chosen of the picture.

use std::path::PathBuf;
use std::sync::Arc;

use qxtui::core::Ui;

use super::dial::{Bristle, Dial};
use super::tools::Tool;
use super::{BESIDE, Msg, Shots};
use crate::base::Base;
use crate::curve::Curves;
use crate::filter::Filter;
use crate::history::Doc;
use crate::layers::{Fill, Kind, Layer, Placed, fitting};
use crate::marks::What;
use crate::mask::{Held, Map, Mask, Piece};
use crate::mix::Blend;
use crate::open;
use crate::scene::merged;
use crate::tune::Tune;
use crate::view::{At, sides};

/// What can lie over the picture without being drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum New {
    Paint,
    Light,
    Curves,
    Colour,
    Filter(Filter),
    Group,
}

/// What came of layers that were merged.
pub struct Merged {
    /// How all was when that began.
    doc: Box<Doc>,
    which: Vec<usize>,
    /// What they are all there is to see of, a group or the only one of them: what comes of them takes its
    /// place, and lies as it did.
    into: Option<usize>,
    /// Their picture, and where its middle is.
    of: Option<(Arc<Base>, At)>,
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

    pub fn tell(&mut self, says: &str) {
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
            Kind::Curves(_) => Tool::Curves,
            Kind::Paint(_) if self.tool.paints() => self.tool,
            Kind::Paint(_) if self.tool != Tool::Move => Tool::Brush,
            Kind::Photo if !self.tool.draws() && !self.tool.is_layer() => self.tool,
            _ => Tool::Move,
        };
        self.take(tool);
        (self.chosen, self.on_mask) = (Some(nth), on_mask);
        let group = self.history.now.layers[nth].within;
        // what one works on is to be seen
        self.shut.retain(|id| Some(*id) != group);
        self.with.clear();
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
        let kind = match new {
            New::Paint => Kind::Paint(Vec::new()),
            New::Light => Kind::Light(Tune::default()),
            New::Curves => Kind::Curves(Curves::default()),
            New::Colour => Kind::Fill(Fill::Plain(self.lay_ink())),
            New::Filter(filter) => Kind::Filter(filter, filter.rest()),
            New::Group => Kind::Group(false),
        };
        self.add(kind);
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
        let was = self.history.now.pick.clone();
        self.history.step_on(kind, |_, doc| doc.pick = Some(Held::new(pick)));
        self.waves.follow(&was, &self.history.now.pick);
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
        let middle = shape.lies(of).to.at(of.map(|side| side / 2.0));
        let turn = f32::from(shape.quarters) * 90.0 + f32::from(shape.lean) / 10.0;
        let placed = Placed::new(Arc::clone(base), "Picture".into(), middle);
        Some(Kind::Placed(Placed {
            turn: crate::layers::even(turn.to_radians()),
            is_mirrored: shape.is_mirrored,
            tune: self.history.now.tune,
            ..placed
        }))
    }

    /// What is seen of a layer, as a picture of its own.
    fn baked(&self, nth: usize, layer: Layer) -> Option<Layer> {
        let plain = Layer { much: 100, blend: Blend::Normal, ..layer.clone() };
        let mut doc = self.history.now.clone();
        doc.layers[nth] = Layer { is_seen: true, ..plain };
        if let Some(group) = doc.group_of(nth) {
            doc.layers[group].is_seen = true;
        }
        let (base, which) = (self.base.as_ref().ok()?, doc.parts(nth).collect::<Vec<usize>>());
        let (base, middle) = merged(base, &doc, self.fonts.as_deref(), &which)?;
        let kind = Kind::Placed(Placed::new(base, layer.name(), middle));
        Some(Layer { kind, mask: None, ..layer })
    }

    /// The layer once more with another mask, as one that can go anywhere.
    pub fn copied(&self, nth: usize, mask: Option<Held<Mask>>) -> Option<Layer> {
        let now = &self.history.now;
        let layer = Layer { mask, ..now.layers.get(nth)?.clone() };
        let kind = match &layer.kind {
            Kind::Group(_) => return self.baked(nth, layer),
            // as it is seen from the side it can only be taken as it is seen
            Kind::Photo if now.shape.is_tilted() => return self.baked(nth, layer),
            Kind::Placed(placed) if placed.pulled.is_some() => return self.baked(nth, layer),
            Kind::Photo | Kind::Placed(_) if now.hidden().next().is_some() => {
                // what is hidden of it would be there to read wherever it goes: it takes along what
                // is seen and no more
                return self.baked(nth, layer);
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
        let over = match over {
            // what is taken out of a group as a whole is not in it
            None if self.layer().is_group() => (nth + 1, None),
            over => self.history.now.over(over.or(Some(nth))),
        };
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
            self.merge(ui, vec![at - 1, at], None);
        }
    }

    pub fn double(&mut self) {
        if self.history.now.pick.is_some() {
            self.carve(false, None);
            return;
        }
        let nth = self.active();
        if self.layer().is_group() {
            return self.double_group(nth);
        }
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
        let over = self.history.now.over(Some(nth));
        self.history.step(|doc| at = doc.insert(layer, over));
        self.choose(at, false);
    }

    /// Goes some pixels with the chosen layer.
    pub fn carry(&mut self, by: At) {
        if let Some(nth) = self.chosen {
            self.history.now.go(nth, by);
        }
    }

    /// Mirrors the chosen layer where it lies.
    pub fn flip(&mut self, across: bool) {
        let Some(nth) = self.chosen.filter(|nth| self.history.now.is_free(*nth)) else {
            return self.tell("Choose a layer that lies on the picture first");
        };
        let Some([a, b]) = self.history.now.area(nth) else { return };
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let map = Map::of(|[x, y]| match across {
            true => [2.0 * middle[0] - x, y],
            false => [x, 2.0 * middle[1] - y],
        });
        self.history.step(|doc| doc.mirror(nth, &map));
    }

    /// Has the chosen layer fill the picture, in its middle.
    pub fn fit(&mut self) {
        let Some(nth) = self.chosen.filter(|nth| self.history.now.is_free(*nth)) else {
            return self.tell("Choose a layer that lies on the picture first");
        };
        let Some(area @ [a, b]) = self.history.now.area(nth) else { return };
        let kept = self.kept();
        let [room, of] = [sides(kept), sides(area)];
        let grows = (room[0] / of[0].max(1.0)).min(room[1] / of[1].max(1.0));
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let to = [0, 1].map(|side| (kept[0][side] + kept[1][side]) / 2.0 - middle[side]);
        let is_mark = matches!(self.layer().kind, Kind::Mark(_));
        // a mark has the width it has
        let grows = if is_mark { 1.0 } else { grows };
        self.history.step(|doc| {
            doc.reshape(nth, middle, 0.0, grows);
            doc.go(nth, to);
        });
        self.measure_all(nth);
    }

    /// Has the chosen layer and the one below it be one.
    pub fn merge_down(&mut self, ui: &mut Ui<Self>) {
        let (nth, now) = (self.active(), &self.history.now);
        let layers = &now.layers;
        if layers[nth].is_group() {
            return self.merge_group(ui, nth);
        }
        // no further than its group goes
        let group = now.group_of(nth);
        let first = group.map_or(0, |group| now.parts(group).start);
        let below = (first..nth).rev().find(|below| !layers[*below].hides());
        let why = match below {
            _ if layers[nth].hides() => "What hides something stays by itself: merge all instead",
            None if group.is_some() => {
                "It is the lowest in its group: choose that to merge all of it"
            }
            None => "There is nothing below this layer",
            Some(below) if layers[below].is_change() => {
                "Below it lies what changes the layers under it: merge that one first"
            }
            Some(below) if !now.is_seen(below) || !now.is_seen(nth) => {
                "Only what is seen can be merged"
            }
            Some(below) => {
                // one that is a group has all in it that is seen there
                let is_in = |nth: &usize| now.is_seen(*nth) && !layers[*nth].hides();
                let which = now.parts(below).filter(is_in).chain([nth]).collect();
                return self.merge(ui, which, None);
            }
        };
        self.tell(why);
    }

    /// Has all that is seen in a group be one layer in its place.
    fn merge_group(&mut self, ui: &mut Ui<Self>, nth: usize) {
        let now = &self.history.now;
        let is_in = |own: &usize| *own != nth && now.is_seen(*own) && !now.layers[*own].hides();
        let which: Vec<usize> = now.parts(nth).filter(is_in).collect();
        match which.is_empty() {
            true => self.tell("Nothing is seen in this group"),
            false => self.merge(ui, which, Some(nth)),
        }
    }

    /// Has the chosen layer be a picture of what is seen of it.
    pub fn bake(&mut self, ui: &mut Ui<Self>) {
        let (nth, layer) = (self.active(), self.layer());
        if layer.is_change() || layer.hides() {
            return self.tell("There is nothing of it by itself that could be a picture");
        }
        match () {
            () if layer.is_group() => self.merge_group(ui, nth),
            () if !self.history.now.is_seen(nth) => self.tell("Only what is seen can be a picture"),
            () => self.merge(ui, vec![nth], Some(nth)),
        }
    }

    /// Whether it was pulled by its corners.
    pub fn is_pulled(&self) -> bool {
        matches!(&self.layer().kind, Kind::Placed(placed) if placed.pulled.is_some())
    }

    /// Has it be as it was before it was pulled by its corners, where its middle is.
    pub fn unpull(&mut self) {
        self.alter(|layer| {
            if let Kind::Placed(placed) = &mut layer.kind {
                let (was, back) = (placed.center(), placed.map().back());
                placed.pulled = None;
                let now = placed.center();
                let map = Map::shift([was[0] - now[0], was[1] - now[1]]);
                placed.middle = map.at(placed.middle);
                let map = back.map(|back| back.then(&placed.map()));
                map.iter().for_each(|map| layer.carry_mask(map));
            }
        });
    }

    /// A layer that can be pulled by its corners: a picture of which one sees all. Of anything else it is
    /// what is seen of that. `None` where there is none of that.
    pub fn with_corners(&self, nth: usize) -> Option<Layer> {
        let layer = self.history.now.layers.get(nth)?;
        match &layer.kind {
            Kind::Placed(placed) if layer.mask.is_none() && placed.piece.is_none() => {
                Some(layer.clone())
            }
            Kind::Placed(_) | Kind::Paint(_) => self.baked(nth, layer.clone()),
            _ => None,
        }
    }

    /// Has all that is seen be one picture.
    pub fn merge_all(&mut self, ui: &mut Ui<Self>) {
        let now = &self.history.now;
        let is_in = |nth: &usize| now.is_seen(*nth) && !now.layers[*nth].hides();
        let which: Vec<usize> = (0..now.layers.len()).filter(is_in).collect();
        let hides = now.hidden().next().is_some();
        match which.len() {
            0 => self.tell("Nothing is seen"),
            1 if !hides => self.tell("It is one already"),
            _ => self.merge(ui, which, None),
        }
    }

    fn merge(&mut self, ui: &mut Ui<Self>, which: Vec<usize>, into: Option<usize>) {
        let Ok(base) = &self.base else { return };
        let (base, fonts) = (Arc::clone(base), self.fonts.clone());
        let doc = Box::new(self.history.now.clone());
        self.said = Some(("Merging…".into(), false));
        ui.spawn(move |_| {
            let of = match into.filter(|nth| which.contains(nth)) {
                // how it lies is not in it, as it will lie so again
                Some(nth) => {
                    let mut doc = doc.clone();
                    (doc.layers[nth].much, doc.layers[nth].blend) = (100, Blend::Normal);
                    merged(&base, &doc, fonts.as_deref(), &which)
                }
                None => merged(&base, &doc, fonts.as_deref(), &which),
            };
            Msg::Merged(Merged { doc, which, into, of })
        });
    }

    pub fn has_merged(&mut self, Merged { doc, which, into, of }: Merged) {
        self.said = None;
        if self.history.now != *doc {
            return self.tell("Not merged: something else was changed meanwhile");
        }
        let Some(((base, middle), first)) = of.zip(which.first().copied()) else {
            return self.tell("Not merged: nothing is seen of these layers");
        };
        let is_in = |nth: usize| which.contains(&nth) || into == Some(nth);
        let is_picture = |layer: &Layer| matches!(layer.kind, Kind::Photo | Kind::Placed(_));
        // what hides goes only when nothing is left that it has to hide something in
        let rest = doc.layers.iter().enumerate().filter(|(nth, _)| !is_in(*nth));
        let is_all = !rest.clone().any(|(_, layer)| is_picture(layer)) && {
            rest.clone().all(|(nth, layer)| !doc.is_seen(nth) || layer.hides())
        };
        let has_photo = which.iter().any(|nth| doc.layers[*nth].kind == Kind::Photo);
        let name = match into {
            Some(nth) => doc.layers[nth].name(),
            None if is_all => "Merged".into(),
            None => doc.layers[first].name(),
        };
        let kind = Kind::Placed(Placed::new(base, name, middle));
        let layer = match into {
            Some(nth) => {
                let was = doc.layers[nth].clone();
                // the mask of a group is still that of all in it
                let mask = was.mask.clone().filter(|_| was.is_group());
                Layer { kind, id: doc.next, mask, ..was }
            }
            None => Layer { within: doc.layers[first].within, ..Layer::new(doc.next, kind) },
        };
        let (place, id) = (into.unwrap_or(first), doc.next);
        self.history.step(|doc| {
            if has_photo {
                // its light is in it now
                doc.tune = Tune::default();
            }
            let is_gone =
                |nth: usize| is_in(nth) || is_all && doc.layers[nth].hides() && doc.is_seen(nth);
            let was = (0..doc.layers.len()).filter(|nth| *nth == place || !is_gone(*nth));
            let layers = was.map(|nth| if nth == place { &layer } else { &doc.layers[nth] });
            doc.layers = layers.cloned().collect();
            doc.next += 1;
            doc.tidy();
        });
        self.chosen = None;
        if let Some(nth) = self.history.now.nth(id) {
            self.choose(nth, false);
        }
    }

    /// Has the picture in a file lie on this one.
    pub fn place_file(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        self.said = Some(("Opening…".into(), false));
        ui.spawn(move |_| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            Msg::Placed(open::base(&path).map(|base| (base, name)))
        });
    }

    /// The same with what is on the clipboard.
    pub fn paste_picture(&mut self, ui: &mut Ui<Self>) {
        let fetch = Arc::clone(&self.fetch);
        ui.spawn(move |_| Msg::Placed(fetch().map(|base| (base, "Pasted".into()))));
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
            Dial::Ink(nth) => self.mixes()[nth],
            Dial::Quality => self.export.quality,
            _ => 0,
        }
    }

    pub fn slide_in_hand(&mut self, dial: Dial, to: i16) {
        let [least, most, _] = dial.range();
        let to = to.clamp(least, most);
        match dial {
            Dial::Brush(of) => self.brush[of as usize] = to,
            Dial::Alike => {
                self.alike = to;
                self.reach_again();
            }
            Dial::Edge => self.soften(to),
            Dial::Quality => self.export.quality = to,
            Dial::Ink(nth) => {
                let mut of = self.mixes();
                of[nth] = to;
                self.mix(of);
            }
            _ => {}
        }
    }
}
