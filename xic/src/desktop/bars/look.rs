//! How a titlebar looks. xic draws its ground and what lights up; the title
//! and the buttons' marks are pieces of a surface of the shell's, which has
//! the letters.

use layout::{Point, Rect, WindowId};

use super::super::Desktop;
use super::{Button, beneath};
use crate::config;
use crate::render::scene::{Content, Element, Mark, Piece, Plane, intersection};
use crate::server::WindowRef;

/// How wide what a button takes of the bar is, and how far the last is from
/// its end.
const WIDE: i32 = 32;
const END: i32 = 6;
/// What lights up of a button: this much less on every side.
const INSET: i32 = 4;
/// The least of a bar that is left to drag it by.
const HOLD: i32 = 48;
/// The most the shell writes of a title.
const MOST_TITLE: i32 = 480;

/// The buttons of a bar and what each takes of it. A narrow one has only the
/// last, or none.
pub(super) fn buttons(bar: Rect) -> impl Iterator<Item = (Button, Rect)> {
    let all = [Button::Minimize, Button::Maximize, Button::Close];
    let room = |count: i32| bar.size.w >= count * WIDE + END + HOLD;
    let skip = match (room(3), room(1)) {
        (true, _) => 0,
        (false, true) => 2,
        _ => 3,
    };
    let each = all.into_iter().enumerate().skip(skip);
    each.map(move |(at, button)| {
        let x = bar.right() - END - (3 - at as i32) * WIDE;
        (button, Rect::new(x, bar.loc.y, WIDE, bar.size.h))
    })
}

/// What a bar has for its title.
pub(super) fn title(bar: Rect) -> Rect {
    let end = buttons(bar).next().map_or(bar.right(), |b| b.1.loc.x);
    let wide = (end - bar.loc.x).min(MOST_TITLE);
    Rect::new(bar.loc.x, bar.loc.y, wide, bar.size.h)
}

/// Puts what lies at the corner of all in `place`, and cuts it to that.
fn put(element: &mut Element, place: Rect) {
    let moved = |r: Rect| Rect {
        loc: Point {
            x: r.loc.x + place.loc.x,
            y: r.loc.y + place.loc.y,
        },
        ..r
    };
    element.rect = moved(element.rect);
    let clip = element
        .clip
        .map_or(place, |c| intersection(moved(c), place));
    element.clip = Some(clip);
}

/// White on a dark bar, black on a light one.
fn contrast(ground: u32) -> u32 {
    let of = |shift: u32, share: u32| (ground >> shift & 0xff) * share;
    let light = of(16, 30) + of(8, 59) + of(0, 11);
    if light > 128 * 100 { 0 } else { 0xff_ffff }
}

impl Desktop {
    /// How much of a window's bar its title may take, for the shell to write
    /// it in; `None` for a window with no bar.
    pub(in crate::desktop) fn title_room(&self, window: WindowId) -> Option<(i32, i32)> {
        let rect = self.layout.placement(window)?;
        let high = self.bar_over(window, false);
        let bar = Rect::new(0, 0, rect.rect.size.w, high);
        (high > 0).then(|| (title(bar).size.w, high))
    }

    /// Appends what a client's window at `rect` shows, by `contents`, and the
    /// bar over it, by what `layers` has of the shell's.
    pub(in crate::desktop) fn frame(
        &self,
        (id, client): (WindowId, WindowRef),
        rect: Rect,
        out: &mut Vec<Element>,
        contents: impl FnOnce(Rect, &mut Vec<Element>),
        layers: &mut impl FnMut(Plane, &mut Vec<Element>),
    ) {
        let placed = self.layout.placement(id);
        let high = self.bar_over(id, placed.is_some_and(|p| p.fullscreen));
        if high == 0 {
            return contents(rect, out);
        }
        let from = out.len();
        contents(beneath(rect, high), out);
        let bar = Rect::new(rect.loc.x, rect.loc.y, rect.size.w, high);
        self.ground(from, bar, rect, out);
        let focused = self.layout.focus() == Some(id);
        let strength = if focused {
            1.0
        } else {
            config::TITLEBAR_INACTIVE
        };
        let mut piece = |piece, place: Rect, out: &mut Vec<Element>| {
            let from = out.len();
            layers(Plane::Piece(piece), out);
            for element in &mut out[from..] {
                put(element, place);
                element.opacity *= strength;
            }
        };
        piece(Piece::Title(client), title(bar), out);
        let pointer = &self.clients.bars.pointer;
        for (button, place) in buttons(bar) {
            let this = Some((id, button));
            // Held down it stays lit only while the pointer is on it.
            let lit = pointer.over == this && pointer.down.is_none_or(|d| Some(d) == this);
            if lit {
                out.push(self.light(button, place, pointer.down.is_some()));
            }
            let mark = match button {
                Button::Minimize => Mark::Minimize,
                Button::Maximize if self.layout.is_maximized(id) => Mark::Restore,
                Button::Maximize => Mark::Maximize,
                Button::Close => Mark::Close,
            };
            piece(Piece::Mark(mark), place, out);
        }
    }

    /// The same of a closed window's last picture, whose bar is empty.
    pub(in crate::desktop) fn frame_kept(
        &self,
        client: WindowRef,
        rect: Rect,
        out: &mut Vec<Element>,
        kept: impl FnOnce(Rect, &mut Vec<Element>),
    ) {
        let (inner, had) = self.clients.bars.kept(client, rect);
        let from = out.len();
        kept(inner, out);
        if had {
            let high = inner.loc.y - rect.loc.y;
            let bar = Rect::new(rect.loc.x, rect.loc.y, rect.size.w, high);
            self.ground(from, bar, rect, out);
        }
    }

    /// Lays a bar's ground over a window at `rect` whose client's part, which
    /// begins at `from`, ends under it. The corners are the whole window's.
    fn ground(&self, from: usize, bar: Rect, rect: Rect, out: &mut Vec<Element>) {
        for element in &mut out[from..] {
            element.clip = Some(rect);
        }
        let mut ground = Element::new(Content::Fill, bar, self.look.titlebar);
        ground.clip = Some(rect);
        out.push(ground);
    }

    /// The light behind a button's mark.
    fn light(&self, button: Button, place: Rect, down: bool) -> Element {
        let side = place.size.w.min(place.size.h) - 2 * INSET;
        let (x, y) = (
            place.loc.x + (place.size.w - side) / 2,
            place.loc.y + (place.size.h - side) / 2,
        );
        let (colour, opacity) = match button {
            Button::Close => (config::TITLEBAR_CLOSE, 0.9),
            _ => (contrast(self.look.titlebar), 0.14),
        };
        let mut light = Element::new(Content::Fill, Rect::new(x, y, side, side), colour);
        light.opacity = if down { opacity * 0.7 } else { opacity };
        (light.corner_radius, light.clip) = (side / 2, Some(light.rect));
        light
    }
}
