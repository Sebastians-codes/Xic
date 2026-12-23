//! Where layer surfaces go on a monitor and what they leave for windows.
//! Pure.

use layout::Rect;

/// `zwlr_layer_surface_v1.anchor`.
pub const TOP: u32 = 1;
pub const BOTTOM: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;

/// What a layer surface asks for, as committed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    /// 0 background, 1 bottom, 2 top, 3 overlay.
    pub layer: u32,
    /// 0 leaves a length to us.
    pub size: (i32, i32),
    pub anchor: u32,
    /// Positive keeps that much from the windows; -1 ignores what others
    /// keep.
    pub exclusive: i32,
    /// Top, right, bottom, left.
    pub margin: [i32; 4],
    /// 0 none, 1 exclusive, 2 on demand.
    pub keyboard: u32,
}

impl Wanted {
    /// A length left to us needs both edges to measure it by.
    pub fn sized(&self) -> bool {
        let both = |a, b| self.anchor & (a | b) == a | b;
        (self.size.0 > 0 || both(LEFT, RIGHT)) && (self.size.1 > 0 || both(TOP, BOTTOM))
    }

    /// The edge its exclusive zone is kept from: the one it is anchored to,
    /// alone or with both beside it.
    pub(super) fn edge(&self) -> Option<u32> {
        [
            (TOP, LEFT | RIGHT),
            (BOTTOM, LEFT | RIGHT),
            (LEFT, TOP | BOTTOM),
            (RIGHT, TOP | BOTTOM),
        ]
        .into_iter()
        .find(|&(edge, beside)| self.anchor == edge || self.anchor == edge | beside)
        .map(|found| found.0)
    }
}

/// Start and length on one axis within `from..from + room`.
fn axis(from: i32, room: i32, size: i32, low: bool, high: bool, margin: (i32, i32)) -> (i32, i32) {
    let (before, after) = margin;
    let length = match size {
        0 => room.saturating_sub(before).saturating_sub(after).max(1),
        size => size,
    };
    let start = match (low, high) {
        _ if size == 0 => from.saturating_add(before),
        (true, false) => from.saturating_add(before),
        (false, true) => from
            .saturating_add(room)
            .saturating_sub(length)
            .saturating_sub(after),
        _ => from.saturating_add(room.saturating_sub(length) / 2),
    };
    (start, length)
}

/// Where `wanted` goes within `bounds`.
fn place(wanted: &Wanted, bounds: Rect) -> Rect {
    let on = |edge| wanted.anchor & edge != 0;
    let [top, right, bottom, left] = wanted.margin;
    let (x, w) = axis(
        bounds.loc.x,
        bounds.size.w,
        wanted.size.0,
        on(LEFT),
        on(RIGHT),
        (left, right),
    );
    let (y, h) = axis(
        bounds.loc.y,
        bounds.size.h,
        wanted.size.1,
        on(TOP),
        on(BOTTOM),
        (top, bottom),
    );
    Rect::new(x, y, w, h)
}

/// What is left of `usable` beside a surface keeping its zone.
fn keep(wanted: &Wanted, usable: Rect) -> Rect {
    let Some(edge) = wanted.edge() else {
        return usable;
    };
    let [top, right, bottom, left] = wanted.margin;
    let margin = match edge {
        TOP => top,
        BOTTOM => bottom,
        LEFT => left,
        _ => right,
    };
    let across = edge == TOP || edge == BOTTOM;
    let room = if across { usable.size.h } else { usable.size.w };
    // Something is always left for the windows.
    let taken = wanted
        .exclusive
        .saturating_add(margin)
        .clamp(0, (room - 1).max(0));
    let (mut x, mut y, mut w, mut h) = (usable.loc.x, usable.loc.y, usable.size.w, usable.size.h);
    match edge {
        TOP => (y, h) = (y + taken, h - taken),
        BOTTOM => h -= taken,
        LEFT => (x, w) = (x + taken, w - taken),
        _ => w -= taken,
    }
    Rect::new(x, y, w, h)
}

/// Where a surface `actual` large shows in the place `at` made for it: one
/// that chose to be smaller stays on its anchored edge, or in the middle.
pub fn settle(at: Rect, actual: (i32, i32), anchor: u32) -> (i32, i32) {
    let along = |from: i32, room: i32, size: i32, low: u32, high: u32| {
        let spare = room.saturating_sub(size);
        match (anchor & low != 0, anchor & high != 0) {
            (true, false) => from,
            (false, true) => from.saturating_add(spare),
            _ => from.saturating_add(spare / 2),
        }
    };
    (
        along(at.loc.x, at.size.w, actual.0, LEFT, RIGHT),
        along(at.loc.y, at.size.h, actual.1, TOP, BOTTOM),
    )
}

/// One surface to arrange, known by `key`.
#[derive(Debug, Clone, Copy)]
pub struct Item<K> {
    pub key: K,
    pub wanted: Wanted,
    /// It shows something, so its zone counts.
    pub mapped: bool,
    pub at: Rect,
}

/// Places every item on a monitor `whole` and returns what is left for the
/// windows. Those that keep a zone go first, higher layers before lower, and
/// in the order given within one.
pub fn arrange<K>(whole: Rect, items: &mut [Item<K>]) -> Rect {
    let mut usable = whole;
    for keeping in [true, false] {
        for layer in (0..4).rev() {
            let turn = items.iter_mut().filter(|i| {
                let keeps = i.wanted.exclusive > 0;
                i.wanted.layer == layer && keeps == keeping
            });
            for item in turn {
                let bounds = match item.wanted.exclusive {
                    ..0 => whole,
                    _ => usable,
                };
                item.at = place(&item.wanted, bounds);
                if keeping && item.mapped {
                    usable = keep(&item.wanted, usable);
                }
            }
        }
    }
    usable
}

#[cfg(test)]
mod tests;
