//! What the hand does on the picture: it draws, moves what is there, cuts out a piece, or moves the
//! picture itself. Places come in pixels of the room the picture is shown in.

use qxtui::core::Ui;

use super::lay::RATIOS;
use super::touch::{Handle, How};
use super::{EDGE, Shots, Tool};
use crate::layers::Kind;
use crate::marks::{Grip, Mark, What, corners, pull_corner};
use crate::mask::Map;
use crate::view::{Area, At, holds, ordered, sides};

/// How near one has to be to what one takes, in pixels of the screen.
pub const NEAR: f32 = 7.0;
/// What is smaller than that nobody meant to draw.
pub const SLIP: f32 = 5.0;

/// Where a piece is taken to change it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    /// From the first around.
    Corner(usize),
    Left,
    Right,
    Top,
    Foot,
    Inside,
}

/// What it has hold of. But for one they are places of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    /// It draws a mark, from there.
    Draws {
        nth: usize,
        from: At,
    },
    Pulls {
        nth: usize,
        grip: Grip,
        last: At,
        has_moved: bool,
    },
    /// It draws the piece that is kept.
    Cuts {
        from: At,
    },
    PullsCut {
        edge: Edge,
        last: At,
    },
    /// It goes over a layer, or over its mask, with a brush.
    Paints {
        nth: usize,
        on_mask: bool,
    },
    /// It draws a gradient, or the one that a mask is, from there.
    Fades {
        nth: usize,
        from: At,
        on_mask: bool,
    },
    /// One end of a gradient.
    PullsEnd {
        nth: usize,
        end: usize,
    },
    /// It chooses a piece of the picture.
    Picks {
        from: At,
        how: How,
    },
    /// The wand, which has all it knows to itself.
    Waves,
    /// It moves the line around what is chosen.
    MovesPick {
        last: At,
        has_moved: bool,
    },
    /// It moves the chosen layer.
    Carries {
        last: At,
        has_moved: bool,
    },
    /// It sizes it or turns it.
    Shapes {
        nth: usize,
        handle: Handle,
        from: At,
    },
    /// It pulls a corner of it, and that alone.
    PullsCorner {
        nth: usize,
        corner: usize,
        from: At,
        has_moved: bool,
    },
    /// It moves the picture: a place of the room.
    Moves {
        last: At,
    },
    /// As long as it is there the picture is seen as it was.
    LooksBack,
}

/// The keys that are held with it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
}

/// What is under the pointer, for its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Under {
    Nothing,
    Mark,
    /// There is a brush around the pointer already.
    Brush,
    Cut(Edge),
}

pub fn minus(a: At, b: At) -> At {
    [a[0] - b[0], a[1] - b[1]]
}

/// As wide as it is high, from a corner of it.
pub fn square(from: At, to: At) -> At {
    let by = minus(to, from);
    let side = by[0].abs().max(by[1].abs());
    [from[0] + side.copysign(by[0]), from[1] + side.copysign(by[1])]
}

/// Straight across, down, or right between them.
pub fn straight(from: At, to: At) -> At {
    let by = minus(to, from);
    let eighth = std::f32::consts::FRAC_PI_4;
    let angle = (by[1].atan2(by[0]) / eighth).round() * eighth;
    let long = by[0].hypot(by[1]);
    [from[0] + long * angle.cos(), from[1] + long * angle.sin()]
}

/// The area that begins at one place and goes towards another, so `wide` for its height, no further
/// than `all` does.
fn shaped(from: At, to: At, wide: f32, all: Area) -> Area {
    let by = minus(to, from);
    let room = [0, 1].map(|side| {
        if by[side] < 0.0 { from[side] - all[0][side] } else { all[1][side] - from[side] }
    });
    let w = by[0].abs().max(by[1].abs() * wide).min(room[0]).min(room[1] * wide);
    [from, [from[0] + w.copysign(by[0]), from[1] + (w / wide).copysign(by[1])]]
}

/// An area so large around a place, or beside it where `all` ends before.
fn placed(middle: At, size: At, all: Area) -> Area {
    let at = [0, 1].map(|side| {
        let most = (all[1][side] - size[side]).max(all[0][side]);
        (middle[side] - size[side] / 2.0).clamp(all[0][side], most)
    });
    [at, [at[0] + size[0], at[1] + size[1]]]
}

/// The same after the middle of one of its sides was pulled to a place.
fn by_side(area: Area, edge: Edge, at: At, wide: f32, all: Area) -> Area {
    let side = usize::from(matches!(edge, Edge::Top | Edge::Foot));
    let fixed = area[usize::from(matches!(edge, Edge::Left | Edge::Top))][side];
    let most = sides(all);
    // how much longer the other side is than this one
    let other = if side == 0 { 1.0 / wide } else { wide };
    let long = (at[side] - fixed).abs().min(most[1 - side] / other);
    let mut size = [long; 2];
    size[1 - side] = long * other;
    let mut middle = [0, 1].map(|side| (area[0][side] + area[1][side]) / 2.0);
    middle[side] = fixed + (long / 2.0).copysign(at[side] - fixed);
    placed(middle, size, all)
}

impl Shots {
    /// How wide a piece has to be for its height, where that is not free.
    fn ratio(&self) -> Option<f32> {
        let [w, h] = RATIOS[self.ratio].map(|side| side as f32);
        let wide = if self.stands { h / w } else { w / h };
        (self.ratio > 0).then_some(wide)
    }

    /// Has the piece be of another shape: as large as it is and where it is, as far as there is room.
    /// The same once more stands where it lay.
    pub fn fit_ratio(&mut self, nth: usize) {
        let size = sides(self.kept());
        self.stands = match nth == self.ratio {
            true => !self.stands,
            false => size[1] > size[0],
        };
        self.ratio = nth;
        let Some(wide) = self.ratio() else { return self.stands = false };
        let (kept, all) = (self.kept(), self.seen());
        let most = sides(all);
        let w = (size[0] * size[1] * wide).sqrt().min(most[0]).min(most[1] * wide);
        let middle = [0, 1].map(|side| (kept[0][side] + kept[1][side]) / 2.0);
        let cut = placed(middle, [w, w / wide], all);
        self.history.step(|doc| doc.cut = Some(cut));
    }

    pub fn near(&self) -> f32 {
        NEAR / self.view.scale
    }

    /// What one takes hold of there: the chosen mark before the others, then what lies above.
    pub fn grip(&self, at: At) -> Option<(usize, Grip)> {
        // there one writes over what was written, and would take it along
        let has_hold = self.tool.draws() || self.tool == Tool::Move;
        if matches!(self.tool, Tool::Pen | Tool::Marker) || !has_hold {
            return None;
        }
        let now = &self.history.now;
        let all = (0..now.layers.len()).rev();
        self.chosen.into_iter().chain(all).find_map(|nth| {
            let mark = now.mark(nth).filter(|_| now.is_seen(nth))?;
            // the ends of one that is not chosen are not shown
            let grip = mark.grip(at, self.near())?;
            Some((nth, if self.chosen == Some(nth) { grip } else { Grip::Whole }))
        })
    }

    fn edge(&self, at: At) -> Option<Edge> {
        let area @ [a, b] = self.kept();
        let near = self.near() * 1.4;
        let to = |corner: At| minus(corner, at).map(f32::abs);
        for (nth, corner) in corners(area).into_iter().enumerate() {
            let off = to(corner);
            if off[0].max(off[1]) <= near * 1.3 {
                return Some(Edge::Corner(nth));
            }
        }
        let along = |side: usize| (a[side]..=b[side]).contains(&at[side]);
        let beside = |edge: f32, side: usize| (at[side] - edge).abs() <= near && along(1 - side);
        match () {
            () if beside(a[0], 0) => Some(Edge::Left),
            () if beside(b[0], 0) => Some(Edge::Right),
            () if beside(a[1], 1) => Some(Edge::Top),
            () if beside(b[1], 1) => Some(Edge::Foot),
            () if self.history.now.cut.is_some() && holds(area, at) => Some(Edge::Inside),
            () => None,
        }
    }

    pub fn under(&self, shown: At) -> Under {
        let at = self.view.place(shown);
        if self.picks {
            return Under::Mark;
        }
        if self.tool == Tool::Cut {
            return self.edge(at).map_or(Under::Nothing, Under::Cut);
        }
        if self.tool.paints() {
            return Under::Brush;
        }
        let is_held = match self.tool {
            Tool::Move => {
                self.handle(at).is_some()
                    || self.picks_at(at)
                    || self.grip(at).is_some()
                    || self.free_at(at).is_some()
            }
            Tool::Select => self.picks_at(at),
            Tool::Fade => self.end_at(at).is_some(),
            _ => self.grip(at).is_some(),
        };
        if is_held { Under::Mark } else { Under::Nothing }
    }

    /// Takes hold of the picture itself.
    pub fn take_picture(&mut self, shown: At) {
        self.hand = Some(Hand::Moves { last: shown });
    }

    pub fn press(&mut self, shown: At, held: Held) {
        let at = self.view.place(shown);
        self.said = None;
        self.write_out();
        if self.base.is_err() {
            return;
        }
        if self.picks {
            if let Some(color) = self.color_at(at) {
                self.take_ink(color);
                self.keep_ink();
            }
            return;
        }
        if self.tool == Tool::Cut {
            self.history.begin();
            self.hand = Some(match self.edge(at) {
                Some(edge) => Hand::PullsCut { edge, last: at },
                None => Hand::Cuts { from: at },
            });
            return;
        }
        match self.tool {
            tool if tool.paints() => return self.press_brush(at, held),
            Tool::Select => return self.press_select(at, held),
            Tool::Fade => return self.press_fade(at),
            Tool::Move => return self.press_move(shown, at, held),
            tool if !tool.draws() => {
                self.hand = Some(Hand::LooksBack);
                self.looks_back = true;
                return;
            }
            _ => {}
        }
        if let Some((nth, grip)) = self.grip(at).filter(|_| !held.ctrl) {
            self.chosen = Some(nth);
            self.history.begin();
            self.hand = Some(Hand::Pulls { nth, grip, last: at, has_moved: false });
            return;
        }
        let over = self.over_which();
        self.chosen = over;
        let both = [at, at];
        let what = match self.tool {
            Tool::Arrow => What::Arrow(both),
            Tool::Line => What::Line(both),
            Tool::Box => What::Box(both),
            Tool::Oval => What::Oval(both),
            Tool::Pen | Tool::Marker => {
                What::Pen { way: vec![at], is_marker: self.tool == Tool::Marker }
            }
            Tool::Number => What::Number(at, self.next_number()),
            Tool::Blur => What::Blur(both),
            Tool::Spot => What::Spot(both),
            Tool::Zoom => What::Zoom { from: at, to: at },
            Tool::Text => return self.write_at(at),
            // these draw no mark
            _ => return,
        };
        self.history.begin();
        let is_other = self.others[self.tool as usize];
        let mark = Mark { what, color: self.lay_ink(), wide: self.width(), is_other };
        let nth = self.history.now.push(Kind::Mark(mark), over);
        self.chosen = None;
        self.hand = Some(Hand::Draws { nth, from: at });
    }

    pub fn moved(&mut self, shown: At, held: Held) {
        let at = self.view.place(shown);
        let Some(mut hand) = self.hand else {
            return self.wand_points(Some((at, self.how(held))));
        };
        match &mut hand {
            Hand::Draws { nth, from } => {
                let Some(mark) = self.history.now.mark_mut(*nth) else { return };
                match &mut mark.what {
                    What::Arrow(ends) | What::Line(ends) => {
                        ends[1] = if held.shift { straight(*from, at) } else { at };
                    }
                    What::Box(area) | What::Oval(area) | What::Blur(area) | What::Spot(area) => {
                        area[1] = if held.shift { square(*from, at) } else { at };
                    }
                    What::Number(place, _) => *place = at,
                    What::Zoom { to, .. } => *to = at,
                    What::Pen { way, .. } if held.shift => {
                        way.truncate(1);
                        way.push(straight(*from, at));
                    }
                    What::Pen { way, .. } => {
                        // places nearer than a pixel say nothing but that a hand shakes
                        let last = way.last().copied().unwrap_or(at);
                        let by = minus(at, last);
                        if by[0].hypot(by[1]) * self.view.scale >= 2.0 {
                            way.push(at);
                        }
                    }
                    What::Text { .. } => {}
                }
            }
            Hand::Pulls { nth, grip, last, has_moved } => {
                let by = minus(at, *last);
                if !*has_moved && by[0].hypot(by[1]) * self.view.scale < 3.0 {
                    return;
                }
                if let Some(mark) = self.history.now.mark_mut(*nth) {
                    mark.pull(*grip, at, by);
                }
                if *grip == Grip::Whole {
                    self.history.now.layers[*nth].carry_mask(&Map::shift(by));
                }
                (*last, *has_moved) = (at, true);
            }
            Hand::Cuts { from } => {
                let wide = if held.shift { Some(1.0) } else { self.ratio() };
                let area = match wide {
                    Some(wide) => shaped(*from, at, wide, self.seen()),
                    None => [*from, at],
                };
                let long = sides(area).map(|by| by.abs() * self.view.scale);
                // it is no piece before one sees that it is meant
                self.history.now.cut = match long[0].min(long[1]) >= SLIP {
                    true => Some(self.inside(area)),
                    false => self.history.before().and_then(|doc| doc.cut),
                };
            }
            Hand::PullsCut { edge, last } => {
                let by = minus(at, *last);
                let (mut area, all) = (self.kept(), self.seen());
                let wide = if held.shift { Some(1.0) } else { self.ratio() };
                match (*edge, wide) {
                    (Edge::Inside, _) => {}
                    (Edge::Corner(nth), Some(wide)) => {
                        area = shaped(corners(area)[(nth + 2) % 4], at, wide, all);
                    }
                    (edge, Some(wide)) => area = by_side(area, edge, at, wide, all),
                    (Edge::Corner(nth), None) => pull_corner(&mut area, nth, at),
                    (Edge::Left, None) => area[0][0] = at[0],
                    (Edge::Right, None) => area[1][0] = at[0],
                    (Edge::Top, None) => area[0][1] = at[1],
                    (Edge::Foot, None) => area[1][1] = at[1],
                }
                if *edge == Edge::Inside {
                    // it stays as large as it is
                    let by = [0, 1].map(|side| {
                        let least = all[0][side] - area[0][side];
                        by[side].clamp(least, (all[1][side] - area[1][side]).max(least))
                    });
                    area = area.map(|corner| [corner[0] + by[0], corner[1] + by[1]]);
                    self.history.now.cut = Some(area);
                    *last = [last[0] + by[0], last[1] + by[1]];
                    self.hand = Some(hand);
                    return;
                }
                let least = 8.0;
                let is_some = sides(ordered(area)).iter().all(|side| *side >= least);
                if is_some {
                    self.history.now.cut = Some(self.inside(area));
                    *last = at;
                }
            }
            Hand::Moves { last } => {
                let by = minus(shown, *last);
                let at = [0, 1].map(|side| self.view.at[side] - by[side] / self.view.scale);
                self.is_whole = false;
                self.view.at = at;
                self.look();
                *last = shown;
            }
            Hand::LooksBack => {}
            Hand::Paints { nth, on_mask } => self.paint(*nth, *on_mask, at),
            Hand::Fades { nth, from, on_mask } => {
                let to = if held.shift { straight(*from, at) } else { at };
                self.fade(*nth, *on_mask, [*from, to]);
            }
            Hand::PullsEnd { nth, end } => self.pull_end(*nth, *end, at),
            Hand::Picks { from, how } => self.pick_to(*from, at, *how, held.shift),
            Hand::Waves => self.wave_to(at),
            Hand::MovesPick { last, has_moved } => {
                self.carry_pick(minus(at, *last));
                (*last, *has_moved) = (at, true);
            }
            Hand::Carries { last, has_moved } => {
                let by = minus(at, *last);
                if !*has_moved && by[0].hypot(by[1]) * self.view.scale < 3.0 {
                    return;
                }
                self.carry(by);
                (*last, *has_moved) = (at, true);
            }
            Hand::PullsCorner { nth, corner, from, has_moved } => {
                let by = minus(at, *from);
                if *has_moved || by[0].hypot(by[1]) * self.view.scale >= 3.0 {
                    self.pull_corner_to(*nth, *corner, by);
                    *has_moved = true;
                }
            }
            Hand::Shapes { nth, handle, from } => {
                self.shape_to(*nth, *handle, [*from, at], held.shift);
            }
        }
        self.hand = Some(hand);
    }

    /// As much of it as there is a picture.
    fn inside(&self, area: Area) -> Area {
        let all = self.seen();
        ordered(area).map(|at| [0, 1].map(|side| at[side].clamp(all[0][side], all[1][side])))
    }

    pub fn let_go(&mut self, ui: &mut Ui<Self>) {
        let Some(hand) = self.hand.take() else { return };
        match hand {
            Hand::Draws { nth, .. } => {
                let least = SLIP / self.view.scale;
                if self.history.now.mark(nth).is_none_or(|mark| mark.is_slip(least)) {
                    return self.history.drop_it();
                }
                self.history.settle();
                // one that writes goes on beside what it wrote
                if !matches!(self.tool, Tool::Pen | Tool::Marker) {
                    self.chosen = Some(nth);
                }
            }
            Hand::Pulls { nth, has_moved, .. } => {
                self.history.settle();
                if !has_moved && self.tool == Tool::Text {
                    self.write_on(nth);
                }
            }
            Hand::Cuts { .. } | Hand::PullsCut { .. } => {
                // all of it is no piece
                if self.history.now.cut == Some(self.seen()) {
                    self.history.now.cut = None;
                }
                self.history.settle();
            }
            Hand::Moves { .. } => {}
            Hand::LooksBack => self.looks_back = false,
            Hand::Paints { nth, on_mask } => {
                if self.history.settle() && !on_mask {
                    self.has_painted(ui, nth);
                }
            }
            Hand::PullsEnd { .. } | Hand::Shapes { .. } => _ = self.history.settle(),
            Hand::Fades { nth, from, on_mask } => self.has_faded(nth, from, on_mask),
            Hand::Picks { how, .. } => self.has_picked(how),
            Hand::Waves => self.let_wand_go(),
            Hand::MovesPick { has_moved: true, .. } => _ = self.history.settle(),
            // a click lets go of what is chosen
            Hand::MovesPick { .. } => {
                self.history.drop_it();
                self.pick(None);
            }
            Hand::Carries { has_moved: true, .. } | Hand::PullsCorner { has_moved: true, .. } => {
                self.history.settle();
            }
            Hand::Carries { .. } | Hand::PullsCorner { .. } => self.put_back(),
        }
    }

    /// What goes on never was.
    pub fn let_it_be(&mut self) {
        match self.hand.take() {
            Some(Hand::LooksBack) => self.looks_back = false,
            Some(Hand::Waves) => self.let_wand_be(),
            Some(Hand::Moves { .. }) | None => {}
            Some(_) => self.put_back(),
        }
    }

    /// All is as it was before the hand took hold of it.
    fn put_back(&mut self) {
        let id = self.chosen.map(|_| self.layer().id);
        self.history.drop_it();
        self.chosen = id.and_then(|id| self.history.now.nth(id));
        self.on_mask &= self.chosen.is_some() && self.layer().mask.is_some();
    }

    /// Shows which colour the pointer is at, while one is to be taken.
    pub fn point(&mut self, shown: At) {
        if self.picks {
            self.spot = self.color_at(self.view.place(shown));
        }
    }

    /// Looks closer at what is under the pointer, or from further away.
    pub fn nearer(&mut self, by: f32, shown: At) {
        self.view = self.view.nearer(by, shown, self.seen(), self.room);
        let whole = self.whole();
        // far enough away it is all of it again
        self.is_whole = self.view.scale <= whole.scale && by < 1.0;
        self.look();
    }

    /// The room there is for it, in pixels. Answers whether that is another than before.
    pub fn has_room(&mut self, room: At) -> bool {
        let is_new = self.room != room && room.iter().all(|side| *side > 2.0 * EDGE);
        if is_new {
            self.room = room;
            self.look();
        }
        is_new
    }

    /// What is seen is to go along at once.
    pub fn has_hand(&self) -> bool {
        self.hand.is_some() || self.holds.is_some() || self.bend.is_held()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Area = [[0.0, 0.0], [400.0, 200.0]];

    #[test]
    fn a_piece_keeps_its_shape_and_stays_in_the_picture() {
        assert_eq!(shaped([10.0, 10.0], [110.0, 20.0], 2.0, ALL), [[10.0, 10.0], [110.0, 60.0]]);
        // to the left and up, and no further than the picture
        assert_eq!(shaped([90.0, 90.0], [-50.0, 60.0], 1.0, ALL), [[90.0, 90.0], [0.0, 0.0]]);
        let area = [[100.0, 50.0], [200.0, 100.0]];
        let right = by_side(area, Edge::Right, [300.0, 0.0], 2.0, ALL);
        assert_eq!(right, [[100.0, 25.0], [300.0, 125.0]]);
        let top = by_side(area, Edge::Top, [0.0, 0.0], 2.0, ALL);
        assert_eq!(top, [[50.0, 0.0], [250.0, 100.0]]);
        // where there is no room around its middle it goes beside
        let foot = by_side([[0.0, 0.0], [100.0, 50.0]], Edge::Foot, [0.0, 150.0], 2.0, ALL);
        assert_eq!(foot, [[0.0, 0.0], [300.0, 150.0]]);
        let most = by_side(area, Edge::Left, [-900.0, 0.0], 1.0, ALL);
        assert_eq!(sides(most), [200.0, 200.0]);
    }
}
