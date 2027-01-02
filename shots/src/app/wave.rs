//! The wand in the hand. A click chooses what is alike there, one more in the same place the whole of
//! what that belongs to, and painting over a thing all of it. What is touched next goes on with that,
//! and how far the last touch reached can still be slid. What a click would take is seen before.

use std::sync::Arc;

use qxtui::core::Ui;

use super::hand::Hand;
use super::tools::{Tool, WAND};
use super::touch::{How, with};
use super::{Msg, Shots};
use crate::base::Base;
use crate::history::Doc;
use crate::layers::Kind;
use crate::letters::Letters;
use crate::mask::{Bits, Held, Map, Mask, Piece};
use crate::rim::{along_edge, fitted};
use crate::scene::merged;
use crate::thing::{is_ground, less, thing};
use crate::view::At;
use crate::wand::{Reach, Sight, level, slid};

/// How many of the last ones it still knows how they came about.
const MANY: usize = 6;
/// How far the hand goes until it paints over something, and from there to the next place, in pixels
/// of the screen.
const PAINTS: f32 = 6.0;
const STEP: f32 = 3.0;
/// How far apart two places are at most that are the same to one who clicks, and to one who only looks.
const SAME: f32 = 10.0;
const STILL: f32 = 1.5;
/// Up to how high an edge what lies around a touch is surely the same: one that is hardly seen.
const SURELY: u16 = 45;
/// What part of the picture is near to what is taken away.
const NEARBY: usize = 20;
/// How wide the edge of something is that is not sharp, in pixels of what it sees.
const RIM: usize = 6;
/// How much is taken for a thing at the most, by how much more a colour may be one of what is around it.
const LEANS: f32 = 3.0;

/// What is meant by a touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// What is alike there.
    Click,
    /// More of what the one before found.
    Again,
    /// All of what it goes over.
    Way,
}

/// It touches the picture.
#[derive(Clone)]
struct Touch {
    way: Vec<At>,
    how: How,
    by: By,
}

/// What one of them found.
#[derive(Clone)]
struct Found {
    of: Arc<Vec<bool>>,
    /// How it gets to all other places, and how far it went, where it went by that.
    reach: Option<(Arc<Reach>, u16)>,
    slid: i16,
}

/// Some touches, one after the other.
#[derive(Clone)]
struct Touches {
    sight: Arc<Sight>,
    /// What was chosen before, and what the piece that comes of them does with that.
    before: Option<Held<Mask>>,
    how: How,
    of: Vec<Touch>,
    /// That piece without what the last one found. Nothing where that is the first.
    was: Arc<Vec<bool>>,
    /// What the last one goes on from, if it is another click.
    from: Option<Found>,
}

/// How it reaches: as far as it is slid to, or else as far as it finds right.
#[derive(Clone, Copy)]
struct Reaches {
    slid: Option<i16>,
    everywhere: bool,
    /// How soft the edge is made, in pixels.
    edge: f32,
}

/// What came of some touches.
struct Chain {
    by: Touches,
    piece: Arc<Vec<bool>>,
    /// What the last of them found.
    found: Found,
    pick: Option<Held<Mask>>,
}

/// What is to be found out.
#[derive(Clone)]
enum Asks {
    /// One more touch, maybe after others.
    Touch(Touch, Option<Arc<Chain>>),
    /// The last one once more, as it reaches another way.
    Reach(Arc<Chain>),
}

/// What a click would take where the pointer is.
struct Ahead {
    at: At,
    how: How,
    /// What is chosen as long as that is so.
    pick: Option<Held<Mask>>,
    chain: Option<Arc<Chain>>,
    /// What it is that would be there, or not be there any more.
    new: Option<Held<Mask>>,
}

struct Now {
    nth: u32,
    asks: Asks,
    /// What was chosen as it began, and is chosen as far as it got.
    before: Option<Held<Mask>>,
    shown: Option<Held<Mask>>,
    /// It is a step of its own, which was not taken yet.
    is_new: bool,
    /// The button is still down: it may yet become a thing that is painted over.
    is_held: bool,
    ready: Option<Arc<Chain>>,
}

/// What one looks at, and what came of it.
struct Known {
    doc: Doc,
    of: Option<usize>,
    /// `None` where there is nothing.
    sight: Option<Arc<Sight>>,
}

#[derive(Default)]
pub struct Waves {
    known: Option<Known>,
    now: Option<Now>,
    nth: u32,
    wants: bool,
    is_busy: bool,
    /// Where the pointer is, as long as nobody looked what is there, and the same after.
    points: Option<(At, How)>,
    ahead: Option<Ahead>,
    /// What was chosen with it, and how that came about, the last one last.
    chains: Vec<(Option<Held<Mask>>, Arc<Chain>)>,
}

/// What the wand found out.
pub struct Waved {
    known: Option<Known>,
    /// Which one it is the answer to, or what a click would take.
    of: Result<u32, Ahead>,
    chain: Option<Arc<Chain>>,
}

/// What the wand looks at: the layer that is chosen, or else all that is seen.
fn looked_at(
    base: &Arc<Base>,
    doc: &Doc,
    fonts: Option<&Letters>,
    chosen: Option<usize>,
) -> Option<Sight> {
    let photo = || Sight::new(Arc::clone(base), doc.shape.lies(base.size()).back);
    let seen: Vec<usize> = (0..doc.layers.len()).filter(|nth| doc.is_seen(*nth)).collect();
    match chosen.and_then(|nth| doc.layers.get(nth)).map(|layer| &layer.kind) {
        Some(Kind::Photo) => return Some(photo()),
        Some(Kind::Placed(placed)) => {
            return Some(Sight::new(Arc::clone(&placed.base), placed.map().back()?));
        }
        _ => {}
    }
    if let [only] = seen[..]
        && doc.layers[only].kind == Kind::Photo
        && doc.layers[only].has_mask().is_none()
    {
        return Some(photo());
    }
    let (all, lies) = merged(base, doc, fonts, &seen)?;
    let [x, y] = [0, 1].map(|side| all.size()[side] / 2.0 - lies[side]);
    Some(Sight::new(all, Map::shift([x, y])))
}

impl Touches {
    /// One more, after others where it belongs to them: what takes away is not one of those that add to
    /// something else that was there, nor the other way round.
    fn with(
        sight: &Arc<Sight>,
        touch: &Touch,
        after: Option<&Chain>,
        before: &Option<Held<Mask>>,
    ) -> Self {
        let belongs = |chain: &&Chain| {
            Arc::ptr_eq(&chain.by.sight, sight)
                && match chain.by.how {
                    _ if touch.by == By::Again => true,
                    How::Only => touch.how != How::Only,
                    how => how == touch.how,
                }
        };
        match after.filter(belongs) {
            Some(chain) => {
                let mut touches = chain.by.clone();
                match touch.by {
                    By::Again => touches.from = Some(chain.found.clone()),
                    _ => {
                        (touches.was, touches.from) = (Arc::clone(&chain.piece), None);
                        touches.give_way(touch);
                    }
                }
                touches.of.push(touch.clone());
                touches
            }
            None => Self {
                sight: Arc::clone(sight),
                before: before.clone(),
                how: touch.how,
                of: vec![touch.clone()],
                was: Arc::default(),
                from: None,
            },
        }
    }

    /// The last touch is the one that is meant: what lies around it is no longer on the other side, where
    /// one before had it so.
    fn give_way(&mut self, last: &Touch) {
        let is_more = self.is_more(last);
        if self.of.iter().all(|touch| self.is_more(touch) == is_more) {
            return;
        }
        let sight = Arc::clone(&self.sight);
        let from = sight.along(&last.way);
        if from.is_empty() {
            return;
        }
        let reach = sight.reach(&from);
        let to = reach.best().min(SURELY);
        let stays = |at: &At| sight.pixel(*at).is_none_or(|nth| reach.of[nth] > to);
        let was = std::mem::take(&mut self.of);
        for touch in was {
            if self.is_more(&touch) == is_more {
                self.of.push(touch);
                continue;
            }
            let way = sight.finely(&touch.way);
            let parts = way.split(|at| !stays(at)).filter(|part| !part.is_empty());
            self.of.extend(parts.map(|part| Touch { way: part.to_vec(), ..touch.clone() }));
        }
    }

    /// Whether the piece gets larger by a touch.
    fn is_more(&self, touch: &Touch) -> bool {
        self.how == How::Takes || touch.how != How::Takes
    }

    fn ways(&self, is_more: bool) -> Vec<Vec<At>> {
        let of = self.of.iter().filter(|touch| self.is_more(touch) == is_more);
        of.map(|touch| touch.way.clone()).collect()
    }

    /// Takes its time. `None` where the last of them is on nothing, or finds nothing more. `found` is
    /// what it found before, where only how it reaches is another.
    fn led(self, reaches: Reaches, found: Option<&Found>) -> Option<Chain> {
        let last = self.of.last()?;
        let leans = (f32::from(reaches.slid.unwrap_or(50)) - 50.0) / 50.0 * LEANS;
        let by_cut = |of| Found { of: Arc::new(of), reach: None, slid: reaches.slid.unwrap_or(50) };
        if self.of.iter().all(|touch| touch.by == By::Way) && !self.ways(true).is_empty() {
            // all at once: of each it is known what it is not
            let ways = [&*self.ways(true), &self.ways(false)];
            let found = thing(&self.sight, ways, &[], leans)?;
            return Some(self.fitted(found.clone(), by_cut(found), reaches.edge));
        }
        let (is_more, sight) = (self.is_more(last), &self.sight);
        let against = self.ways(!is_more);
        let reach = found.and_then(|found| found.reach.as_ref()).map(|(reach, _)| reach);
        let around = || {
            let from = sight.along(&last.way);
            sight.nearest(&sight.reach(&from), &from, sight.w.max(sight.h) / NEARBY)
        };
        let less = |gone: &[bool]| less(sight, &self.was, gone, leans);
        let is_less = !is_more && !self.was.is_empty();
        // its rim goes with it: a ring of it is nothing one wants to keep
        let whole = |found: Found| match is_less {
            true => {
                let (rim, more) = (along_edge(&found.of, sight.w, RIM), less(&found.of));
                let is_gone = |nth: usize| found.of[nth] || rim[nth] && more[nth];
                let of = (0..rim.len()).map(is_gone).collect();
                Found { of: Arc::new(of), ..found }
            }
            false => found,
        };
        let found = match (last.by, reach, &self.from) {
            (By::Way, ..) if is_less => by_cut(less(&around())),
            (By::Way, ..) => {
                let ways = [std::slice::from_ref(&last.way), &against];
                by_cut(thing(sight, ways, &[], leans)?)
            }
            (By::Again, None, Some(from)) => {
                let next = from.reach.as_ref().filter(|_| reaches.slid.is_none());
                let next = next.filter(|_| is_ground(sight, &from.of));
                match next.and_then(|(reach, level)| Some((reach, reach.next(*level)?))) {
                    // around a thing there is mostly more that ends as clearly
                    Some((reach, level)) => self.reached(reach, level, reaches),
                    None => {
                        let has = match is_more && !self.was.is_empty() {
                            true => &either(&self.was, &from.of),
                            false => &*from.of,
                        };
                        let many = |of: &[bool]| of.iter().filter(|is_in| **is_in).count();
                        let found = match is_less {
                            true => less(&from.of),
                            false => thing(sight, [&[], &against], has, leans)?,
                        };
                        if reaches.slid.is_none() && many(&found) * 200 < many(has) * 201 {
                            return None;
                        }
                        by_cut(found)
                    }
                }
            }
            (_, Some(reach), _) => {
                let to = reaches.slid.map_or_else(|| reach.best(), level);
                whole(self.reached(reach, to, reaches))
            }
            // it is known already that there is no clear end to that
            (By::Click, None, _) if is_less && reaches.slid.is_some() => by_cut(less(&around())),
            _ => {
                let from = sight.along(&last.way);
                if from.is_empty() {
                    return None;
                }
                let other: Vec<usize> = against.iter().flat_map(|way| sight.along(way)).collect();
                let reach = sight.reach(&from);
                if is_less && !reach.ends_at(reach.best()) {
                    // rather too little of it than half of what was chosen
                    let gone = by_cut(less(&around()));
                    return Some(self.parted(gone, is_more, reaches));
                }
                let reach = match other.is_empty() {
                    true => reach,
                    false => reach.against(&sight.reach(&other)),
                };
                // where both are known, what is meant and what is not, it ends between them at the latest
                let to = reaches.slid.map_or_else(|| reach.best(), level);
                whole(self.reached(&Arc::new(reach), to, reaches))
            }
        };
        Some(self.parted(found, is_more, reaches))
    }

    /// With what the last one found, or without it.
    fn parted(self, found: Found, is_more: bool, reaches: Reaches) -> Chain {
        let piece = match (self.was.is_empty(), is_more) {
            (true, _) => found.of.to_vec(),
            (_, true) => either(&self.was, &found.of),
            (_, false) => without(&self.was, &found.of),
        };
        self.fitted(piece, found, reaches.edge)
    }

    /// All that is got to up to a level.
    fn reached(&self, reach: &Arc<Reach>, to: u16, reaches: Reaches) -> Found {
        let mut of = match reaches.everywhere {
            true => self.sight.everywhere(reach, to),
            false => self.sight.piece(reach, to),
        };
        self.sight.filled(&mut of, reach, to);
        Found {
            of: Arc::new(of),
            reach: Some((Arc::clone(reach), to)),
            slid: reaches.slid.unwrap_or_else(|| slid(to)),
        }
    }

    fn fitted(self, piece: Vec<bool>, found: Found, edge: f32) -> Chain {
        let pick = match fitted(&self.sight, &piece) {
            Some((bits, at)) => {
                let map = self.sight.map.then(&Map::shift(at.map(|v| -v)));
                let piece = Piece::Alike(Held::new(bits), map, true);
                Some(Held::new(with(self.before.as_deref(), self.how, edge, piece)))
            }
            None => self.before.clone().filter(|_| self.how != How::Only),
        };
        Chain { by: self, piece: Arc::new(piece), found, pick }
    }
}

fn either(a: &[bool], b: &[bool]) -> Vec<bool> {
    a.iter().zip(b).map(|(a, b)| *a || *b).collect()
}

fn without(a: &[bool], b: &[bool]) -> Vec<bool> {
    a.iter().zip(b).map(|(a, b)| *a && !b).collect()
}

/// The same without what is no wider than a line: where an edge was found a little further out.
fn broad(of: &[bool], w: usize) -> Vec<bool> {
    let mut out = vec![false; of.len()];
    for nth in (w..of.len().saturating_sub(w)).filter(|nth| (1..w - 1).contains(&(nth % w))) {
        let rows = [nth - w, nth, nth + w].map(|nth| nth - 1..nth + 2);
        if rows.iter().all(|row| of[row.clone()].iter().all(|is_in| *is_in)) {
            rows.into_iter().for_each(|row| out[row].fill(true));
        }
    }
    out
}

impl Chain {
    /// What is chosen by it, or not any more, that was there `after` others, or was not. Only as fine as
    /// the wand sees.
    fn differs(&self, after: Option<&Chain>) -> Option<Held<Mask>> {
        let (sight, takes) = (&self.by.sight, self.by.of.last()?.how == How::Takes);
        let after = after.filter(|after| Arc::ptr_eq(&after.by.sight, sight));
        let new = match after.filter(|_| self.by.of.len() > 1) {
            Some(after) if takes => broad(&without(&after.piece, &self.piece), sight.w),
            Some(after) => broad(&without(&self.piece, &after.piece), sight.w),
            None => self.piece.to_vec(),
        };
        let of: Vec<u8> = new.into_iter().map(|is_in| if is_in { 255 } else { 0 }).collect();
        let bits = Bits { w: sight.w, h: sight.h, of };
        let map = sight.map.then(&Map::of(|at| at.map(|v| v / sight.wide)));
        let mut mask = Mask::plain(false);
        mask.of.push(Piece::Alike(Held::new(bits), map, true));
        Some(Held::new(mask))
    }
}

impl Waves {
    /// How what is chosen came about, as long as that is still it.
    fn chain(&self, pick: &Option<Held<Mask>>) -> Option<&Arc<Chain>> {
        pick.as_ref()?;
        self.chains.iter().rev().find(|(of, _)| of == pick).map(|(_, chain)| chain)
    }

    fn ask(&mut self, now: Now) {
        self.nth += 1;
        (self.now, self.wants) = (Some(Now { nth: self.nth, ..now }), true);
    }

    fn keep(&mut self, pick: Option<Held<Mask>>, chain: Arc<Chain>) {
        if self.chains.len() == MANY {
            self.chains.remove(0);
        }
        self.chains.push((pick, chain));
    }

    /// The same is chosen with another edge.
    pub fn follow(&mut self, was: &Option<Held<Mask>>, now: &Option<Held<Mask>>) {
        if let Some(chain) = self.chain(was).cloned() {
            self.keep(now.clone(), chain);
        }
    }

    /// What a touch at a place asks for: where the last one was, it is for more of that.
    fn asks(&self, at: At, how: How, pick: &Option<Held<Mask>>, scale: f32) -> Asks {
        let after = self.chain(pick).cloned();
        let last = after.as_ref().and_then(|chain| chain.by.of.last());
        let is_again = last.is_some_and(|last| {
            (last.how == How::Takes) == (how == How::Takes)
                && last.way.last().is_some_and(|was| far(*was, at) * scale <= SAME)
        });
        let (by, how) = match last {
            Some(last) if is_again => (By::Again, last.how),
            _ => (By::Click, how),
        };
        Asks::Touch(Touch { way: vec![at], how, by }, after)
    }

    /// The way that is painted over a thing right now, and whether that is taken away.
    fn trail(&self) -> Option<(Vec<At>, bool)> {
        match self.now.as_ref().filter(|now| now.is_held).map(|now| &now.asks) {
            Some(Asks::Touch(touch, _)) if touch.by == By::Way => {
                Some((touch.way.clone(), touch.how == How::Takes))
            }
            _ => None,
        }
    }
}

fn far(a: At, b: At) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Shots {
    /// The wand is what is in the hand.
    pub fn has_wand(&self) -> bool {
        self.tool == Tool::Select && self.by == WAND
    }

    /// Whether how far it reached can still be slid.
    pub fn can_reach(&self) -> bool {
        self.has_wand() && self.waves.chain(&self.history.now.pick).is_some()
    }

    pub fn trail(&self) -> Option<(Vec<At>, bool)> {
        self.waves.trail()
    }

    /// What a click would take or take away where the pointer is, as far as that is known.
    pub fn ahead(&self) -> Option<(Held<Mask>, bool)> {
        let is_free = match self.hand {
            None => true,
            Some(Hand::Waves) => self.trail().is_none(),
            Some(_) => false,
        };
        let known = self.waves.known.as_ref().filter(|known| self.is_known(known));
        let ahead = self.waves.ahead.as_ref().filter(|ahead| {
            is_free && self.has_wand() && known.is_some() && ahead.pick == self.history.now.pick
        })?;
        Some((ahead.new.clone()?, ahead.how == How::Takes))
    }

    /// The pointer is somewhere, or nowhere.
    pub fn wand_points(&mut self, at: Option<(At, How)>) {
        match at {
            _ if !self.has_wand() => {}
            Some(_) => self.waves.points = at,
            None => (self.waves.points, self.waves.ahead) = (None, None),
        }
    }

    pub fn press_wand(&mut self, at: At, how: How) {
        let pick = self.history.now.pick.clone();
        let asks = self.waves.asks(at, how, &pick, self.view.scale);
        self.waves.ask(Now {
            nth: 0,
            asks,
            before: pick.clone(),
            shown: pick,
            is_new: true,
            is_held: true,
            ready: None,
        });
        self.hand = Some(Hand::Waves);
    }

    /// The wand goes on over the picture.
    pub fn wave_to(&mut self, at: At) {
        let scale = self.view.scale;
        let Some(now) = &mut self.waves.now else { return };
        let Asks::Touch(touch, _) = &mut now.asks else { return };
        let least = if touch.by == By::Way { STEP } else { PAINTS };
        if touch.way.last().is_none_or(|last| far(at, *last) * scale >= least) {
            touch.way.push(at);
            (touch.by, now.ready, self.waves.wants) = (By::Way, None, true);
        }
    }

    pub fn let_wand_go(&mut self) {
        let Some(now) = &mut self.waves.now else { return };
        now.is_held = false;
        if let Asks::Touch(touch, _) = &now.asks {
            self.waves.points = touch.way.last().map(|at| (*at, touch.how));
        }
        if let Some(chain) = now.ready.take() {
            self.take_piece(chain);
        }
    }

    /// What goes on with it never was.
    pub fn let_wand_be(&mut self) {
        if let Some(now) = self.waves.now.take()
            && !now.is_new
            && self.history.now.pick == now.shown
        {
            self.history.back();
        }
    }

    /// Has the last touch reach another way.
    pub fn reach_again(&mut self) {
        let pick = self.history.now.pick.clone();
        if let Some(chain) = self.waves.chain(&pick).cloned() {
            self.waves.ask(Now {
                nth: 0,
                asks: Asks::Reach(chain),
                before: pick.clone(),
                shown: pick,
                is_new: false,
                is_held: false,
                ready: None,
            });
        }
    }

    fn is_known(&self, known: &Known) -> bool {
        known.of == self.chosen && known.doc.is_like(&self.history.now)
    }

    /// Whether a click was looked at before it came. Answers what it takes then.
    fn was_ahead(&self) -> Option<Option<Arc<Chain>>> {
        let now = self.waves.now.as_ref().filter(|_| self.waves.wants)?;
        let (Asks::Touch(touch, _), Some(ahead)) = (&now.asks, &self.waves.ahead) else {
            return None;
        };
        let is_it = touch.by != By::Way
            && touch.how == ahead.how
            && now.before == ahead.pick
            && far(touch.way[0], ahead.at) * self.view.scale <= STILL;
        is_it.then(|| ahead.chain.clone())
    }

    /// Finds out what was asked for last, or else what a click would take, and looks at the picture
    /// ahead of the first touch. One thing at a time: what was asked meanwhile comes after.
    pub fn wave(&mut self, ui: &mut Ui<Self>) {
        if !self.has_wand() {
            if self.waves.known.is_some() && !self.waves.is_busy {
                self.waves = Waves { nth: self.waves.nth + 1, ..Waves::default() };
            }
            return;
        }
        let Ok(base) = &self.base else { return };
        let known = self.waves.known.as_ref().filter(|known| self.is_known(known));
        let sight = known.map(|known| known.sight.clone());
        if self.waves.is_busy {
            return;
        }
        if sight.is_none() {
            self.waves.ahead = None;
        }
        if let Some(chain) = self.was_ahead() {
            self.waves.wants = false;
            let nth = self.waves.nth;
            return self.has_found(nth, chain);
        }
        let pick = self.history.now.pick.clone();
        let (asks, points) = match (&self.waves.now, self.waves.points) {
            (Some(now), _) if self.waves.wants => {
                (Some((now.asks.clone(), now.before.clone())), None)
            }
            (_, Some((at, how))) if self.hand.is_none() => {
                let asks = self.waves.asks(at, how, &pick, self.view.scale);
                (Some((asks, pick.clone())), Some((at, how)))
            }
            _ if sight.is_some() => return,
            _ => (None, None),
        };
        let (base, doc, fonts) = (Arc::clone(base), self.history.now.clone(), self.fonts.clone());
        let (nth, of) = (self.waves.nth, self.chosen);
        let (slid, edge) = (Some(self.alike), self.edge_wide());
        let everywhere = self.others[Tool::Select as usize];
        (self.waves.is_busy, self.waves.wants) = (true, false);
        if points.is_some() {
            self.waves.points = None;
        }
        ui.spawn(move |_| {
            let (known, sight) = match sight {
                Some(sight) => (None, sight),
                None => {
                    let sight = looked_at(&base, &doc, fonts.as_deref(), of).map(Arc::new);
                    (Some(Known { doc, of, sight: sight.clone() }), sight)
                }
            };
            let mut after = None;
            let chain = match asks {
                Some((Asks::Touch(touch, before_it), before)) => sight.and_then(|sight| {
                    let touches = Touches::with(&sight, &touch, before_it.as_deref(), &before);
                    after = before_it;
                    touches.led(Reaches { slid: None, everywhere, edge }, None)
                }),
                Some((Asks::Reach(chain), _)) => {
                    let reaches = Reaches { slid, everywhere, edge };
                    chain.by.clone().led(reaches, Some(&chain.found))
                }
                None => None,
            };
            let chain = chain.map(Arc::new);
            let of = match points {
                Some((at, how)) => {
                    let new = chain.as_ref().and_then(|chain| chain.differs(after.as_deref()));
                    Err(Ahead { at, how, pick, chain: chain.clone(), new })
                }
                None => Ok(nth),
            };
            Msg::Waved(Box::new(Waved { known, of, chain }))
        });
    }

    pub fn has_waved(&mut self, waved: Waved) {
        self.waves.is_busy = false;
        if waved.known.is_some() {
            self.waves.known = waved.known;
        }
        match waved.of {
            Ok(nth) => self.has_found(nth, waved.chain),
            Err(ahead) => self.waves.ahead = Some(ahead),
        }
    }

    fn has_found(&mut self, nth: u32, chain: Option<Arc<Chain>>) {
        let Some(now) = self.waves.now.as_mut().filter(|now| now.nth == nth) else { return };
        let by = match &now.asks {
            Asks::Touch(touch, _) => Some(touch.by),
            Asks::Reach(_) => None,
        };
        let Some(chain) = chain else {
            if by == Some(By::Again) {
                self.tell("That is all of it: Ctrl+Z goes back to less");
            }
            return;
        };
        match now.is_held {
            // what a click would take is not chosen for one who may be about to paint
            true if by != Some(By::Way) => now.ready = Some(chain),
            // that was still the click it began with
            true if chain.by.of.last().is_some_and(|touch| touch.by != By::Way) => {}
            _ => self.take_piece(chain),
        }
    }

    fn take_piece(&mut self, chain: Arc<Chain>) {
        let Some(now) = &mut self.waves.now else { return };
        if self.history.now.pick != now.shown {
            // something else was chosen meanwhile
            return;
        }
        let pick = chain.pick.clone();
        now.shown.clone_from(&pick);
        let is_new = std::mem::take(&mut now.is_new);
        if !matches!(now.asks, Asks::Reach(_)) {
            self.alike = chain.found.slid;
        }
        match is_new {
            true => _ = self.history.step(|doc| doc.pick.clone_from(&pick)),
            false => self.history.also(|doc| doc.pick.clone_from(&pick)),
        }
        self.waves.keep(pick, chain);
    }
}
