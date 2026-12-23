//! Dragging with the pointer: which window it holds and what that asks of the
//! layout. Pure: presses, motions and frames go in with their time, actions
//! come out. It asks for one layout change per picture, however many motions
//! a mouse reports meanwhile.

use std::time::Duration;

use layout::{Action, Horizontal, Logical, Point, Rect, Vertical, WindowId};

/// The pointer's left and right buttons, by evdev code.
pub const LEFT: u32 = 0x110;
pub const RIGHT: u32 = 0x111;

/// How far the pointer goes, along an axis, before that axis is dragged.
const THRESHOLD: i32 = 4;
/// Two clicks within this time are a double click.
const DOUBLE: Duration = Duration::from_millis(400);

/// The tile a drag is begun on, as it is then.
#[derive(Debug, Clone, Copy)]
pub struct Tile {
    pub window: WindowId,
    pub rect: Rect,
    pub row: usize,
    pub rows: usize,
}

/// The width and height the pointer asks for, by the edge dragged.
type Asked = (Option<(Horizontal, Logical)>, Option<(Vertical, Logical)>);

#[derive(Debug)]
struct Held {
    tile: Tile,
    /// The monitor whose pictures pace it.
    monitor: u32,
    from: Point,
    at: Point,
    /// The column edge dragged, and the row edge where there is one.
    side: Horizontal,
    edge: Option<Vertical>,
    /// The axes the pointer has gone far enough along.
    dragged: (bool, bool),
    /// What the layout was last asked.
    asked: Asked,
    /// A change went to the layout and no picture has been taken since.
    gated: bool,
}

/// What a press means to whoever makes it.
#[derive(Debug, PartialEq)]
pub enum Press {
    Grabbed,
    /// The second click of a double one: the window takes its default size.
    Reset(Action),
}

#[derive(Debug, Default)]
pub struct Grab {
    held: Option<Held>,
    /// Buttons, from `LEFT` up as bits, whose release is not for the clients.
    swallowed: u8,
    /// The window of the last click that did not drag, and when.
    clicked: Option<(WindowId, Duration)>,
}

fn bit(button: u32) -> u8 {
    match button.checked_sub(LEFT) {
        Some(at @ 0..8) => 1 << at,
        _ => 0,
    }
}

impl Held {
    fn asked_now(&mut self) -> Asked {
        let dx = self.at.x.saturating_sub(self.from.x);
        let dy = self.at.y.saturating_sub(self.from.y);
        self.dragged.0 |= dx.saturating_abs() >= THRESHOLD;
        self.dragged.1 |= dy.saturating_abs() >= THRESHOLD;
        let size = self.tile.rect.size;
        let width = self.dragged.0.then(|| match self.side {
            Horizontal::Left => (self.side, size.w.saturating_sub(dx)),
            Horizontal::Right => (self.side, size.w.saturating_add(dx)),
        });
        let height = self.edge.filter(|_| self.dragged.1).map(|edge| match edge {
            Vertical::Up => (edge, size.h.saturating_sub(dy)),
            Vertical::Down => (edge, size.h.saturating_add(dy)),
        });
        (width, height)
    }

    /// The layout action for where the pointer is, if that asks anything new.
    fn change(&mut self) -> Option<Action> {
        let asked = self.asked_now();
        if asked == self.asked {
            return None;
        }
        self.asked = asked;
        self.gated = true;
        Some(Action::ResizeTiled {
            window: self.tile.window,
            width: asked.0,
            height: asked.1,
        })
    }
}

/// The edges nearest the pointer. In a stack's first and last row, the only
/// edge with a neighbour.
fn edges(tile: &Tile, at: Point) -> (Horizontal, Option<Vertical>) {
    let r = tile.rect;
    let side = match at.x < r.loc.x.saturating_add(r.size.w / 2) {
        true => Horizontal::Left,
        false => Horizontal::Right,
    };
    let upper = at.y < r.loc.y.saturating_add(r.size.h / 2);
    let above = tile.row > 0;
    let below = tile.row + 1 < tile.rows;
    let edge = match (above, below) {
        (true, true) if upper => Some(Vertical::Up),
        (_, true) => Some(Vertical::Down),
        (true, false) => Some(Vertical::Up),
        (false, false) => None,
    };
    (side, edge)
}

impl Grab {
    /// The window being dragged.
    pub fn window(&self) -> Option<WindowId> {
        self.held.as_ref().map(|h| h.tile.window)
    }

    /// The `wp_cursor_shape_device_v1` shape of what is dragged.
    pub fn cursor(&self) -> Option<u32> {
        let held = self.held.as_ref()?;
        Some(match (held.side, held.edge) {
            (Horizontal::Left, None) => 25,
            (Horizontal::Right, None) => 18,
            (Horizontal::Left, Some(Vertical::Up)) => 21,
            (Horizontal::Right, Some(Vertical::Up)) => 20,
            (Horizontal::Left, Some(Vertical::Down)) => 24,
            (Horizontal::Right, Some(Vertical::Down)) => 23,
        })
    }

    /// The right button went down on a tile with `Mod` held.
    pub fn press(&mut self, tile: Tile, at: Point, monitor: u32, now: Duration) -> Press {
        self.swallowed |= bit(RIGHT);
        let again = self.clicked.take().is_some_and(|(window, then)| {
            window == tile.window && now.saturating_sub(then) <= DOUBLE
        });
        if again {
            return Press::Reset(Action::ResetSize(tile.window));
        }
        let (side, edge) = edges(&tile, at);
        self.held = Some(Held {
            tile,
            monitor,
            from: at,
            at,
            side,
            edge,
            dragged: (false, false),
            asked: (None, None),
            gated: false,
        });
        Press::Grabbed
    }

    /// Another button went down while something is held: whether it is kept
    /// from the clients.
    pub fn pressed(&mut self, button: u32) -> bool {
        let keep = self.held.is_some() && bit(button) != 0;
        if keep {
            self.swallowed |= bit(button);
        } else {
            self.swallowed &= !bit(button);
        }
        keep
    }

    /// A button came up: whether it was kept from the clients, and the last
    /// change, if this ends the drag.
    pub fn release(&mut self, button: u32, now: Duration) -> (bool, Option<Action>) {
        let kept = self.swallowed & bit(button) != 0;
        self.swallowed &= !bit(button);
        if button != RIGHT {
            return (kept, None);
        }
        let Some(mut held) = self.held.take() else {
            return (kept, None);
        };
        let last = held.change();
        if held.dragged == (false, false) {
            self.clicked = Some((held.tile.window, now));
        }
        (kept, last)
    }

    /// The pointer moved.
    pub fn motion(&mut self, at: Point) -> Option<Action> {
        let held = self.held.as_mut()?;
        held.at = at;
        match held.gated {
            true => None,
            false => held.change(),
        }
    }

    /// Monitor `monitor` is due a picture: the change held back since the
    /// last one.
    pub fn frame(&mut self, monitor: u32) -> Option<Action> {
        let held = self.held.as_mut().filter(|h| h.monitor == monitor)?;
        held.gated = false;
        held.change()
    }

    /// Whether a frame is needed to go on.
    pub fn wants_frame(&self) -> bool {
        self.held.as_ref().is_some_and(|h| h.gated)
    }

    /// Ends the drag where it is. The button's release is still not the
    /// clients'.
    pub fn cancel(&mut self) {
        self.held = None;
        self.clicked = None;
    }
}

#[cfg(test)]
mod tests;
