//! Rounded corners: how much of a pixel a rectangle with them covers. The
//! Vulkan fragment shader works out the same, so both renderers draw the same
//! edge.

use layout::Rect;

/// The radius a rectangle can have of the one asked for.
pub fn radius(shape: Rect, asked: i32) -> i32 {
    asked.clamp(0, (shape.size.w.min(shape.size.h) / 2).max(0))
}

/// How much of the pixel at `(x, y)` the `shape` with corners of `radius`
/// covers, from 0 to 1, for a pixel inside the rectangle: by the distance of
/// its middle from the rounded edge.
pub fn coverage(shape: Rect, radius: i32, x: i32, y: i32) -> f32 {
    let r = self::radius(shape, radius) as f32;
    let beyond = |at: i32, from: i32, length: i32| {
        let half = length as f32 / 2.0;
        ((at - from) as f32 + 0.5 - half).abs() - (half - r)
    };
    let qx = beyond(x, shape.loc.x, shape.size.w);
    let qy = beyond(y, shape.loc.y, shape.size.h);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let distance = outside + qx.max(qy).min(0.0) - r;
    (0.5 - distance).clamp(0.0, 1.0)
}

/// How wide the corners are in the row at `y`: 0 for a row that has none.
pub fn corners_in(shape: Rect, radius: i32, y: i32) -> i32 {
    let r = self::radius(shape, radius);
    let near = y < shape.loc.y + r || y >= shape.bottom() - r;
    if near { r } else { 0 }
}

/// The rectangle inside a border of `width`, and the radius of its corners.
pub fn inside(shape: Rect, radius: i32, width: i32) -> (Rect, i32) {
    let (w, h) = (shape.size.w - 2 * width, shape.size.h - 2 * width);
    let inner = Rect::new(shape.loc.x + width, shape.loc.y + width, w.max(0), h.max(0));
    (inner, (self::radius(shape, radius) - width).max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPE: Rect = Rect::new(10, 20, 40, 30);

    #[test]
    fn covers_the_middle_and_straight_edges_whole_and_no_corner() {
        for (x, y) in [(30, 35), (10, 35), (49, 35), (30, 20), (30, 49), (18, 28)] {
            assert_eq!(coverage(SHAPE, 8, x, y), 1.0, "{x},{y}");
        }
        for (x, y) in [(10, 20), (49, 20), (10, 49), (49, 49)] {
            assert_eq!(coverage(SHAPE, 8, x, y), 0.0, "{x},{y}");
        }
    }

    #[test]
    fn the_edge_of_a_corner_is_covered_in_part_the_same_at_all_four() {
        let at = coverage(SHAPE, 8, 12, 22);
        assert!(at > 0.0 && at < 1.0, "{at}");
        for (x, y) in [(47, 22), (12, 47), (47, 47)] {
            assert_eq!(coverage(SHAPE, 8, x, y), at);
        }
    }

    #[test]
    fn no_radius_covers_every_pixel_and_a_huge_one_is_cut_down() {
        assert_eq!(coverage(SHAPE, 0, 10, 20), 1.0);
        assert_eq!(radius(SHAPE, 1000), 15);
        assert_eq!(radius(SHAPE, -3), 0);
        assert_eq!(corners_in(SHAPE, 8, 27), 8);
        assert_eq!(corners_in(SHAPE, 8, 28), 0);
        assert_eq!(inside(SHAPE, 8, 3), (Rect::new(13, 23, 34, 24), 5));
    }
}
