//! Rows longer than their room: what the keys, the wheel and the bar do to them.

use qxtui::core::canvas::{Canvas, PartState};
use qxtui::core::theme::ThemeRole;
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use qxtui::widgets::vscroll::{self, Grab, Point, Scroll, Track};

const WHEEL: i32 = 3;

#[derive(Debug, Default)]
pub struct Rows {
    first: i32,
    room: i32,
    total: i32,
    grab: Option<Grab>,
}

impl Rows {
    /// There are `total` rows and room for `room` of them.
    pub fn fit(&mut self, room: i32, total: i32) {
        (self.room, self.total) = (room.max(0), total.max(0));
        self.go(self.first);
    }

    /// The first row shown.
    pub fn first(&self) -> i32 {
        self.first
    }

    pub fn room(&self) -> i32 {
        self.room
    }

    fn last(&self) -> i32 {
        (self.total - self.room).max(0)
    }

    /// Whether there are more rows than room.
    pub fn is_long(&self) -> bool {
        self.last() > 0
    }

    /// How far down it is, from 0 to 100; `None` when everything shows.
    pub fn percent(&self) -> Option<i32> {
        let done = i64::from(self.first) * 100;
        self.is_long().then(|| (done / i64::from(self.last())) as i32)
    }

    /// Puts `row` at the top, as far as there are rows to fill the room. Whether that moved it.
    pub fn go(&mut self, row: i32) -> bool {
        let to = row.clamp(0, self.last());
        std::mem::replace(&mut self.first, to) != to
    }

    pub fn by(&mut self, rows: i32) -> bool {
        self.go(self.first.saturating_add(rows))
    }

    /// Brings `row` into the room, a few rows from its edge when it wasn't there.
    pub fn reveal(&mut self, row: i32) -> bool {
        if (self.first..self.first + self.room).contains(&row) {
            return false;
        }
        self.go(row - self.room / 3)
    }

    /// Moves them while the pointer drags past an edge of the room. `row` is where it is in
    /// there; the nearest inside is returned.
    pub fn follow(&mut self, row: i32) -> i32 {
        self.by(row.min(0) + (row - self.room + 1).max(0));
        row.clamp(0, (self.room - 1).max(0))
    }

    /// Whether the key was one of its own. Without `arrows` those alone aren't; with Shift
    /// they always are.
    pub fn key(&mut self, key: &KeyEvent, arrows: bool) -> bool {
        if !self.is_long() || key.ctrl || key.alt {
            return false;
        }
        let page = (self.room - 2).max(1);
        let by = match key.key {
            Key::Up if arrows || key.shift => -1,
            Key::Down if arrows || key.shift => 1,
            Key::PageUp => -page,
            Key::PageDown => page,
            Key::Home => i32::MIN,
            Key::End => i32::MAX,
            Key::Char => match key.ch {
                'k' => -1,
                'j' => 1,
                'g' => i32::MIN,
                'G' => i32::MAX,
                _ => return false,
            },
            _ => return false,
        };
        self.by(by);
        true
    }

    /// The wheel anywhere, and the pointer on the bar in column `bar` from row `top` down, both
    /// in the screen's cells. `cell` is a cell's height in pixels, 0 when unknown.
    pub fn mouse(&mut self, event: &MouseEvent, bar: i32, top: i32, cell: i32) -> bool {
        let at = Point { y: event.y, pixel: (event.py >= 0).then_some(event.py) };
        let track = Track { top, height: self.room };
        match event.kind {
            MouseKind::WheelUp if self.is_long() => self.by(-WHEEL),
            MouseKind::WheelDown if self.is_long() => self.by(WHEEL),
            MouseKind::Press if event.button == 0 && event.x == bar && self.is_long() => {
                let grab = track.grab(at, cell, self.view());
                self.grab = Some(grab);
                self.go(track.drag(at, cell, grab, self.view()));
                return true;
            }
            MouseKind::Motion => {
                let Some(grab) = self.grab else { return false };
                self.go(track.drag(at, cell, grab, self.view()));
                return true;
            }
            MouseKind::Release => return self.grab.take().is_some(),
            _ => return false,
        };
        true
    }

    pub fn is_held(&self) -> bool {
        self.grab.is_some()
    }

    fn view(&self) -> Scroll {
        Scroll { offset: self.first, visible: self.room, total: self.total }
    }

    /// The bar in column `x` from row `top` down; nothing when everything shows.
    pub fn draw(&self, canvas: &mut Canvas<'_>, x: i32, top: i32) {
        let (thumb, track) = (canvas.color(ThemeRole::Dim), canvas.color(ThemeRole::Border));
        let state = PartState { pressed: self.is_held(), ..PartState::default() };
        let bar = Track { top, height: self.room };
        let style = canvas.theme().scrollbar;
        vscroll::draw(canvas, x, bar, self.view(), thumb, track, style, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_never_leaves_the_rows_there_are() {
        let mut rows = Rows::default();
        rows.fit(10, 25);
        assert!(!rows.by(-1));
        assert!(rows.by(i32::MAX) && rows.first() == 15);
        assert_eq!(rows.percent(), Some(100));
        rows.fit(20, 25);
        assert_eq!(rows.first(), 5);
        rows.fit(30, 25);
        assert_eq!((rows.first(), rows.percent()), (0, None));
    }

    #[test]
    fn they_follow_a_pointer_that_drags_past_an_edge() {
        let mut rows = Rows::default();
        rows.fit(10, 25);
        assert_eq!((rows.follow(4), rows.first()), (4, 0));
        assert_eq!((rows.follow(12), rows.first()), (9, 3));
        assert_eq!((rows.follow(-2), rows.first()), (0, 1));
        rows.fit(0, 0);
        assert_eq!(rows.follow(3), 0);
    }

    #[test]
    fn arrows_are_left_to_others_where_they_mean_something_else() {
        let mut rows = Rows::default();
        rows.fit(10, 25);
        let down = KeyEvent::of(Key::Down);
        assert!(!rows.key(&down, false) && rows.first() == 0);
        assert!(rows.key(&down, true) && rows.first() == 1);
        assert!(rows.key(&KeyEvent { shift: true, ..down }, false) && rows.first() == 2);
        assert!(rows.key(&KeyEvent::of(Key::End), false) && rows.first() == 15);
        // at the end it is still its key: the next file must not come by surprise
        assert!(rows.key(&down, true) && rows.first() == 15);
        rows.fit(10, 5);
        assert!(!rows.key(&down, true));
    }
}
