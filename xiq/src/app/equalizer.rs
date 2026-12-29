//! The equalizer in the sound popup: which curve the output is played through,
//! and changing one of the user's own. What is pulled at is heard at once.
//! While a curve is changed the popup stays open (`popups`), until that is done
//! or it is closed. The curves are `services::eq`'s, how it looks
//! `bar::syspanel::equalizer`'s.

use std::sync::Arc;

use super::*;
use crate::bar::parts::Popup;
use crate::bar::syspanel::equalizer::{self as panel, Card, Edit, CARDS};
use crate::launcher::Key;
use crate::model::EqAct;
use crate::services::eq::{self, Band, Curve, Equalizer, BANDS, LETTERS};
use crate::ui::anim::Tween;

/// How many tones of a curve are drawn, large and on a card.
const TONES: usize = 172;
const FEW: usize = 40;
/// How long the drawn curve takes to become another.
const TURN_S: f32 = 0.24;
/// A step of the wheel makes a band that much wider.
const WIDER: f32 = 1.18;

pub(super) struct Eq {
    kept: Equalizer,
    /// The output it is shown for, by its name; empty where there is none.
    output: String,
    /// What that plays: also what is changed, while something is.
    on: bool,
    curve: Curve,
    cards: Vec<Card>,
    page: usize,
    editing: Option<Editing>,
    drawn: Drawn,
    lit: Tween,
}

/// The curve as it is drawn, on its way to what it is.
struct Drawn {
    from: Vec<f32>,
    to: Vec<f32>,
    now: Arc<Vec<f32>>,
    way: Tween,
}

struct Editing {
    /// What the output played before, and what the curve was, if there was
    /// none of its own to change: nothing done to it, it goes again.
    instead_of: Option<((bool, u32), Curve)>,
    picked: usize,
    alone: Arc<Vec<f32>>,
    over: Option<usize>,
    quieter: f32,
    /// The band that is pulled at as it was, and where the pointer was.
    held: Option<(Band, (f64, f64))>,
    naming: Option<String>,
    /// All of the name is selected: what is typed takes its place.
    whole: bool,
    sure: bool,
}

impl Drawn {
    fn new(curve: Vec<f32>) -> Self {
        Self { from: curve.clone(), to: curve.clone(), now: Arc::new(curve), way: Tween::out_cubic(1.0, TURN_S) }
    }

    fn at_once(&mut self, curve: Vec<f32>) {
        *self = Self::new(curve);
    }

    fn turn_to(&mut self, curve: Vec<f32>) {
        self.from = self.now.to_vec();
        self.to = curve;
        self.way.set(0.0);
        self.way.to(1.0);
    }

    fn step(&mut self, dt: f32) -> bool {
        if !self.way.is_active() {
            return false;
        }
        self.way.step(dt);
        let p = self.way.value();
        self.now = Arc::new(self.from.iter().zip(&self.to).map(|(a, b)| a + (b - a) * p).collect());
        true
    }
}

impl Default for Eq {
    fn default() -> Self {
        Self::of(Equalizer::default())
    }
}

impl Eq {
    pub fn load() -> Self {
        Self::of(Equalizer::load())
    }

    fn of(kept: Equalizer) -> Self {
        let (on, curve) = kept.of("");
        let drawn = Drawn::new(eq::curve(&curve.bands, TONES));
        let mut new = Self { kept, output: String::new(), on, curve, cards: Vec::new(), page: 0, editing: None, drawn, lit: Tween::out_cubic(0.0, N::FADE_S) };
        new.deal();
        new
    }

    /// The cards anew: a curve came, went, or is another.
    fn deal(&mut self) {
        let card = |c: Curve| Card { id: c.id, curve: Arc::new(eq::curve(&c.bands, FEW)), name: c.name };
        self.cards = self.kept.curves().map(card).collect();
        self.page = self.page.min(panel::pages(self.cards.len()) - 1);
    }

    /// Shows what `output` plays: at once if it was not shown, else it turns
    /// into that. Whether that is another.
    fn show(&mut self, output: &str, at_once: bool) -> bool {
        let (on, curve) = self.kept.of(output);
        if (self.output == output) && (self.on == on) && (self.curve == curve) {
            return false;
        }
        if self.curve.bands != curve.bands {
            let line = eq::curve(&curve.bands, TONES);
            if at_once || self.editing.is_some() { self.drawn.at_once(line) } else { self.drawn.turn_to(line) }
        }
        (self.output, self.on, self.curve) = (output.into(), on, curve);
        self.lit.to(on as u8 as f32);
        if at_once {
            self.lit.set(on as u8 as f32);
        }
        true
    }

    /// The page with the chosen curve.
    fn turn_to_chosen(&mut self) {
        self.page = self.cards.iter().position(|c| c.id == self.curve.id).unwrap_or(0) / CARDS;
    }

    pub fn view(&self) -> Option<panel::Shown<'_>> {
        let edit = self.editing.as_ref().map(|e| {
            let Editing { picked, over, quieter, sure, .. } = *e;
            Edit { bands: &self.curve.bands, picked, alone: &e.alone, over, naming: e.naming.as_deref(), whole: e.whole, quieter, sure }
        });
        (!self.output.is_empty()).then(|| panel::Shown {
            lit: self.lit.value(),
            on: self.on,
            chosen: self.curve.id,
            name: &self.curve.name,
            curve: &self.drawn.now,
            cards: &self.cards,
            page: self.page,
            edit,
        })
    }

    pub fn editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn naming(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| e.naming.is_some())
    }

    pub fn is_active(&self) -> bool {
        self.lit.is_active() || self.drawn.way.is_active()
    }

    /// Writes down what was changed, if anything.
    pub fn save(&mut self) {
        self.kept.save();
    }

    /// Nothing is pulled at any more.
    pub fn let_go(&mut self) {
        if let Some(e) = &mut self.editing {
            e.held = None;
        }
        self.save();
    }

    /// The pointer is on something else.
    pub fn pointed_at(&mut self, target: Option<Target>) {
        if let Some(e) = &mut self.editing {
            e.sure = false;
            if target != Some(EqAct::Graph.into()) && e.held.is_none() {
                e.over = None;
            }
        }
    }

    /// Begins to change the curve that is chosen, or with `new` one that is
    /// flat. One that comes with xiq stays as it is: the user gets their own.
    fn edit(&mut self, new: bool) {
        let mut instead_of = None;
        if new || !self.curve.own() {
            let Some(id) = self.kept.add((!new).then_some(&self.curve)) else { return };
            let was = (self.on, self.curve.id);
            self.kept.pick(&self.output, id);
            instead_of = self.kept.curve(id).map(|c| (was, c));
        } else {
            self.kept.turn(&self.output, true);
        }
        let output = self.output.clone();
        self.show(&output, false);
        let highest = |a: &usize, b: &usize| self.curve.bands[*a].db.abs().total_cmp(&self.curve.bands[*b].db.abs());
        let picked = (0..BANDS).rev().max_by(highest).unwrap_or(0);
        self.editing = Some(Editing { instead_of, picked, alone: Default::default(), over: None, quieter: 0.0, held: None, naming: None, whole: false, sure: false });
        self.changed();
    }

    /// What is told of the curve that is changed follows it.
    fn changed(&mut self) {
        if let Some(e) = &mut self.editing {
            e.alone = Arc::new(eq::band_curve(e.picked, self.curve.bands[e.picked], TONES));
            e.quieter = eq::quieter(&self.curve.bands);
        }
    }

    fn change(&mut self, how: impl FnOnce(&mut eq::Bands)) {
        self.kept.change(self.curve.id, how);
        let output = self.output.clone();
        self.show(&output, false);
        self.changed();
    }

    fn change_picked(&mut self, how: impl FnOnce(Band) -> Band) {
        let Some(i) = self.editing.as_ref().map(|e| e.picked) else { return };
        self.change(|bands| bands[i] = how(bands[i]));
    }

    fn name(&mut self) {
        if let Some(name) = self.editing.as_mut().and_then(|e| e.naming.take()) {
            self.kept.rename(self.curve.id, &name);
            let output = self.output.clone();
            self.show(&output, false);
        }
    }

    /// Back to the curves to choose from.
    fn done(&mut self) {
        self.name();
        let Some(e) = self.editing.take() else { return };
        if let Some(((on, was), _)) = e.instead_of.filter(|(_, as_begun)| *as_begun == self.curve) {
            self.kept.delete(self.curve.id);
            self.play(on, was);
        }
        self.dealt();
    }

    fn delete(&mut self) {
        let Some(e) = self.editing.take() else { return };
        self.kept.delete(self.curve.id);
        if let Some(((on, was), _)) = e.instead_of {
            self.play(on, was);
        }
        self.dealt();
    }

    fn play(&mut self, on: bool, curve: u32) {
        self.kept.pick(&self.output, curve);
        self.kept.turn(&self.output, on);
    }

    fn dealt(&mut self) {
        self.kept.save();
        self.deal();
        let output = self.output.clone();
        self.show(&output, false);
        self.turn_to_chosen();
    }
}

impl AppState {
    /// Per frame: it shows what the output plays that is the default now.
    pub(super) fn step_eq(&mut self, dt: f32) -> bool {
        if !self.popup_open(Popup::Sound) {
            self.eq_done();
        }
        let unseen = self.sys_ext.value() < 0.001;
        if self.popup_open(Popup::Sound) && !(self.eq.editing() && self.sys_snap.sink != self.eq.output) {
            // (Which output plays may be told only once it is open.)
            let first = unseen || self.eq.output.is_empty();
            if self.eq.show(&self.sys_snap.sink, first) {
                self.dirty_drop(Kind::Sys);
            }
            if first {
                self.eq.turn_to_chosen();
            }
        }
        [self.eq.lit.step(dt), self.eq.drawn.step(dt)].contains(&true)
    }

    pub(super) fn eq_press(&mut self, act: EqAct, track: Rect, x: f64) {
        let y = self.pointer.map_or(0.0, |p| p.y);
        let output = self.eq.output.clone();
        // A name that is typed is done with once something else is pressed.
        if act != EqAct::Name {
            self.eq.name();
        }
        match act {
            EqAct::On => self.eq.kept.turn(&output, !self.eq.on),
            EqAct::Pick(id) => self.eq.kept.pick(&output, id),
            EqAct::More => self.eq.page = (self.eq.page + 1) % panel::pages(self.eq.cards.len()),
            EqAct::Edit => self.eq.edit(false),
            EqAct::New => self.eq.edit(true),
            EqAct::Done => self.eq.done(),
            EqAct::Flat => self.eq.change(|bands| bands.iter_mut().for_each(|b| b.db = 0.0)),
            EqAct::Name => {
                let name = self.eq.curve.name.clone();
                if let Some(e) = &mut self.eq.editing {
                    // (A second click is for changing a letter of it.)
                    e.whole = e.naming.is_none();
                    e.naming.get_or_insert(name);
                }
            }
            EqAct::Delete => match &mut self.eq.editing {
                Some(e) if !e.sure => e.sure = true,
                _ => self.eq.delete(),
            },
            EqAct::Graph => {
                self.eq_pick(track, (x, y));
                let bands = self.eq.curve.bands;
                if let Some(e) = &mut self.eq.editing {
                    e.held = Some((bands[e.picked], (x, y)));
                }
            }
            EqAct::Width => {}
        }
        if matches!(act, EqAct::Graph | EqAct::Width) {
            self.drag = Some(Drag { target: act.into(), track, press_x: x, dragged: true, left: true });
        }
        // (A band goes nowhere until the pointer does.)
        if act == EqAct::Width {
            self.eq_drag(act, track, (x, y));
        }
        self.dirty_drop(Kind::Sys);
        self.dirty();
    }

    /// The band nearest to that place is the one that is changed.
    fn eq_pick(&mut self, plot: Rect, at: (f64, f64)) {
        let nearest = panel::nearest(plot, &self.eq.curve.bands, (at.0 as f32, at.1 as f32));
        if let Some(e) = &mut self.eq.editing {
            (e.picked, e.over) = (nearest, Some(nearest));
        }
        self.eq.changed();
        self.dirty_drop(Kind::Sys);
    }

    /// A right click on a band: it changes nothing any more.
    pub(super) fn eq_flatten(&mut self, plot: Rect) {
        if let Some(p) = self.pointer.filter(|_| self.eq.editing()) {
            self.eq_pick(plot, (p.x, p.y));
            self.eq.change_picked(|band| Band { db: 0.0, ..band });
        }
    }

    pub(super) fn eq_drag(&mut self, act: EqAct, track: Rect, (x, y): (f64, f64)) {
        match (act, self.eq.editing.as_ref().and_then(|e| e.held)) {
            (EqAct::Width, _) => self.eq.change_picked(|band| Band { q: panel::width_at(slider_frac(track, x)), ..band }),
            (EqAct::Graph, Some((was, from))) => {
                let by = ((x - from.0) as f32, (y - from.1) as f32);
                self.eq.change_picked(|_| panel::pulled(track, was, by));
            }
            _ => return,
        }
        self.dirty_drop(Kind::Sys);
    }

    /// The pointer moved: the band it would pull at shows.
    pub(super) fn eq_over(&mut self) {
        let held = self.drag.is_some_and(|d| matches!(d.target, Target::Eq(_)));
        let Some((p, hit)) = self.pointer.zip(self.hit_at()).filter(|(_, h)| self.eq.editing() && !held && h.target == EqAct::Graph.into()) else { return };
        let nearest = Some(panel::nearest(hit.track, &self.eq.curve.bands, (p.x as f32, p.y as f32)));
        if let Some(e) = self.eq.editing.as_mut().filter(|e| e.over != nearest) {
            e.over = nearest;
            self.dirty_drop(Kind::Sys);
        }
    }

    /// Up makes the band under the pointer, or the one that is picked, wider.
    pub(super) fn eq_wheel(&mut self, down: i32) {
        if let Some(e) = self.eq.editing.as_mut().filter(|_| down != 0) {
            if let Some(over) = e.over.filter(|_| e.held.is_none()) {
                e.picked = over;
            }
            self.eq.change_picked(|band| Band { q: band.q * WIDER.powi(down), ..band });
            self.dirty_drop(Kind::Sys);
        }
    }

    pub(super) fn eq_key(&mut self, key: Key) {
        let Some(e) = &mut self.eq.editing else { return };
        let whole = std::mem::take(&mut e.whole);
        if let (true, Some(name), Key::Text(_) | Key::Backspace) = (whole, &mut e.naming, &key) {
            name.clear();
        }
        match (&mut e.naming, key) {
            (Some(name), Key::Text(t)) if name.chars().count() + t.chars().count() <= LETTERS => name.push_str(&t),
            (Some(name), Key::Backspace) => drop(name.pop()),
            (Some(name), Key::BackWord | Key::BackAll) => name.clear(),
            (Some(_), Key::Enter) => self.eq.name(),
            (naming @ Some(_), Key::Escape) => *naming = None,
            (None, Key::Enter | Key::Escape) => return self.eq_done(),
            _ => return,
        }
        self.dirty_drop(Kind::Sys);
        self.dirty();
    }

    /// The keyboard went elsewhere: the name is what was typed.
    pub(super) fn eq_named(&mut self) {
        if self.eq.naming() {
            self.eq.name();
            self.dirty_drop(Kind::Sys);
        }
    }

    /// Nothing is changed any more.
    pub(super) fn eq_done(&mut self) {
        if self.eq.editing() {
            if self.drag.is_some_and(|d| matches!(d.target, Target::Eq(_))) {
                self.drag = None;
            }
            self.eq.done();
            self.dirty_drop(Kind::Sys);
            self.dirty();
        }
    }
}

#[cfg(test)]
#[path = "equalizer_tests.rs"]
mod tests;
