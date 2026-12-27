//! Dragging with the pointer: which window it holds and what that asks of the
//! layout. Pure: presses, motions and frames go in with their time, actions
//! come out. It asks for one layout change per picture, however many motions
//! a mouse reports meanwhile.

use std::time::Duration;

mod parts;
use parts::{client_part, float_sides, tile_edges};

use layout::{Action, Horizontal, Point, Rect, Size, Vertical, WindowId};

/// The pointer's left and right buttons, by evdev code.
pub const LEFT: u32 = 0x110;
pub const RIGHT: u32 = 0x111;

/// How far the pointer goes, along an axis, before that axis is dragged.
const THRESHOLD: i32 = 4;
/// How long the pointer stays at a side before the strip shows a column more,
/// and between one and the next.
const SCROLL: Duration = Duration::from_millis(500);
/// Two clicks within this time are a double click.
pub(super) const DOUBLE: Duration = Duration::from_millis(400);

/// The window a drag is begun on, as it is then.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub window: WindowId,
    pub rect: Rect,
    pub floating: bool,
    /// Of a float put against an edge of the screen: the size it has once it
    /// is dragged from there.
    pub loose: Option<Size>,
    /// Drawn small in the overview, `rect` being where: any window is then
    /// carried, and only that.
    pub zoomed: bool,
    /// A tile's place in its column, and how many share it.
    pub row: usize,
    pub rows: usize,
}

/// What of a window the pointer drags.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    /// All of a float.
    Whole,
    /// A tile, lifted out of the strip to be dropped.
    Lift,
    /// A tile's column edge and its row edge.
    Tile(Option<Horizontal>, Option<Vertical>),
    /// A float's sides: one, or two that meet in a corner.
    Float(Option<Horizontal>, Option<Vertical>),
}

#[derive(Debug)]
struct Held {
    target: Target,
    button: u32,
    part: Part,
    /// The monitor whose pictures pace it: the one the pointer is on.
    monitor: u32,
    from: Point,
    at: Point,
    /// The axes the pointer has gone far enough along.
    dragged: (bool, bool),
    /// What the layout was last asked.
    asked: Option<Action>,
    /// A change went to the layout and no picture has been taken since: the
    /// monitor that paced it then.
    gated: Option<u32>,
    /// Since when the pointer is where the strip scrolls from.
    edge: Option<Duration>,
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
    /// The window of the last right click that did not drag, and when.
    clicked: Option<(WindowId, Duration)>,
}

fn bit(button: u32) -> u8 {
    match button.checked_sub(LEFT) {
        Some(at @ 0..8) => 1 << at,
        _ => 0,
    }
}

/// `rect` with another size, `at` staying over the same part of it.
fn sized_about(rect: Rect, at: Point, size: Size) -> Rect {
    let along = |at: i32, start: i32, had: i32, has: i32| {
        let into = i64::from(at) - i64::from(start);
        let into = into * i64::from(has) / i64::from(had.max(1));
        at.saturating_sub(into as i32)
    };
    let x = along(at.x, rect.loc.x, rect.size.w, size.w);
    let y = along(at.y, rect.loc.y, rect.size.h, size.h);
    Rect::new(x, y, size.w, size.h)
}

impl Held {
    /// The window is at `now`, by its client's doing maybe: that is what the
    /// drag goes on from, but for what the pointer has already dragged.
    fn placed(&mut self, now: Rect) {
        let base = &mut self.target.rect;
        let moving = self.dragged.0 || self.dragged.1;
        match self.part {
            Part::Whole if !moving => *base = now,
            Part::Lift if !moving => {}
            Part::Whole | Part::Lift => base.size = now.size,
            Part::Tile(..) => {}
            Part::Float(side, edge) => {
                if side.is_none() || !self.dragged.0 {
                    (base.loc.x, base.size.w) = (now.loc.x, now.size.w);
                }
                if edge.is_none() || !self.dragged.1 {
                    (base.loc.y, base.size.h) = (now.loc.y, now.size.h);
                }
            }
        }
    }

    /// The layout action for where the pointer is, once it has gone far
    /// enough for one.
    fn wanted(&mut self) -> Option<Action> {
        let dx = self.at.x.saturating_sub(self.from.x);
        let dy = self.at.y.saturating_sub(self.from.y);
        self.dragged.0 |= dx.saturating_abs() >= THRESHOLD;
        self.dragged.1 |= dy.saturating_abs() >= THRESHOLD;
        let moving = self.dragged.0 || self.dragged.1;
        if self.part == Part::Whole
            && moving
            && let Some(size) = self.target.loose.take()
        {
            self.target.rect = sized_about(self.target.rect, self.from, size);
        }
        let window = self.target.window;
        let rect = self.target.rect;
        let width = |side| match side {
            Horizontal::Left => rect.size.w.saturating_sub(dx),
            Horizontal::Right => rect.size.w.saturating_add(dx),
        };
        let height = |edge| match edge {
            Vertical::Up => rect.size.h.saturating_sub(dy),
            Vertical::Down => rect.size.h.saturating_add(dy),
        };
        let moved = {
            let mut moved = rect;
            moved.loc.x = rect.loc.x.saturating_add(dx);
            moved.loc.y = rect.loc.y.saturating_add(dy);
            moving.then_some(moved)
        };
        match self.part {
            Part::Whole => moved.map(|rect| Action::DragFloating {
                window,
                rect,
                at: self.at,
            }),
            Part::Lift => moved.map(|rect| Action::Carry {
                window,
                rect,
                at: self.at,
            }),
            Part::Tile(side, edge) => {
                let side = side.filter(|_| self.dragged.0);
                let width = side.map(|side| (side, width(side)));
                let edge = edge.filter(|_| self.dragged.1);
                let height = edge.map(|edge| (edge, height(edge)));
                let any = width.is_some() || height.is_some();
                any.then_some(Action::ResizeTiled {
                    window,
                    width,
                    height,
                })
            }
            Part::Float(side, edge) => {
                let side_dragged = side.filter(|_| self.dragged.0);
                let edge_dragged = edge.filter(|_| self.dragged.1);
                let mut new = rect;
                if let Some(side) = side_dragged {
                    new.size.w = width(side);
                    if side == Horizontal::Left {
                        new.loc.x = rect.right().saturating_sub(new.size.w);
                    }
                }
                if let Some(edge) = edge_dragged {
                    new.size.h = height(edge);
                    if edge == Vertical::Up {
                        new.loc.y = rect.bottom().saturating_sub(new.size.h);
                    }
                }
                let any = side_dragged.is_some() || edge_dragged.is_some();
                any.then_some(Action::SizeFloating {
                    window,
                    rect: new,
                    from: (side, edge),
                })
            }
        }
    }

    /// The same, if the layout was not asked just that already.
    fn change(&mut self) -> Option<Action> {
        let wanted = self.wanted()?;
        if self.asked.as_ref() == Some(&wanted) {
            return None;
        }
        self.asked = Some(wanted.clone());
        self.gated = Some(self.monitor);
        Some(wanted)
    }
}

impl Grab {
    /// The window being dragged.
    pub fn window(&self) -> Option<WindowId> {
        self.held.as_ref().map(|h| h.target.window)
    }

    /// The `wp_cursor_shape_device_v1` shape of what is dragged.
    pub fn cursor(&self) -> Option<u32> {
        use Horizontal::{Left, Right};
        use Vertical::{Down, Up};
        let (side, edge) = match self.held.as_ref()?.part {
            Part::Whole | Part::Lift => return Some(17),
            Part::Tile(side, edge) => (side, edge),
            Part::Float(side, edge) => (side, edge),
        };
        Some(match (side, edge) {
            (Some(Left), None) => 25,
            (Some(Right), None) => 18,
            (None, Some(Up)) => 19,
            (None, Some(Down)) => 22,
            (Some(Left), Some(Up)) => 21,
            (Some(Right), Some(Up)) => 20,
            (Some(Left), Some(Down)) => 24,
            (Some(Right), Some(Down)) => 23,
            (None, None) => 17,
        })
    }

    /// A button went down on a window with `Mod` held: the left one moves a
    /// float or lifts a tile, the right one resizes. `None` where the button
    /// does nothing.
    pub fn press(
        &mut self,
        button: u32,
        target: Target,
        at: Point,
        monitor: u32,
        now: Duration,
    ) -> Option<Press> {
        let part = match button {
            LEFT if target.zoomed => Part::Lift,
            LEFT if target.floating => Part::Whole,
            LEFT => Part::Lift,
            RIGHT if target.floating => float_sides(target.rect, at),
            RIGHT => tile_edges(&target, at),
            _ => return None,
        };
        self.swallowed |= bit(button);
        let clicked = self.clicked.take();
        let again = button == RIGHT
            && clicked.is_some_and(|(window, then)| {
                window == target.window && now.saturating_sub(then) <= DOUBLE
            });
        if again {
            return Some(Press::Reset(Action::ResetSize(target.window)));
        }
        self.hold(button, target, part, monitor, at);
        Some(Press::Grabbed)
    }

    /// A client's own title bar or border, pressed with `button`: a move, or a
    /// resize by `edges`. Neither the press nor its release is swallowed.
    /// False where that drags nothing.
    pub fn take(
        &mut self,
        button: u32,
        target: Target,
        edges: Option<u32>,
        at: Point,
        monitor: u32,
    ) -> bool {
        let part = match edges {
            None if target.floating => Some(Part::Whole),
            None => Some(Part::Lift),
            Some(edges) => client_part(&target, edges),
        };
        let Some(part) = part else {
            return false;
        };
        self.clicked = None;
        self.hold(button, target, part, monitor, at);
        true
    }

    fn hold(&mut self, button: u32, target: Target, part: Part, monitor: u32, at: Point) {
        self.held = Some(Held {
            target,
            button,
            part,
            monitor,
            from: at,
            at,
            dragged: (false, false),
            asked: None,
            gated: None,
            edge: None,
        });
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
        let Some(mut held) = self.held.take_if(|h| h.button == button) else {
            return (kept, None);
        };
        let mut last = held.change();
        // Where the pointer let go says where a window lands.
        let (window, at) = (held.target.window, held.at);
        last = match held.asked {
            Some(Action::Carry { .. }) => Some(Action::Drop { window, at }),
            Some(Action::DragFloating { rect, .. }) => {
                Some(Action::DropFloating { window, rect, at })
            }
            _ => last,
        };
        // Only clicks of ours count towards a double one.
        if kept && button == RIGHT && held.dragged == (false, false) {
            self.clicked = Some((held.target.window, now));
        }
        (kept, last)
    }

    /// Where the held window is now, told before each thing that may ask for
    /// a change.
    pub fn placed(&mut self, now: Rect) {
        // Drawn small, it is not where the layout has it.
        if let Some(held) = self.held.as_mut().filter(|h| !h.target.zoomed) {
            held.placed(now);
        }
    }

    /// Whether what `button` holds was taken from the overview and not yet
    /// dragged: its release is then a click.
    pub fn clicked_small(&self, button: u32) -> bool {
        let small = |h: &Held| h.button == button && h.target.zoomed && h.asked.is_none();
        self.held.as_ref().is_some_and(small)
    }

    /// Whether what is held is a press on a window drawn small that has not
    /// been dragged: nothing yet for Esc to end.
    pub fn pressed_small(&self) -> bool {
        let small = |h: &Held| h.target.zoomed && h.asked.is_none();
        self.held.as_ref().is_some_and(small)
    }

    /// Whether what is held was taken from the overview.
    pub fn holds_small(&self) -> bool {
        self.held.as_ref().is_some_and(|h| h.target.zoomed)
    }

    /// The pointer moved, on monitor `monitor`.
    pub fn motion(&mut self, at: Point, monitor: u32) -> Option<Action> {
        let held = self.held.as_mut()?;
        (held.at, held.monitor) = (at, monitor);
        match held.gated {
            Some(_) => None,
            None => held.change(),
        }
    }

    /// Monitor `monitor` is due a picture: the change held back since the
    /// last one. The monitor the pointer has since left counts too: its
    /// picture may be the only one still to come.
    pub fn frame(&mut self, monitor: u32) -> Option<Action> {
        let held = self.held.as_mut()?;
        if held.monitor != monitor && held.gated != Some(monitor) {
            return None;
        }
        held.gated = None;
        held.change()
    }

    /// Whether the pointer is where the strip under it scrolls.
    pub fn at_edge(&mut self, yes: bool, now: Duration) {
        if let Some(held) = self.held.as_mut() {
            held.edge = yes.then(|| held.edge.unwrap_or(now));
        }
    }

    /// When the strip is to scroll, though nothing else happens. While a
    /// change waits for its picture, no time: the picture comes first.
    pub fn due(&self) -> Option<Duration> {
        let held = self.held.as_ref().filter(|h| h.gated.is_none())?;
        held.edge.map(|since| since + SCROLL)
    }

    /// Scrolls the strip if that is due.
    pub fn fire(&mut self, now: Duration) -> Option<Action> {
        self.due().filter(|&due| due <= now)?;
        let held = self.held.as_mut()?;
        (held.edge, held.gated) = (Some(now), Some(held.monitor));
        Some(Action::ScrollCarried)
    }

    /// Whether a frame is needed to go on.
    pub fn wants_frame(&self) -> bool {
        self.held.as_ref().is_some_and(|h| h.gated.is_some())
    }

    /// Ends the drag where it is, but a lifted tile goes back. The button's
    /// release is still not the clients'.
    pub fn cancel(&mut self) -> Option<Action> {
        self.clicked = None;
        let held = self.held.take()?;
        let window = held.target.window;
        match held.asked? {
            Action::Carry { .. } => Some(Action::PutBack(window)),
            Action::DragFloating { .. } => Some(Action::KeepFloating(window)),
            _ => None,
        }
    }

    /// Ends a drag of this window here and now, as a release does, with the
    /// button still down and not the clients': the last change. None of a
    /// lifted tile, which [`Grab::keep`] takes.
    pub fn end(&mut self, window: WindowId) -> Option<Action> {
        let ends = |h: &mut Held| h.target.window == window;
        self.held.take_if(ends).and_then(|mut held| held.change())
    }

    /// Asks that a lifted tile stay floating; the drag goes on moving it.
    pub fn keep(&mut self) -> Option<Action> {
        let held = self.held.as_mut()?;
        if held.part != Part::Lift || held.asked.is_none() || held.target.zoomed {
            return None;
        }
        (held.part, held.edge) = (Part::Whole, None);
        Some(Action::KeepFloating(held.target.window))
    }
}

#[cfg(test)]
mod tests;
