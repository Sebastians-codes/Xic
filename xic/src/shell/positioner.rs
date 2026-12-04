//! Where a popup goes: a point on a rectangle of its parent, and the side of
//! that point the popup grows to. Constraint adjustments are not applied.

use crate::surface::Rect;

#[derive(Debug, Clone, Copy, Default)]
pub struct Positioner {
    pub size: Option<(i32, i32)>,
    pub anchor_rect: Option<Rect>,
    /// `xdg_positioner.anchor` and `.gravity`, 0 to 8.
    pub anchor: u32,
    pub gravity: u32,
    pub offset: (i32, i32),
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
    /// The popup's rectangle in the parent's window geometry; `None` until
    /// size and anchor rectangle are set.
    pub fn place(&self) -> Option<Rect> {
        let (width, height) = self.size?;
        let on = self.anchor_rect?;
        let (anchor, gravity) = (direction(self.anchor), direction(self.gravity));
        let along = |from: i32, length: i32, anchor: i64, gravity: i64, size: i32, offset: i32| {
            let (from, length, size) = (i64::from(from), i64::from(length), i64::from(size));
            let point = from + length * (anchor + 1) / 2;
            let start = point + size * (gravity - 1) / 2 + i64::from(offset);
            start.clamp(i32::MIN.into(), i32::MAX.into()) as i32
        };
        let x = along(on.x, on.width, anchor.0, gravity.0, width, self.offset.0);
        let y = along(on.y, on.height, anchor.1, gravity.1, height, self.offset.1);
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
        };
        positioner.place().unwrap()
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
        assert_eq!(Positioner::default().place(), None);
        let far = Positioner {
            size: Some((i32::MAX, 1)),
            anchor_rect: Some(Rect::new(i32::MAX, 0, i32::MAX, 1)),
            anchor: 4,
            gravity: 4,
            offset: (i32::MAX, 0),
        };
        assert_eq!(far.place().unwrap().x, i32::MAX);
    }
}
