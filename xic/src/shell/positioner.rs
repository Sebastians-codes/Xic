//! Where a popup goes: a point on a rectangle of its parent, and the side of
//! that point the popup grows to, adjusted to stay on the screen as far as
//! the client allows.

use crate::surface::Rect;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Positioner {
    pub size: Option<(i32, i32)>,
    pub anchor_rect: Option<Rect>,
    /// `xdg_positioner.anchor` and `.gravity`, 0 to 8.
    pub anchor: u32,
    pub gravity: u32,
    pub offset: (i32, i32),
    /// `xdg_positioner.constraint_adjustment`: what may be done when it
    /// would not fit.
    pub adjust: u32,
}

/// The bits of `constraint_adjustment`, for the x axis; y is the next one up.
const SLIDE: u32 = 1;
const FLIP: u32 = 4;
const RESIZE: u32 = 16;

/// One axis of a placement: the anchor rectangle's side, the anchor and
/// gravity (-1, 0, 1), the popup's length and the offset.
#[derive(Clone, Copy)]
struct Axis {
    from: i64,
    length: i64,
    anchor: i64,
    gravity: i64,
    size: i64,
    offset: i64,
}

impl Axis {
    fn start(self) -> i64 {
        let point = self.from + self.length * (self.anchor + 1) / 2;
        point + self.size * (self.gravity - 1) / 2 + self.offset
    }

    fn flipped(self) -> Self {
        Axis {
            anchor: -self.anchor,
            gravity: -self.gravity,
            offset: -self.offset,
            ..self
        }
    }

    /// Start and length within `bounds` (from, length), adjusted by what
    /// `allowed` has of this axis' bits.
    fn within(self, bounds: Option<(i64, i64)>, allowed: u32) -> (i32, i32) {
        let (mut start, mut size) = (self.start(), self.size);
        if let Some((low, room)) = bounds {
            let high = low + room;
            let fits = |start: i64, size: i64| start >= low && start + size <= high;
            if !fits(start, size) && allowed & FLIP != 0 {
                let other = self.flipped().start();
                if fits(other, size) {
                    start = other;
                }
            }
            if !fits(start, size) && allowed & SLIDE != 0 {
                start = start.min(high - size).max(low);
            }
            if !fits(start, size) && allowed & RESIZE != 0 {
                let (from, to) = (start.max(low), (start + size).min(high));
                if to > from {
                    (start, size) = (from, to - from);
                }
            }
        }
        let narrow = |v: i64| v.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
        (narrow(start), narrow(size))
    }
}

/// -1, 0 or 1 along x and y for an anchor or gravity value.
fn direction(value: u32) -> (i64, i64) {
    let x = match value {
        3 | 5 | 6 => -1,
        4 | 7 | 8 => 1,
        _ => 0,
    };
    let y = match value {
        1 | 5 | 7 => -1,
        2 | 6 | 8 => 1,
        _ => 0,
    };
    (x, y)
}

impl Positioner {
    /// The popup's rectangle in the parent's window geometry, kept inside
    /// `screen` (in the same coordinates) as far as allowed; `None` until
    /// size and anchor rectangle are set.
    pub fn place(&self, screen: Option<Rect>) -> Option<Rect> {
        let (width, height) = self.size?;
        let on = self.anchor_rect?;
        let (anchor, gravity) = (direction(self.anchor), direction(self.gravity));
        let x = Axis {
            from: on.x.into(),
            length: on.width.into(),
            anchor: anchor.0,
            gravity: gravity.0,
            size: width.into(),
            offset: self.offset.0.into(),
        };
        let y = Axis {
            from: on.y.into(),
            length: on.height.into(),
            anchor: anchor.1,
            gravity: gravity.1,
            size: height.into(),
            offset: self.offset.1.into(),
        };
        let (x, width) = x.within(screen.map(|s| (s.x.into(), s.width.into())), self.adjust);
        let screen = screen.map(|s| (s.y.into(), s.height.into()));
        let (y, height) = y.within(screen, self.adjust >> 1);
        Some(Rect::new(x, y, width, height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(anchor: u32, gravity: u32) -> Rect {
        let positioner = Positioner {
            size: Some((10, 20)),
            anchor_rect: Some(Rect::new(100, 200, 40, 60)),
            anchor,
            gravity,
            offset: (1, 2),
            adjust: 0,
        };
        positioner.place(None).unwrap()
    }

    #[test]
    fn centred_on_the_middle_by_default() {
        assert_eq!(place(0, 0), Rect::new(116, 222, 10, 20));
    }

    #[test]
    fn hangs_below_the_bottom_left_corner() {
        // anchor bottom_left, gravity bottom_right: a menu.
        assert_eq!(place(6, 8), Rect::new(101, 262, 10, 20));
    }

    #[test]
    fn grows_up_and_left_of_the_top_right_corner() {
        assert_eq!(place(7, 5), Rect::new(131, 182, 10, 20));
    }

    #[test]
    fn incomplete_or_extreme_values_are_survived() {
        assert_eq!(Positioner::default().place(None), None);
        let far = Positioner {
            size: Some((i32::MAX, 1)),
            anchor_rect: Some(Rect::new(i32::MAX, 0, i32::MAX, 1)),
            anchor: 4,
            gravity: 4,
            offset: (i32::MAX, 0),
            adjust: 63,
        };
        assert_eq!(far.place(None).unwrap().x, i32::MAX);
    }
}

#[cfg(test)]
mod constraints {
    use super::*;

    /// A 10x10 popup right of and below the point (95, 95) of a 100x100
    /// screen.
    fn corner(adjust: u32) -> Rect {
        let positioner = Positioner {
            size: Some((10, 10)),
            anchor_rect: Some(Rect::new(95, 95, 0, 0)),
            anchor: 0,
            gravity: 8,
            offset: (0, 0),
            adjust,
        };
        positioner.place(Some(Rect::new(0, 0, 100, 100))).unwrap()
    }

    #[test]
    fn each_axis_follows_its_own_bits() {
        assert_eq!(corner(0), Rect::new(95, 95, 10, 10));
        // flip y only.
        assert_eq!(corner(8), Rect::new(95, 85, 10, 10));
        // slide x, resize y.
        assert_eq!(corner(1 | 32), Rect::new(90, 95, 10, 5));
    }

    #[test]
    fn a_popup_larger_than_the_screen_starts_at_its_edge_and_shrinks() {
        let positioner = Positioner {
            size: Some((300, 10)),
            anchor_rect: Some(Rect::new(50, 0, 0, 0)),
            anchor: 0,
            gravity: 8,
            offset: (0, 0),
            adjust: 1 | 16,
        };
        let placed = positioner.place(Some(Rect::new(0, 0, 100, 100)));
        assert_eq!(placed, Some(Rect::new(0, 0, 100, 10)));
    }
}
