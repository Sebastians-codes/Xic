//! What the hand does on the picture: it draws, moves what is there, cuts out a piece, or moves the
//! picture itself. Places come in pixels of the room the picture is shown in.

use super::{COLORS, EDGE, Shots, Tool};
use crate::marks::{Grip, Mark, What, corners, pull_corner};
use crate::view::{Area, At, holds, ordered, sides};

/// How near one has to be to what one takes, in pixels of the screen.
const NEAR: f32 = 7.0;
/// What is smaller than that nobody meant to draw.
const SLIP: f32 = 5.0;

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

/// What it has hold of. All but the last are places of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    /// It draws the last mark, from there.
    Draws {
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
    /// It moves the picture: a place of the room.
    Moves {
        last: At,
    },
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
    Cut(Edge),
}

fn minus(a: At, b: At) -> At {
    [a[0] - b[0], a[1] - b[1]]
}

/// As wide as it is high, from a corner of it.
fn square(from: At, to: At) -> At {
    let by = minus(to, from);
    let side = by[0].abs().max(by[1].abs());
    [from[0] + side.copysign(by[0]), from[1] + side.copysign(by[1])]
}

/// Straight across, down, or right between them.
fn straight(from: At, to: At) -> At {
    let by = minus(to, from);
    let eighth = std::f32::consts::FRAC_PI_4;
    let angle = (by[1].atan2(by[0]) / eighth).round() * eighth;
    let long = by[0].hypot(by[1]);
    [from[0] + long * angle.cos(), from[1] + long * angle.sin()]
}

impl Shots {
    fn near(&self) -> f32 {
        NEAR / self.view.scale
    }

    /// What one takes hold of there: the chosen mark before the others, then what lies above.
    fn grip(&self, at: At) -> Option<(usize, Grip)> {
        // there one writes over what was written, and would take it along
        if matches!(self.tool, Tool::Pen | Tool::Marker | Tool::Cut) {
            return None;
        }
        let marks = &self.history.now.marks;
        let all = (0..marks.len()).rev();
        self.chosen.into_iter().chain(all).find_map(|nth| {
            let mark = marks.get(nth)?;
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
        if self.tool == Tool::Cut {
            return self.edge(at).map_or(Under::Nothing, Under::Cut);
        }
        self.grip(at).map_or(Under::Nothing, |_| Under::Mark)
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
        if self.tool == Tool::Cut {
            self.history.begin();
            self.hand = Some(match self.edge(at) {
                Some(edge) => Hand::PullsCut { edge, last: at },
                None => Hand::Cuts { from: at },
            });
            return;
        }
        if let Some((nth, grip)) = self.grip(at).filter(|_| !held.ctrl) {
            self.chosen = Some(nth);
            self.history.begin();
            self.hand = Some(Hand::Pulls { nth, grip, last: at, has_moved: false });
            return;
        }
        self.chosen = None;
        let both = [at, at];
        let what = match self.tool {
            Tool::Arrow => What::Arrow(both),
            Tool::Box => What::Box { corners: both, is_full: self.is_full },
            Tool::Pen | Tool::Marker => {
                What::Pen { way: vec![at], is_marker: self.tool == Tool::Marker }
            }
            Tool::Blur => What::Blur(both),
            Tool::Text => return self.write_at(at),
            Tool::Cut => return,
        };
        self.history.begin();
        let mark = Mark { what, color: COLORS[self.color], wide: self.width() };
        self.history.now.marks.push(mark);
        self.hand = Some(Hand::Draws { from: at });
    }

    pub fn moved(&mut self, shown: At, held: Held) {
        let at = self.view.place(shown);
        let Some(mut hand) = self.hand else { return };
        match &mut hand {
            Hand::Draws { from } => {
                let Some(mark) = self.history.now.marks.last_mut() else { return };
                match &mut mark.what {
                    What::Arrow(ends) => {
                        ends[1] = if held.shift { straight(*from, at) } else { at };
                    }
                    What::Box { corners, .. } | What::Blur(corners) => {
                        corners[1] = if held.shift { square(*from, at) } else { at };
                    }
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
                if let Some(mark) = self.history.now.marks.get_mut(*nth) {
                    mark.pull(*grip, at, by);
                }
                (*last, *has_moved) = (at, true);
            }
            Hand::Cuts { from } => {
                let to = if held.shift { square(*from, at) } else { at };
                let long = minus(to, *from).map(|by| by.abs() * self.view.scale);
                // it is no piece before one sees that it is meant
                self.history.now.cut = match long[0].min(long[1]) >= SLIP {
                    true => Some(self.inside([*from, to])),
                    false => self.history.before().and_then(|doc| doc.cut),
                };
            }
            Hand::PullsCut { edge, last } => {
                let by = minus(at, *last);
                let mut area = self.kept();
                match edge {
                    Edge::Corner(nth) => pull_corner(&mut area, *nth, at),
                    Edge::Left => area[0][0] = at[0],
                    Edge::Right => area[1][0] = at[0],
                    Edge::Top => area[0][1] = at[1],
                    Edge::Foot => area[1][1] = at[1],
                    Edge::Inside => {
                        // it stays as large as it is
                        let all = self.seen();
                        let by = [0, 1].map(|side| {
                            let least = all[0][side] - area[0][side];
                            by[side].clamp(least, (all[1][side] - area[1][side]).max(least))
                        });
                        area = area.map(|corner| [corner[0] + by[0], corner[1] + by[1]]);
                        let by = [last[0] + by[0], last[1] + by[1]];
                        self.history.now.cut = Some(area);
                        *last = by;
                        self.hand = Some(hand);
                        return;
                    }
                }
                let least = 8.0;
                let is_some = sides(area).iter().all(|side| *side >= least);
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
        }
        self.hand = Some(hand);
    }

    /// As much of it as there is a picture.
    fn inside(&self, area: Area) -> Area {
        let all = self.seen();
        ordered(area).map(|at| [0, 1].map(|side| at[side].clamp(all[0][side], all[1][side])))
    }

    pub fn let_go(&mut self) {
        let Some(hand) = self.hand.take() else { return };
        match hand {
            Hand::Draws { .. } => {
                let least = SLIP / self.view.scale;
                if self.history.now.marks.last().is_none_or(|mark| mark.is_slip(least)) {
                    return self.history.drop_it();
                }
                self.history.settle();
                // one that writes goes on beside what it wrote
                if !matches!(self.tool, Tool::Pen | Tool::Marker) {
                    self.chosen = Some(self.history.now.marks.len() - 1);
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
        }
    }

    /// What goes on never was.
    pub fn let_it_be(&mut self) {
        if self.hand.take().is_some() {
            self.history.drop_it();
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

    pub fn has_hand(&self) -> bool {
        self.hand.is_some()
    }
}
