//! What of a frozen picture is to be a screenshot: a region dragged on one
//! monitor, a window clicked, or a whole monitor. Pure: the pointer, buttons
//! and keys go in, and what to do comes out. Places are logical, among the
//! monitors, as they were when it opened.

use layout::{Point, Rect};

use crate::input::bindings::key;

/// How far the pointer goes with the button down before it drags: less is a
/// click by a hand that was not still.
const CLICK: i32 = 4;

pub const LEFT_BUTTON: u32 = 0x110;
pub const RIGHT_BUTTON: u32 = 0x111;

/// A window as it was when the picture was frozen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// Whatever names it for who opened the picker.
    pub window: u32,
    pub monitor: u32,
    pub rect: Rect,
}

/// What the screenshot is to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// Of monitor `monitor`, at a place among the monitors.
    Region {
        monitor: u32,
        rect: Rect,
    },
    Window(u32),
    Monitor(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Stay,
    /// Something else is marked now.
    Changed,
    Leave,
    Take(Taken),
}

/// What stands out from the dimmed picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marked {
    Region { monitor: u32, rect: Rect },
    Window(Target),
}

/// The button went down here.
#[derive(Clone, Copy, Debug)]
struct Pressed {
    at: Point,
    monitor: u32,
    bounds: Rect,
    /// It went far enough to be no click.
    dragged: bool,
}

#[derive(Debug, Default)]
pub struct Picker {
    monitors: Vec<(u32, Rect)>,
    windows: Vec<Target>,
    pointer: Option<Point>,
    pressed: Option<Pressed>,
}

fn holds(rect: Rect, at: Point) -> bool {
    (rect.loc.x..rect.right()).contains(&at.x) && (rect.loc.y..rect.bottom()).contains(&at.y)
}

/// From one corner to the other, both in it, no further than `bounds`.
fn between(a: Point, b: Point, bounds: Rect) -> Rect {
    let within = |v: i32, from: i32, to: i32| v.max(from).min(to - 1);
    let bx = within(b.x, bounds.loc.x, bounds.right());
    let by = within(b.y, bounds.loc.y, bounds.bottom());
    let (x, y) = (a.x.min(bx), a.y.min(by));
    Rect::new(x, y, (a.x - bx).abs() + 1, (a.y - by).abs() + 1)
}

impl Picker {
    /// `windows` go from the topmost down.
    pub fn new(monitors: Vec<(u32, Rect)>, windows: Vec<Target>, pointer: Option<Point>) -> Self {
        Picker {
            monitors,
            windows,
            pointer,
            pressed: None,
        }
    }

    pub fn windows(&self) -> &[Target] {
        &self.windows
    }

    /// The monitor the pointer is on.
    pub fn monitor(&self) -> Option<u32> {
        self.pointer.and_then(|at| self.monitor_at(at)).map(|m| m.0)
    }

    fn monitor_at(&self, at: Point) -> Option<(u32, Rect)> {
        let mut monitors = self.monitors.iter();
        monitors.find(|(_, bounds)| holds(*bounds, at)).copied()
    }

    pub fn marked(&self) -> Option<Marked> {
        let at = self.pointer?;
        match self.pressed {
            Some(pressed) if pressed.dragged => Some(Marked::Region {
                monitor: pressed.monitor,
                rect: between(pressed.at, at, pressed.bounds),
            }),
            // A press that may yet be a click is on what it went down on.
            pressed => {
                let at = pressed.map_or(at, |p| p.at);
                let (monitor, _) = self.monitor_at(at)?;
                let mut windows = self.windows.iter();
                let under = windows.find(|w| w.monitor == monitor && holds(w.rect, at));
                under.copied().map(Marked::Window)
            }
        }
    }

    pub fn moved(&mut self, to: Point) -> Answer {
        let before = self.marked();
        self.pointer = Some(to);
        if let Some(pressed) = &mut self.pressed {
            let (dx, dy) = (to.x - pressed.at.x, to.y - pressed.at.y);
            pressed.dragged |= dx.abs().max(dy.abs()) >= CLICK;
        }
        match self.marked() == before {
            true => Answer::Stay,
            false => Answer::Changed,
        }
    }

    /// The pointer left all monitors: a drag keeps where it was last.
    pub fn left(&mut self) -> Answer {
        if self.pressed.is_some() || self.pointer.is_none() {
            return Answer::Stay;
        }
        self.pointer = None;
        Answer::Changed
    }

    pub fn button(&mut self, code: u32, pressed: bool) -> Answer {
        match (code, pressed) {
            (RIGHT_BUTTON, true) => Answer::Leave,
            (LEFT_BUTTON, true) => {
                let on = self.pointer.and_then(|at| Some((at, self.monitor_at(at)?)));
                self.pressed = on.map(|(at, (monitor, bounds))| Pressed {
                    at,
                    monitor,
                    bounds,
                    dragged: false,
                });
                Answer::Stay
            }
            (LEFT_BUTTON, false) if self.pressed.is_some() => {
                let marked = self.marked();
                self.pressed = None;
                match marked {
                    Some(Marked::Region { monitor, rect }) => {
                        Answer::Take(Taken::Region { monitor, rect })
                    }
                    Some(Marked::Window(target)) => Answer::Take(Taken::Window(target.window)),
                    // On the background, which is nothing to take.
                    None => Answer::Stay,
                }
            }
            _ => Answer::Stay,
        }
    }

    /// A key going down; `focused` is the monitor to take when the pointer is
    /// on none.
    pub fn key(&self, code: u32, focused: Option<u32>) -> Answer {
        match code {
            key::ESC | key::PRINT => Answer::Leave,
            key::ENTER | key::KEYPAD_ENTER => match self.monitor().or(focused) {
                Some(monitor) => Answer::Take(Taken::Monitor(monitor)),
                None => Answer::Leave,
            },
            _ => Answer::Stay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Rect = Rect::new(0, 0, 100, 100);
    const B: Rect = Rect::new(100, 0, 200, 100);

    fn at(x: i32, y: i32) -> Point {
        Point { x, y }
    }

    fn window(window: u32, monitor: u32, rect: Rect) -> Target {
        Target {
            window,
            monitor,
            rect,
        }
    }

    /// Two monitors; one window on the first, one hanging over from the
    /// second onto it.
    fn picker() -> Picker {
        let windows = vec![
            window(7, 1, Rect::new(10, 10, 40, 40)),
            window(8, 2, Rect::new(80, 10, 100, 40)),
        ];
        Picker::new(vec![(1, A), (2, B)], windows, Some(at(5, 5)))
    }

    fn drag(picker: &mut Picker, from: Point, to: Point) -> Answer {
        picker.moved(from);
        picker.button(LEFT_BUTTON, true);
        picker.moved(to);
        picker.button(LEFT_BUTTON, false)
    }

    #[test]
    fn a_drag_takes_both_corners_whichever_way_it_goes() {
        let rect = Rect::new(20, 30, 41, 21);
        let region = Answer::Take(Taken::Region { monitor: 1, rect });
        assert_eq!(drag(&mut picker(), at(20, 30), at(60, 50)), region);
        assert_eq!(drag(&mut picker(), at(60, 50), at(20, 30)), region);
    }

    #[test]
    fn a_region_stays_on_the_monitor_it_began_on() {
        let rect = Rect::new(90, 90, 10, 10);
        let region = Answer::Take(Taken::Region { monitor: 1, rect });
        assert_eq!(drag(&mut picker(), at(90, 90), at(250, 400)), region);
        let rect = Rect::new(100, 0, 11, 11);
        let region = Answer::Take(Taken::Region { monitor: 2, rect });
        assert_eq!(drag(&mut picker(), at(110, 10), at(-50, -50)), region);
    }

    #[test]
    fn a_click_takes_the_window_it_went_down_on() {
        let mut p = picker();
        assert_eq!(p.moved(at(49, 20)), Answer::Changed);
        assert_eq!(
            p.marked(),
            Some(Marked::Window(window(7, 1, Rect::new(10, 10, 40, 40))))
        );
        p.button(LEFT_BUTTON, true);
        assert_eq!(
            p.moved(at(51, 20)),
            Answer::Stay,
            "a hand that is not still"
        );
        assert_eq!(p.button(LEFT_BUTTON, false), Answer::Take(Taken::Window(7)));
    }

    #[test]
    fn a_drag_back_to_where_it_began_is_no_click() {
        let mut p = picker();
        p.moved(at(20, 20));
        p.button(LEFT_BUTTON, true);
        p.moved(at(40, 20));
        p.moved(at(20, 20));
        let rect = Rect::new(20, 20, 1, 1);
        let region = Answer::Take(Taken::Region { monitor: 1, rect });
        assert_eq!(p.button(LEFT_BUTTON, false), region);
    }

    #[test]
    fn a_window_is_marked_only_on_its_own_monitor() {
        let mut p = picker();
        p.moved(at(90, 20));
        assert_eq!(p.marked(), None);
        p.moved(at(110, 20));
        assert!(matches!(p.marked(), Some(Marked::Window(w)) if w.window == 8));
    }

    #[test]
    fn a_click_on_the_background_takes_nothing() {
        let mut p = picker();
        p.moved(at(60, 80));
        p.button(LEFT_BUTTON, true);
        assert_eq!(p.button(LEFT_BUTTON, false), Answer::Stay);
        assert_eq!(p.button(LEFT_BUTTON, false), Answer::Stay, "none is down");
    }

    #[test]
    fn enter_takes_the_monitor_under_the_pointer_or_the_focused_one() {
        let mut p = picker();
        let taken = |n| Answer::Take(Taken::Monitor(n));
        p.moved(at(150, 5));
        assert_eq!(p.key(key::ENTER, Some(1)), taken(2));
        p.left();
        assert_eq!(p.key(key::KEYPAD_ENTER, Some(1)), taken(1));
        assert_eq!(p.key(key::ENTER, None), Answer::Leave);
    }

    #[test]
    fn escape_print_and_the_right_button_leave() {
        let mut p = picker();
        assert_eq!(p.key(key::ESC, None), Answer::Leave);
        assert_eq!(p.key(key::PRINT, None), Answer::Leave);
        assert_eq!(p.key(key::Q, None), Answer::Stay);
        assert_eq!(p.button(RIGHT_BUTTON, true), Answer::Leave);
        assert_eq!(p.button(0x112, true), Answer::Stay);
    }

    #[test]
    fn a_pointer_that_leaves_marks_nothing_unless_it_drags() {
        let mut p = picker();
        p.moved(at(20, 20));
        assert_eq!(p.left(), Answer::Changed);
        assert_eq!(p.marked(), None);
        assert_eq!(p.left(), Answer::Stay);
        p.moved(at(20, 20));
        p.button(LEFT_BUTTON, true);
        p.moved(at(40, 40));
        assert_eq!(p.left(), Answer::Stay);
        assert!(matches!(p.marked(), Some(Marked::Region { .. })));
    }
}
