//! What can be recorded, as tiles to choose among: where each is, which one
//! stands out, and what a key or a press means. Pure; places are from the
//! monitor's corner, in logical pixels.

use layout::{Point, Rect, Size};

use crate::input::bindings::key;

const PAD: i32 = 28;
const APART: i32 = 18;
const QUESTION: i32 = 44;
const HEADING: i32 = 34;
const TITLE: i32 = 30;
/// How wide a tile is at most and at least, and by how much less is tried.
const WIDEST: i32 = 300;
const NARROWEST: i32 = 72;
const LESS: i32 = 12;
/// The panel is no wider than this, nor than this part of the monitor.
const PANEL: i32 = 1240;
const PART: (i32, i32) = (9, 10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing<W> {
    Monitor(u32),
    /// A part of a monitor, yet to be drawn.
    Area,
    Window(W),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile<W> {
    pub thing: Thing<W>,
    pub picture: Rect,
    pub title: Rect,
}

impl<W> Tile<W> {
    fn whole(&self) -> Rect {
        let (p, t) = (self.picture, self.title);
        Rect::new(p.loc.x, p.loc.y, p.size.w, t.bottom() - p.loc.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer<W> {
    Stay,
    /// Another tile stands out.
    Changed,
    Leave,
    Take(Thing<W>),
}

#[derive(Debug)]
pub struct Choice<W> {
    /// The number of the monitor the panel is on.
    pub monitor: u32,
    pub panel: Rect,
    pub question: Rect,
    /// Over the screens, and over the windows if there are any.
    pub headings: (Rect, Option<Rect>),
    pub tiles: Vec<Tile<W>>,
    marked: usize,
    /// What the left button went down on: a tile, or beside the panel. Any
    /// other is as if beside it.
    pressed: Option<Option<usize>>,
}

/// How many tiles of `width` go beside each other, and how high all is.
struct Grid {
    width: i32,
    across: i32,
}

impl Grid {
    fn of(width: i32, room: Size) -> Self {
        let across = (room.w - 2 * PAD + APART) / (width + APART);
        Grid {
            width,
            across: across.max(1),
        }
    }

    fn picture(&self) -> Size {
        Size {
            w: self.width,
            h: self.width * 10 / 16,
        }
    }

    fn row(&self) -> i32 {
        self.picture().h + TITLE + APART
    }

    fn rows(&self, count: usize) -> i32 {
        (count as i32 + self.across - 1) / self.across
    }

    fn height(&self, screens: usize, windows: usize) -> i32 {
        let heading = if windows > 0 { HEADING } else { 0 };
        let rows = self.rows(screens) + self.rows(windows);
        2 * PAD + QUESTION + HEADING + heading + rows * self.row() - APART
    }

    /// The tiles of `things` from `at` down.
    fn place<W: Copy>(&self, things: &[Thing<W>], at: Point, out: &mut Vec<Tile<W>>) {
        for (nth, &thing) in (0..).zip(things) {
            let x = at.x + nth % self.across * (self.width + APART);
            let y = at.y + nth / self.across * self.row();
            let Size { w, h } = self.picture();
            out.push(Tile {
                thing,
                picture: Rect::new(x, y, w, h),
                title: Rect::new(x, y + h, w, TITLE),
            });
        }
    }
}

impl<W: Copy + PartialEq> Choice<W> {
    /// On monitor `on`, which is `size` large: of `monitors`, a part of one,
    /// and `windows`, as many of the first of them as there is room for.
    pub fn new(on: u32, size: Size, monitors: &[u32], windows: &[W]) -> Self {
        let mut screens: Vec<Thing<W>> = monitors.iter().map(|&m| Thing::Monitor(m)).collect();
        screens.push(Thing::Area);
        let windows: Vec<_> = windows.iter().map(|&w| Thing::Window(w)).collect();
        let part = |v: i32| v * PART.0 / PART.1;
        let room = Size {
            w: part(size.w).min(PANEL),
            h: part(size.h),
        };
        let mut widths = (NARROWEST..=WIDEST).rev().step_by(LESS as usize);
        let fits = |g: &Grid| g.height(screens.len(), windows.len()) <= room.h;
        let fitting = widths.find_map(|w| Some(Grid::of(w, room)).filter(fits));
        let grid = fitting.unwrap_or_else(|| Grid::of(NARROWEST, room));
        let mut shown = windows.len();
        while shown > 0 && grid.height(screens.len(), shown) > room.h {
            shown -= 1;
        }
        let windows = &windows[..shown];
        let across = (screens.len().max(shown) as i32).min(grid.across);
        let w = 2 * PAD + across * (grid.width + APART) - APART;
        let h = grid.height(screens.len(), shown);
        let panel = Rect::new((size.w - w) / 2, (size.h - h) / 2, w, h);
        let (x, within) = (panel.loc.x + PAD, w - 2 * PAD);
        let line = |y: i32, h: i32| Rect::new(x, y, within, h);
        let question = line(panel.loc.y + PAD, QUESTION);
        let first = line(question.bottom(), HEADING);
        let mut tiles = Vec::with_capacity(screens.len() + shown);
        let below = first.bottom();
        grid.place(&screens, Point { x, y: below }, &mut tiles);
        let second = line(below + grid.rows(screens.len()) * grid.row(), HEADING);
        let y = second.bottom();
        grid.place(windows, Point { x, y }, &mut tiles);
        let marked = monitors.iter().position(|&m| m == on).unwrap_or(0);
        Choice {
            monitor: on,
            panel,
            question,
            headings: (first, (shown > 0).then_some(second)),
            tiles,
            marked,
            pressed: None,
        }
    }

    pub fn marked(&self) -> Option<&Tile<W>> {
        self.tiles.get(self.marked)
    }

    /// Whether the same can be chosen as from `other`, in whatever order.
    pub fn same_things(&self, other: &Self) -> bool {
        let of = |c: &Self, thing| c.tiles.iter().any(|t| t.thing == thing);
        let all = self.tiles.iter().all(|t| of(other, t.thing));
        all && self.tiles.len() == other.tiles.len() && self.monitor == other.monitor
    }

    /// Marks what is marked in `other`, if it is here too.
    pub fn mark_as(&mut self, other: &Self) {
        let thing = other.marked().map(|t| t.thing);
        let here = self.tiles.iter().position(|t| Some(t.thing) == thing);
        self.marked = here.unwrap_or(self.marked);
    }

    fn at(&self, at: Point) -> Option<usize> {
        self.tiles.iter().position(|t| holds(t.whole(), at))
    }

    fn mark(&mut self, tile: usize) -> Answer<W> {
        match std::mem::replace(&mut self.marked, tile) == tile {
            true => Answer::Stay,
            false => Answer::Changed,
        }
    }

    /// The pointer is there.
    pub fn moved(&mut self, to: Point) -> Answer<W> {
        self.at(to).map_or(Answer::Stay, |tile| self.mark(tile))
    }

    /// The left button, or another, went down or up with the pointer there. Let go where
    /// it went down it takes a tile, or leaves beside the panel.
    pub fn button(&mut self, left: bool, at: Option<Point>, pressed: bool) -> Answer<W> {
        let Some(at) = at else {
            return Answer::Stay;
        };
        let on = match self.at(at) {
            _ if !left => Some(None),
            Some(tile) => Some(Some(tile)),
            None => (!holds(self.panel, at)).then_some(None),
        };
        if pressed {
            self.pressed = on;
            return Answer::Stay;
        }
        match self.pressed.take().filter(|&down| Some(down) == on) {
            Some(Some(tile)) => Answer::Take(self.tiles[tile].thing),
            Some(None) => Answer::Leave,
            None => Answer::Stay,
        }
    }

    pub fn key(&mut self, code: u32) -> Answer<W> {
        let last = self.tiles.len().saturating_sub(1);
        match code {
            key::ESC | key::CAPSLOCK => Answer::Leave,
            key::ENTER => self
                .marked()
                .map_or(Answer::Leave, |t| Answer::Take(t.thing)),
            key::RIGHT | key::TAB => self.mark((self.marked + 1).min(last)),
            key::LEFT => self.mark(self.marked.saturating_sub(1)),
            key::DOWN => self.step(1),
            key::UP => self.step(-1),
            _ => Answer::Stay,
        }
    }

    /// To the nearest tile of the row above or below.
    fn step(&mut self, way: i32) -> Answer<W> {
        let Some(from) = self.marked().map(|t| t.picture.loc) else {
            return Answer::Stay;
        };
        let away = |t: &Tile<W>| ((t.picture.loc.y - from.y) * way, t.picture.loc.x - from.x);
        let tiles = self.tiles.iter().enumerate();
        let others = tiles.filter(|(_, t)| away(t).0 > 0);
        let nearest = others.min_by_key(|(_, t)| (away(t).0, away(t).1.abs()));
        match nearest.map(|(at, _)| at) {
            Some(at) => self.mark(at),
            None => Answer::Stay,
        }
    }
}

fn holds(r: Rect, at: Point) -> bool {
    at.x >= r.loc.x && at.y >= r.loc.y && at.x < r.right() && at.y < r.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size { w: 1600, h: 1000 };

    fn choice(windows: usize) -> Choice<usize> {
        let windows: Vec<_> = (0..windows).collect();
        Choice::new(7, SIZE, &[3, 7], &windows)
    }

    fn middle(r: Rect) -> Point {
        Point {
            x: r.loc.x + r.size.w / 2,
            y: r.loc.y + r.size.h / 2,
        }
    }

    #[test]
    fn all_lies_in_the_panel_apart_and_the_panel_on_the_monitor() {
        for size in [SIZE, Size { w: 1280, h: 720 }, Size { w: 3840, h: 1080 }] {
            for windows in [0, 1, 5, 14, 60] {
                let all: Vec<_> = (0..windows).collect();
                let c = Choice::new(1, size, &[1], &all);
                let inside = |r: Rect, of: Rect| {
                    r.loc.x >= of.loc.x
                        && r.loc.y >= of.loc.y
                        && r.right() <= of.right()
                        && r.bottom() <= of.bottom()
                };
                assert!(inside(c.panel, Rect::new(0, 0, size.w, size.h)));
                assert!(c.tiles.len() > 2 || windows == 0);
                for (i, tile) in c.tiles.iter().enumerate() {
                    assert!(
                        inside(tile.whole(), c.panel),
                        "{size:?} {windows}: {tile:?}"
                    );
                    let others = c.tiles[..i].iter();
                    assert!({ others }.all(|o| !o.whole().intersects(&tile.whole())));
                }
            }
        }
        assert_eq!(choice(5).tiles.len(), 8);
        assert_eq!(choice(0).headings.1, None);
    }

    #[test]
    fn enter_takes_the_monitor_it_is_on_and_arrows_lead_to_the_others() {
        let mut c = choice(3);
        assert_eq!(c.key(key::ENTER), Answer::Take(Thing::Monitor(7)));
        assert_eq!(c.key(key::RIGHT), Answer::Changed);
        assert_eq!(c.key(key::ENTER), Answer::Take(Thing::Area));
        c.key(key::DOWN);
        assert!(matches!(c.key(key::ENTER), Answer::Take(Thing::Window(_))));
        assert_eq!(c.key(key::DOWN), Answer::Stay);
        c.key(key::UP);
        assert!(!matches!(c.key(key::ENTER), Answer::Take(Thing::Window(_))));
        assert_eq!(c.key(key::ESC), Answer::Leave);
    }

    #[test]
    fn a_click_takes_a_tile_and_one_that_slips_off_takes_none() {
        let mut c = choice(2);
        let on = middle(c.tiles[4].picture);
        assert_eq!(c.moved(on), Answer::Changed);
        assert_eq!(c.button(true, Some(on), true), Answer::Stay);
        assert_eq!(
            c.button(true, Some(on), false),
            Answer::Take(Thing::Window(1))
        );
        c.button(true, Some(on), true);
        let other = middle(c.tiles[0].picture);
        assert_eq!(c.button(true, Some(other), false), Answer::Stay);
        // One that was down before the panel came.
        assert_eq!(c.button(true, Some(on), false), Answer::Stay);
    }

    #[test]
    fn a_click_beside_the_panel_leaves_and_one_on_it_does_not() {
        let mut c = choice(2);
        let (beside, on) = (Point { x: 2, y: 2 }, middle(c.question));
        for (at, answer) in [(beside, Answer::Leave), (on, Answer::Stay)] {
            c.button(true, Some(at), true);
            assert_eq!(c.button(true, Some(at), false), answer);
        }
    }

    #[test]
    fn another_button_leaves_wherever_it_is_let_go() {
        let mut c = choice(2);
        let on = middle(c.tiles[3].picture);
        assert_eq!(c.button(false, Some(on), true), Answer::Stay);
        assert_eq!(c.button(false, Some(on), false), Answer::Leave);
    }

    #[test]
    fn what_was_marked_stays_so_when_others_come_and_go() {
        let mut old = choice(3);
        while old.marked().unwrap().thing != Thing::Window(1) {
            old.key(key::RIGHT);
        }
        let mut new = Choice::new(7, SIZE, &[3, 7], &[1, 2]);
        assert!(!new.same_things(&old) && old.same_things(&choice(3)));
        new.mark_as(&old);
        assert_eq!(new.marked().unwrap().thing, Thing::Window(1));
    }
}
