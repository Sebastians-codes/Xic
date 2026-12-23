//! Where Alt+Tab's cards are on a monitor: a row in the middle, each card as
//! wide as its window's shape asks. Many windows get smaller cards, and past
//! the smallest that still tell anything only those around the chosen one
//! are shown. Pure.

use std::ops::Range;

use layout::{Rect, Size};

/// Between two cards, and around the row: room for the chosen one to grow.
const GAP: i32 = 28;
/// Between the cards and their titles.
const ABOVE_TITLE: i32 = 8;
/// For their icons and titles.
pub(in crate::desktop) const TITLE: i32 = 28;
/// Kept free on either side of a row that goes on beyond what is shown.
const BEYOND: i32 = 20;
/// The mark there: as many dots, so large and so far apart.
pub const DOTS: i32 = 3;
pub const DOT: i32 = 4;
const MARK: i32 = (2 * DOTS - 1) * DOT;
/// The chosen card's ring, and the gap between the two.
pub const RING: i32 = 3;
pub const APART: i32 = 3;
const AROUND: i32 = RING + APART;
/// How much larger the chosen one is, in hundredths, unless it is so wide
/// that it would come near the next.
const LARGER: i32 = 8;

/// A window's card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Card<W> {
    pub window: W,
    /// What its picture is to fit.
    pub picture: Rect,
    /// Where its icon and title belong.
    pub title: Rect,
}

/// The cards shown, and what lies behind them all.
#[derive(Debug, PartialEq, Eq)]
pub struct Cards<W> {
    pub panel: Rect,
    pub shown: Vec<Card<W>>,
    /// Where the marks go that say there are more windows than shown, before
    /// the first card and after the last.
    pub more: [Option<Rect>; 2],
}

impl<W> Default for Cards<W> {
    fn default() -> Self {
        Cards {
            panel: Rect::default(),
            shown: Vec::new(),
            more: [None; 2],
        }
    }
}

/// How wide the card of a window this large is, `tall` high: its own shape,
/// but neither a sliver nor a banner.
fn width(window: Size, tall: i32) -> i32 {
    let (w, h) = (i64::from(window.w.max(1)), i64::from(window.h.max(1)));
    let own = i32::try_from(i64::from(tall) * w / h).unwrap_or(i32::MAX);
    own.clamp(tall * 3 / 5, tall * 2)
}

/// As wide as these cards are side by side.
fn row(windows: impl Iterator<Item = Size>, tall: i32) -> i32 {
    windows.fold(GAP, |sum, w| sum.saturating_add(width(w, tall) + GAP))
}

/// The cards around `chosen` that fit into `room`, more of them by turns
/// after it and before it.
fn around<W>(windows: &[(W, Size)], chosen: usize, tall: i32, room: i32) -> Range<usize> {
    let wide = |at: usize| width(windows[at].1, tall) + GAP;
    let mut shown = chosen..chosen + 1;
    let mut left = room - GAP - wide(chosen);
    loop {
        let before = shown.clone();
        if shown.end < windows.len() && wide(shown.end) <= left {
            left -= wide(shown.end);
            shown.end += 1;
        }
        if shown.start > 0 && wide(shown.start - 1) <= left {
            shown.start -= 1;
            left -= wide(shown.start);
        }
        if shown == before {
            return shown;
        }
    }
}

/// A picture's height on a monitor this high, at least and at most.
fn heights(monitor: i32) -> (i32, i32) {
    (monitor / 6, monitor * 3 / 10)
}

/// How much higher the chosen one gets at most.
fn growth(tall: i32) -> i32 {
    tall * LARGER / 100
}

/// The chosen one's picture: larger to both sides and upwards, so that its
/// ring ends below where the other pictures do, as far from the titles.
fn grown(r: Rect) -> Rect {
    let dx = (r.size.w * LARGER / 200).min(GAP / 2);
    let dy = (2 * dx * r.size.h / r.size.w.max(1)).min(growth(r.size.h));
    Rect::new(
        r.loc.x - dx,
        r.loc.y - dy - AROUND,
        r.size.w + 2 * dx,
        r.size.h + dy,
    )
}

impl<W: Copy> Cards<W> {
    /// Lays the cards of `windows` out on a monitor, in its own coordinates.
    pub fn lay_out(&mut self, monitor: Size, windows: &[(W, Size)], chosen: usize) {
        self.shown.clear();
        self.panel = Rect::default();
        self.more = [None; 2];
        if chosen >= windows.len() {
            return;
        }
        let sizes = || windows.iter().map(|w| w.1);
        let room = monitor.w - 2 * GAP;
        let (lowest, tallest) = heights(monitor.h);
        let fits = |&tall: &i32| row(sizes(), tall) <= room;
        let fitting = (lowest..=tallest).rev().find(fits);
        let tall = fitting.unwrap_or(lowest);
        let range = match fitting {
            Some(_) => 0..windows.len(),
            None => around(windows, chosen, tall, room - 2 * BEYOND),
        };
        let first = range.start;
        let beyond = [first > 0, range.end < windows.len()];
        let shown = &windows[range];
        let used = row(shown.iter().map(|w| w.1), tall);
        // A row that goes on beyond what is shown keeps one width.
        let wide = if fitting.is_some() {
            used
        } else {
            room.max(used + 2 * BEYOND)
        };
        // Above, room for the chosen one and its ring, whichever is chosen.
        let above = GAP / 2 + growth(tall) + 2 * AROUND;
        let below = above + tall + ABOVE_TITLE;
        let high = below + TITLE + GAP / 2;
        let (x, y) = ((monitor.w - wide) / 2, (monitor.h - high) / 2);
        self.panel = Rect::new(x, y, wide, high);
        let mut x = x + (wide - used) / 2 + GAP;
        for (at, &(window, size)) in shown.iter().enumerate() {
            let w = width(size, tall);
            let picture = Rect::new(x, y + above, w, tall);
            let title = Rect::new(x, y + below, w, TITLE);
            let picture = match first + at == chosen {
                true => grown(picture),
                false => picture,
            };
            self.shown.push(Card {
                window,
                picture,
                title,
            });
            x += w + GAP;
        }
        // In the middle of what the chosen card leaves free at its largest.
        let free = (wide - used) / 2 + GAP - GAP / 2 - AROUND;
        let mark = |x| Rect::new(x, y + above + (tall - DOT) / 2, MARK, DOT);
        let inset = (free - MARK) / 2;
        let sides = [self.panel.loc.x + inset, self.panel.right() - inset - MARK];
        self.more = std::array::from_fn(|at| beyond[at].then(|| mark(sides[at])));
    }

    /// The window whose card is at a point.
    pub fn at(&self, x: i32, y: i32) -> Option<W> {
        let over = |c: &&Card<W>| {
            let (p, t) = (c.picture, c.title);
            (p.loc.x..p.right()).contains(&x) && (p.loc.y..t.bottom()).contains(&y)
        };
        let found = self.shown.iter().find(over);
        found.map(|c| c.window)
    }
}

#[cfg(test)]
mod tests;
