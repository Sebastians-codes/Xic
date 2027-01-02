//! What the hand does with layers: it paints on them and on their masks, chooses a piece of the
//! picture, and moves them, sizes them and turns them.

use qxtui::core::Ui;

use super::dial::Bristle;
use super::hand::{Hand, Held as Keys, NEAR, SLIP, minus, square};
use super::tools::{BY_HAND, Tool, WAND};
use super::{Msg, Shots};
use crate::layers::{Fill, Kind, Layer};
use crate::marks::Grip;
use crate::mask::{Held, Lays, Map, Mask, Piece, Stroke};
use crate::scene::healed_from;
use crate::view::{Area, At, View, sides};

/// How far above a layer it is taken to turn it, in pixels of the screen.
const ABOVE: f32 = 26.0;

/// What becomes of what was chosen before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Only,
    Adds,
    Takes,
}

/// Where a layer is taken to size it or to turn it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// From the first around.
    Corner(usize),
    Turn,
}

fn middle([a, b]: Area) -> At {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn far(a: At, b: At) -> f32 {
    let by = minus(a, b);
    by[0].hypot(by[1])
}

/// Whether a mask shows anything at a place.
fn shows(mask: &Mask, at: At) -> bool {
    mask.cover([1, 1], View { scale: 1.0, at }, &mut None)[0] > 40
}

/// Whether there is something of a layer to be seen at a place, or `near` it.
fn is_seen_at(layer: &Layer, at: At, near: f32) -> bool {
    let is_there = match &layer.kind {
        Kind::Placed(placed) => {
            let own = placed.map().back().filter(|_| placed.holds(at));
            own.is_some_and(|back| placed.base.pixel(back.at(at)) >> 24 > 40)
        }
        _ => layer.is_at(at, near),
    };
    is_there && layer.has_mask().is_none_or(|mask| shows(mask, at))
}

impl Shots {
    /// What is drawn lies right over the chosen layer, but above all where that is a mark or the
    /// picture, or above all in their group: nobody wants to see nothing of it.
    pub fn over_which(&self) -> Option<usize> {
        let now = &self.history.now;
        self.chosen.and_then(|nth| match now.layers[nth].kind {
            Kind::Mark(_) | Kind::Photo => now.group_of(nth),
            _ => Some(nth),
        })
    }

    /// The same for what is made of the picture: that is to be right over it, below its light and all
    /// that was drawn, as long as nothing covers it there.
    fn over_photo(&self) -> Option<usize> {
        let now = &self.history.now;
        let over = self.over_which().or_else(|| {
            let (photo, is_paint) =
                (now.photo()?, |layer: &&Layer| matches!(layer.kind, Kind::Paint(_)));
            let covers = |layer: &Layer| matches!(layer.kind, Kind::Placed(_) | Kind::Fill(_));
            let above = &now.layers[photo + 1..];
            let painted = above.iter().take_while(is_paint).count();
            (!above.iter().any(covers)).then_some(photo + painted)
        });
        over.filter(|nth| nth + 1 < now.layers.len())
    }

    /// Where the chosen layer can be taken, in the picture: its corners from the first around, and
    /// above them where it is turned.
    pub fn handles(&self) -> Vec<At> {
        let Some(layer) = self.chosen.and_then(|nth| self.history.now.layers.get(nth)) else {
            return Vec::new();
        };
        let corners = match &layer.kind {
            Kind::Placed(placed) => placed.corners(),
            Kind::Paint(_) => match layer.area() {
                Some(area) => crate::marks::corners(area),
                None => return Vec::new(),
            },
            Kind::Fill(Fill::Fade(ends, ..)) => return ends.to_vec(),
            Kind::Group(_) => {
                let (now, nth) = (&self.history.now, self.active());
                let Some(area) = now.area(nth).filter(|_| now.is_free(nth)) else {
                    return Vec::new();
                };
                if !now.turns(nth) {
                    return crate::marks::corners(area).to_vec();
                }
                crate::marks::corners(area)
            }
            _ => return Vec::new(),
        };
        let [top, foot] = [middle([corners[0], corners[1]]), middle([corners[2], corners[3]])];
        let long = far(top, foot).max(0.01);
        let by = minus(top, foot).map(|v| v / long * ABOVE / self.view.scale);
        let mut places = corners.to_vec();
        places.push([top[0] + by[0], top[1] + by[1]]);
        places
    }

    /// What of those is at a place.
    pub fn handle(&self, at: At) -> Option<Handle> {
        let places = self.handles();
        let is_at = |place: &At| far(*place, at) <= self.near() * 1.4;
        if places.len() < 4 {
            return None;
        }
        let nth = places.iter().position(is_at)?;
        Some(if nth == 4 { Handle::Turn } else { Handle::Corner(nth) })
    }

    /// Which end of the chosen gradient is at a place.
    pub fn end_at(&self, at: At) -> Option<(usize, usize)> {
        let Some(Fill::Fade(ends, ..)) = self.fill() else { return None };
        let end = ends.iter().position(|end| far(*end, at) <= self.near() * 1.4)?;
        Some((self.chosen?, end))
    }

    /// Whether what is chosen of the picture is there.
    pub fn picks_at(&self, at: At) -> bool {
        self.history.now.pick.as_ref().is_some_and(|pick| shows(pick, at))
    }

    /// The layer that can be moved there, or its group: the chosen one before the others, then what lies
    /// above.
    pub fn free_at(&self, at: At) -> Option<usize> {
        let (now, near) = (&self.history.now, NEAR / self.view.scale);
        let is_there = |nth: &usize| {
            let layer = &now.layers[*nth];
            let mask = now.group_of(*nth).and_then(|group| now.layers[group].has_mask());
            now.is_seen(*nth)
                && layer.is_free()
                && is_seen_at(layer, at, near)
                && mask.is_none_or(|mask| shows(mask, at))
        };
        let chosen = self.chosen.filter(|nth| now.parts(*nth).any(|nth| is_there(&nth)));
        chosen.or_else(|| (0..now.layers.len()).rev().find(is_there).map(|nth| self.meant(nth)))
    }

    /// The mark one takes hold of with the tool that moves layers, where it goes by itself.
    fn mark_alone(&self, at: At) -> Option<(usize, Grip)> {
        self.grip(at).filter(|(nth, _)| self.tool != Tool::Move || self.meant(*nth) == *nth)
    }

    /// Whether a right click there is about something: of a layer, or of what is chosen. Takes hold of
    /// that layer.
    pub fn has_menu(&mut self, shown: At) -> bool {
        let at = self.view.place(shown);
        if self.history.now.pick.is_some() {
            return true;
        }
        if !self.tool.draws() && self.tool != Tool::Move {
            return false;
        }
        let Some(nth) = self.mark_alone(at).map(|(nth, _)| nth).or_else(|| self.free_at(at)) else {
            return false;
        };
        (self.chosen, self.on_mask) = (Some(nth), false);
        true
    }

    /// Whether the corners of a layer pull it into shape, and do not size it.
    pub fn pulls(&self) -> bool {
        self.others[Tool::Move as usize]
    }

    /// Has one of the corners in the hand, to pull a layer into another shape by it.
    fn press_corner(&mut self, nth: usize, corner: usize, at: At) {
        if self.layer().is_group() {
            return self
                .tell("Merge the group first (Ctrl+E): then it can be pulled by its corners");
        }
        let Some(layer) = self.with_corners(nth) else {
            return self.tell("There is nothing of it that could be pulled");
        };
        self.history.begin();
        self.history.now.layers[nth] = layer;
        self.on_mask = false;
        self.hand = Some(Hand::PullsCorner { nth, corner, from: at, has_moved: false });
    }

    /// Goes with that corner as far as the hand went, as long as it is a shape a picture can have.
    pub fn pull_corner_to(&mut self, nth: usize, corner: usize, by: At) {
        let before = self.history.before().and_then(|doc| doc.layers.get(nth));
        let corners = match before.map(|layer| (&layer.kind, layer.area())) {
            Some((Kind::Placed(placed), _)) => placed.corners(),
            Some((_, Some(area))) => crate::marks::corners(area),
            _ => return,
        };
        let Kind::Placed(placed) = &mut self.history.now.layers[nth].kind else { return };
        placed.pull(corner, [corners[corner][0] + by[0], corners[corner][1] + by[1]]);
    }

    pub fn press_move(&mut self, shown: At, at: At, held: Keys) {
        if let Some((nth, end)) = self.end_at(at) {
            self.history.begin();
            self.hand = Some(Hand::PullsEnd { nth, end });
        } else if let Some((handle, nth)) = self.handle(at).zip(self.chosen) {
            if let Handle::Corner(corner) = handle
                && held.ctrl != self.pulls()
            {
                return self.press_corner(nth, corner, at);
            }
            self.history.begin();
            self.hand = Some(Hand::Shapes { nth, handle, from: at });
        } else if self.picks_at(at) {
            // what is chosen is cut out, and goes along as a layer of its own
            if self.carve(true, None).is_some() {
                self.history.go_on();
                self.hand = Some(Hand::Carries { last: at, has_moved: false });
            }
        } else if let Some((nth, grip)) = self.mark_alone(at) {
            (self.chosen, self.on_mask) = (Some(nth), false);
            self.history.begin();
            self.hand = Some(Hand::Pulls { nth, grip, last: at, has_moved: false });
        } else if let Some(nth) = self.free_at(at) {
            (self.chosen, self.on_mask) = (Some(nth), false);
            self.history.begin();
            self.hand = Some(Hand::Carries { last: at, has_moved: false });
        } else {
            (self.chosen, self.on_mask) = (None, false);
            self.take_picture(shown);
        }
    }

    /// Sizes a layer so that the corner across stays where it is, or turns it around its middle. From
    /// how it was each time: what goes back goes all the way back.
    pub fn shape_to(&mut self, nth: usize, handle: Handle, [from, to]: [At; 2], is_even: bool) {
        let Some(mut doc) = self.history.before().cloned() else { return };
        let Some(was) = doc.layers.get(nth) else { return };
        let corners = match &was.kind {
            Kind::Placed(placed) => placed.corners(),
            _ => doc.area(nth).map(crate::marks::corners).unwrap_or_default(),
        };
        let (around, turn, grows) = match handle {
            Handle::Corner(corner) => {
                let across = corners[(corner + 2) % 4];
                let (way, hand) = (minus(from, across), minus(to, across));
                let long = (way[0] * way[0] + way[1] * way[1]).max(1.0);
                let grows = ((hand[0] * way[0] + hand[1] * way[1]) / long).max(0.02);
                (across, 0.0, grows)
            }
            Handle::Turn => {
                let around = middle([corners[0], corners[2]]);
                let angle = |at: At| {
                    let by = minus(at, around);
                    by[1].atan2(by[0])
                };
                let mut turn = angle(to) - angle(from);
                if is_even {
                    let was = match &was.kind {
                        Kind::Placed(placed) => placed.turn,
                        _ => 0.0,
                    };
                    let step = std::f32::consts::PI / 12.0;
                    turn = ((was + turn) / step).round() * step - was;
                }
                (around, turn, 1.0)
            }
        };
        doc.reshape(nth, around, turn, grows);
        self.history.now = doc;
        self.measure_all(nth);
    }

    pub fn press_brush(&mut self, at: At, held: Keys) {
        if self.tool == Tool::Clone {
            if held.ctrl {
                (self.source_at, self.takes, self.dab) = (Some(at), None, None);
                self.said = Some(("Now paint where it is to be".into(), false));
                return;
            }
            let Some(source) = self.source_at else {
                let says = "First hold Ctrl and click on what is to be painted elsewhere";
                self.said = Some((says.into(), true));
                return;
            };
            self.takes.get_or_insert(minus(source, at));
        }
        let on_mask = self.on_mask && self.layer().mask.is_some();
        let erases = self.tool == Tool::Eraser;
        let lays = match self.tool {
            Tool::Eraser => Lays::Nothing,
            Tool::Clone if !on_mask => Lays::Taken(self.takes.unwrap_or_default()),
            Tool::Heal if !on_mask => Lays::Healed(None),
            Tool::Lighten if !on_mask => {
                Lays::Lit(if self.others[Tool::Lighten as usize] { -1.0 } else { 1.0 })
            }
            _ => Lays::Color(self.lay_ink()),
        };
        // with Shift it goes on from where the last one ended
        let way = match self.dab.filter(|_| held.shift) {
            Some(last) => vec![last, at],
            None => vec![at],
        };
        let [_, soft, much] = self.brush.map(|of| f32::from(of) / 100.0);
        let stroke = Held::new(Stroke {
            way,
            wide: self.brush_wide(),
            soft,
            much,
            lays,
            within: self.history.now.pick.clone(),
        });
        self.dab = Some(at);
        let active = self.active();
        let is_paint = matches!(self.layer().kind, Kind::Paint(_));
        if on_mask || erases && !is_paint {
            if self.layer().hides() {
                let says = "What hides something can't be made to hide less. Del takes it away";
                self.said = Some((says.into(), true));
                return;
            }
            self.history.begin();
            let layer = &mut self.history.now.layers[active];
            // one that is off is not seen to be painted on, and counts again with that
            let mask = layer.mask.take().filter(|mask| mask.is_on || on_mask);
            let mask = mask.map_or_else(|| Mask::plain(true), |mask| (*mask).clone());
            let mask = Mask { is_on: true, ..mask };
            layer.mask = Some(Held::new(mask.with(Piece::Stroke(stroke))));
            self.hand = Some(Hand::Paints { nth: active, on_mask: true });
            return;
        }
        self.history.begin();
        let nth = match is_paint && self.chosen.is_some() {
            true => active,
            false => {
                let over = match lays.is_of_below() {
                    true => self.over_photo(),
                    false => self.over_which(),
                };
                self.history.now.push(Kind::Paint(Vec::new()), over)
            }
        };
        if let Kind::Paint(strokes) = &mut self.history.now.layers[nth].kind {
            strokes.push(stroke);
        }
        self.chosen = Some(nth);
        self.hand = Some(Hand::Paints { nth, on_mask: false });
    }

    pub fn paint(&mut self, nth: usize, on_mask: bool, at: At) {
        let least = (2.0 / self.view.scale).max(self.brush[Bristle::Size as usize] as f32 * 0.06);
        let longer = |stroke: &Stroke| {
            let last = stroke.way.last().copied().unwrap_or(at);
            (far(last, at) >= least).then(|| {
                let mut stroke = stroke.clone();
                stroke.way.push(at);
                Held::new(stroke)
            })
        };
        let layer = &mut self.history.now.layers[nth];
        if on_mask {
            let Some(mask) = &layer.mask else { return };
            let Some(Piece::Stroke(stroke)) = mask.of.last() else { return };
            let Some(stroke) = longer(stroke) else { return };
            let mut mask = (**mask).clone();
            mask.of.pop();
            mask.of.push(Piece::Stroke(stroke));
            layer.mask = Some(Held::new(mask));
        } else if let Kind::Paint(strokes) = &mut layer.kind
            && let Some(last) = strokes.last_mut()
            && let Some(stroke) = longer(last)
        {
            *last = stroke;
        }
        self.dab = Some(at);
    }

    /// Has what was healed last get what is fine of another place, as soon as one is found.
    pub fn has_painted(&mut self, ui: &mut Ui<Self>, nth: usize) {
        let Ok(base) = self.base.clone() else { return };
        let Some(Kind::Paint(strokes)) = self.history.now.layers.get(nth).map(|of| &of.kind) else {
            return;
        };
        let Some(stroke) = strokes.last().filter(|of| of.lays == Lays::Healed(None)).cloned()
        else {
            return;
        };
        let (doc, fonts) = (self.history.now.clone(), self.fonts.clone());
        ui.spawn(move |_| {
            let by = healed_from(&base, &doc, fonts.as_deref(), (nth, &stroke));
            match by {
                Some(_) => {
                    let now = Stroke { lays: Lays::Healed(by), ..(*stroke).clone() };
                    Msg::Healed(stroke, Held::new(now))
                }
                None => Msg::Act(super::Act::No),
            }
        });
    }

    pub fn press_fade(&mut self, at: At) {
        if let Some((nth, end)) = self.end_at(at).filter(|_| !self.on_mask) {
            self.history.begin();
            self.hand = Some(Hand::PullsEnd { nth, end });
            return;
        }
        self.history.begin();
        let on_mask = self.on_mask && self.layer().mask.is_some();
        let nth = match on_mask || self.fill().is_some() {
            true => self.active(),
            false => {
                let is_clear = !self.others[Tool::Fade as usize];
                let fill = Fill::Fade([at; 2], [self.lay_ink(), [0; 3]], is_clear);
                let over = self.over_which();
                self.history.now.push(Kind::Fill(fill), over)
            }
        };
        self.chosen = Some(nth);
        self.hand = Some(Hand::Fades { nth, from: at, on_mask });
    }

    pub fn fade(&mut self, nth: usize, on_mask: bool, ends: Area) {
        let (ink, is_clear) = (self.ink(), !self.others[Tool::Fade as usize]);
        let layer = &mut self.history.now.layers[nth];
        if on_mask {
            let mask =
                layer.mask.as_ref().map_or_else(|| Mask::plain(true), |mask| (**mask).clone());
            layer.mask = Some(Held::new(mask.with(Piece::Fade(ends))));
        } else if let Kind::Fill(fill) = &mut layer.kind {
            *fill = match *fill {
                Fill::Fade(_, colors, is_clear) => Fill::Fade(ends, colors, is_clear),
                // one colour goes over to nothing from now on
                Fill::Plain(_) => Fill::Fade(ends, [ink, [0; 3]], is_clear),
            };
        }
    }

    pub fn has_faded(&mut self, nth: usize, from: At, on_mask: bool) {
        let layer = self.history.now.layers.get(nth);
        let to = match layer.map(|layer| (&layer.kind, &layer.mask)) {
            Some((_, Some(mask))) if on_mask => match mask.of.last() {
                Some(Piece::Fade([_, to])) => *to,
                _ => from,
            },
            Some((Kind::Fill(Fill::Fade([_, to], ..)), _)) => *to,
            _ => from,
        };
        match far(from, to) * self.view.scale >= SLIP {
            true => _ = self.history.settle(),
            false => {
                let was = self.history.before().map_or(0, |doc| doc.layers.len());
                if was < self.history.now.layers.len() {
                    self.chosen = None;
                }
                self.history.drop_it();
            }
        }
    }

    pub fn pull_end(&mut self, nth: usize, end: usize, at: At) {
        if let Kind::Fill(Fill::Fade(ends, ..)) = &mut self.history.now.layers[nth].kind {
            ends[end] = at;
        }
    }

    /// What is done with what is chosen, by the keys that are held.
    pub fn how(&self, held: Keys) -> How {
        let has_pick = self.history.now.pick.is_some();
        match held {
            Keys { ctrl: true, .. } if has_pick => How::Takes,
            Keys { shift: true, .. } if has_pick => How::Adds,
            _ => How::Only,
        }
    }

    pub fn press_select(&mut self, at: At, held: Keys) {
        let how = self.how(held);
        if self.by == WAND {
            return self.press_wand(at, how);
        }
        self.history.begin();
        self.hand = Some(match how == How::Only && self.picks_at(at) {
            true => Hand::MovesPick { last: at, has_moved: false },
            false => {
                self.lasso = vec![at];
                Hand::Picks { from: at, how }
            }
        });
    }

    /// The piece that is being chosen goes on to a place.
    pub fn pick_to(&mut self, from: At, at: At, how: How, is_even: bool) {
        let area = [from, if is_even && how == How::Only { square(from, at) } else { at }];
        let piece = match self.by {
            0 => Piece::Box(area, true),
            1 => Piece::Oval(area, true),
            _ => {
                if self.lasso.last().is_none_or(|last| far(*last, at) * self.view.scale >= 2.0) {
                    self.lasso.push(at);
                }
                Piece::Way(Held::new(self.lasso.clone()), true)
            }
        };
        let size = match self.by {
            BY_HAND => self.lasso.iter().map(|place| far(from, *place)).fold(0.0, f32::max),
            _ => sides(area).map(f32::abs).into_iter().fold(f32::MAX, f32::min),
        };
        let before = self.history.before().and_then(|doc| doc.pick.clone());
        self.history.now.pick = match size * self.view.scale >= SLIP {
            true => Some(Held::new(with(before.as_deref(), how, self.edge_wide(), piece))),
            false => before,
        };
    }

    pub fn has_picked(&mut self, how: How) {
        let before = self.history.before().and_then(|doc| doc.pick.clone());
        if self.history.now.pick == before && how == How::Only {
            // a click lets go of what was chosen
            self.history.now.pick = None;
        }
        self.history.settle();
        self.lasso.clear();
    }

    pub fn carry_pick(&mut self, by: At) {
        let pick = self.history.now.pick.as_ref().map(|pick| pick.carry(&Map::shift(by)));
        self.history.now.pick = pick.map(Held::new);
    }
}

/// What is chosen after one more piece of it, its edge as soft as it is to be.
pub fn with(before: Option<&Mask>, how: How, edge: f32, piece: Piece) -> Mask {
    let piece = match (how, piece) {
        (How::Takes, Piece::Box(area, _)) => Piece::Box(area, false),
        (How::Takes, Piece::Oval(area, _)) => Piece::Oval(area, false),
        (How::Takes, Piece::Way(way, _)) => Piece::Way(way, false),
        (How::Takes, Piece::Alike(bits, map, _)) => Piece::Alike(bits, map, false),
        (_, piece) => piece,
    };
    let mut pick = match before.filter(|_| how != How::Only) {
        Some(before) => before.clone(),
        None => Mask::plain(false),
    };
    if let Some(Piece::Soften(_)) = pick.of.last() {
        pick.of.pop();
    }
    pick.of.push(piece);
    if edge > 0.0 {
        pick.of.push(Piece::Soften(edge));
    }
    pick
}
