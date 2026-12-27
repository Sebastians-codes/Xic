//! Which part of a window a press or a client's request takes hold of.

use layout::{Horizontal, Point, Rect, Vertical};

use super::{Part, Target};

/// The edges of a tile nearest the pointer. In a stack's first and last row,
/// the only edge with a neighbour.
pub(super) fn tile_edges(target: &Target, at: Point) -> Part {
    let r = target.rect;
    let side = match at.x < r.loc.x.saturating_add(r.size.w / 2) {
        true => Horizontal::Left,
        false => Horizontal::Right,
    };
    let upper = at.y < r.loc.y.saturating_add(r.size.h / 2);
    let above = target.row > 0;
    let below = target.row + 1 < target.rows;
    let edge = match (above, below) {
        (true, true) if upper => Some(Vertical::Up),
        (_, true) => Some(Vertical::Down),
        (true, false) => Some(Vertical::Up),
        (false, false) => None,
    };
    Part::Tile(Some(side), edge)
}

/// The part a client's border stands for, by `xdg_toplevel.resize_edge`'s
/// bits. A tile has no edge where no neighbour is.
pub(super) fn client_part(target: &Target, edges: u32) -> Option<Part> {
    let pick = |low: u32, high: u32| (edges & low != 0, edges & high != 0);
    let side = match pick(4, 8) {
        (true, _) => Some(Horizontal::Left),
        (_, true) => Some(Horizontal::Right),
        _ => None,
    };
    let edge = match pick(1, 2) {
        (true, _) => Some(Vertical::Up),
        (_, true) => Some(Vertical::Down),
        _ => None,
    };
    if target.floating {
        return Some(Part::Float(side, edge));
    }
    let edge = edge.filter(|&e| match e {
        Vertical::Up => target.row > 0,
        Vertical::Down => target.row + 1 < target.rows,
    });
    (side.is_some() || edge.is_some()).then_some(Part::Tile(side, edge))
}

/// The `wp_cursor_shape_device_v1` shape for what is dragged.
pub(super) fn shape(part: Part) -> u32 {
    use Horizontal::{Left, Right};
    use Vertical::{Down, Up};
    let (Part::Tile(side, edge) | Part::Float(side, edge)) = part else {
        return 17;
    };
    match (side, edge) {
        (Some(Left), None) => 25,
        (Some(Right), None) => 18,
        (None, Some(Up)) => 19,
        (None, Some(Down)) => 22,
        (Some(Left), Some(Up)) => 21,
        (Some(Right), Some(Up)) => 20,
        (Some(Left), Some(Down)) => 24,
        (Some(Right), Some(Down)) => 23,
        (None, None) => 17,
    }
}

/// The same for these edges of a window; `None` if none of them can be moved.
pub fn shape_of(target: &Target, edges: u32) -> Option<u32> {
    let part = client_part(target, edges).filter(|_| edges != 0)?;
    Some(shape(part))
}

/// The sides of a float the pointer is by: by thirds, and the nearest corner
/// from the middle.
pub(super) fn float_sides(rect: Rect, at: Point) -> Part {
    // Which third of a length: -1, 0 or 1.
    let third = |p: i32, start: i32, len: i32| {
        let along = i64::from(p) - i64::from(start);
        match (along * 3 < i64::from(len), along * 3 >= i64::from(len) * 2) {
            (true, _) => -1,
            (_, true) => 1,
            _ => 0,
        }
    };
    let mut x = third(at.x, rect.loc.x, rect.size.w);
    let mut y = third(at.y, rect.loc.y, rect.size.h);
    if (x, y) == (0, 0) {
        x = if at.x < rect.loc.x + rect.size.w / 2 {
            -1
        } else {
            1
        };
        y = if at.y < rect.loc.y + rect.size.h / 2 {
            -1
        } else {
            1
        };
    }
    let side = [Some(Horizontal::Left), None, Some(Horizontal::Right)];
    let edge = [Some(Vertical::Up), None, Some(Vertical::Down)];
    Part::Float(side[(x + 1) as usize], edge[(y + 1) as usize])
}
