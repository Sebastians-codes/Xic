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
    (0.5 - distance(shape, radius, x, y)).clamp(0.0, 1.0)
}

/// How wide the corners are in the row at `y`: 0 for a row that has none.
pub fn corners_in(shape: Rect, radius: i32, y: i32) -> i32 {
    let r = self::radius(shape, radius);
    let near = y < shape.loc.y + r || y >= shape.bottom() - r;
    if near { r } else { 0 }
}

/// How far the middle of the pixel at `(x, y)` is outside `shape` with corners
/// of `radius`; negative inside.
pub fn distance(shape: Rect, radius: i32, x: i32, y: i32) -> f32 {
    let r = self::radius(shape, radius) as f32;
    let beyond = |at: i32, from: i32, length: i32| {
        let half = length as f32 / 2.0;
        ((at - from) as f32 + 0.5 - half).abs() - (half - r)
    };
    let qx = beyond(x, shape.loc.x, shape.size.w);
    let qy = beyond(y, shape.loc.y, shape.size.h);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    outside + qx.max(qy).min(0.0) - r
}

/// How dark the shadow of `shape` is at a pixel, 0 to 1: its edge spread
/// `blur` to either side, hanging `offset` lower, and nothing of it where the
/// shape itself covers.
pub fn shade(shape: Rect, radius: i32, (blur, offset): (i32, i32), x: i32, y: i32) -> f32 {
    let blur = (blur as f32).max(0.5);
    let below = distance(shape, radius, x, y - offset);
    let t = ((below + blur) / (2.0 * blur)).clamp(0.0, 1.0);
    let spread = 1.0 - t * t * (3.0 - 2.0 * t);
    spread * (1.0 - coverage(shape, radius, x, y))
}

/// The unit vector along `angle` degrees, right being 0 and down 90.
pub fn direction(angle: i32) -> (f32, f32) {
    let (sin, cos) = (angle.rem_euclid(360) as f32).to_radians().sin_cos();
    (cos, sin)
}

/// How far a gradient along `direction` across `shape` has come at a pixel, 0
/// at the side it starts from to 1 at the other.
pub fn along(shape: Rect, (cos, sin): (f32, f32), x: i32, y: i32) -> f32 {
    let (w, h) = (shape.size.w as f32, shape.size.h as f32);
    let reach = (cos.abs() * w + sin.abs() * h).max(1.0);
    let from_middle = |at: i32, from: i32, length: f32| (at - from) as f32 + 0.5 - length / 2.0;
    let across = cos * from_middle(x, shape.loc.x, w) + sin * from_middle(y, shape.loc.y, h);
    (across / reach + 0.5).clamp(0.0, 1.0)
}

/// Where the shadow of `shape` shows, of all it may reach (`bounds`): four
/// strips around what the shape surely covers.
pub fn around(bounds: Rect, shape: Rect, radius: i32) -> [Rect; 4] {
    let r = self::radius(shape, radius).max(1);
    let left = (shape.loc.x + r).clamp(bounds.loc.x, bounds.right());
    let right = (shape.right() - r).clamp(left, bounds.right());
    let top = (shape.loc.y + r).clamp(bounds.loc.y, bounds.bottom());
    let bottom = (shape.bottom() - r).clamp(top, bounds.bottom());
    let (x, w) = (bounds.loc.x, bounds.size.w);
    [
        Rect::new(x, bounds.loc.y, w, top - bounds.loc.y),
        Rect::new(x, bottom, w, bounds.bottom() - bottom),
        Rect::new(x, top, left - x, bottom - top),
        Rect::new(right, top, bounds.right() - right, bottom - top),
    ]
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

    #[test]
    fn a_shadow_fades_outwards_hangs_low_and_is_none_where_the_shape_is() {
        let shade = |x, y| shade(SHAPE, 8, (6, 4), x, y);
        assert_eq!(shade(30, 35), 0.0);
        // Below it, it starts dark and ends `blur` past where it hangs.
        assert!(shade(30, 50) > shade(30, 54) && shade(30, 54) > shade(30, 58));
        assert!(shade(30, 58) > 0.0);
        assert_eq!(shade(30, 60), 0.0);
        // Above, it reaches less far than below.
        assert!(shade(30, 19) < shade(30, 50));
        // The corner the shape leaves open shows it.
        assert!(shade(10, 49) > 0.0);
    }

    #[test]
    fn the_strips_of_a_shadow_hold_all_of_it_and_not_the_middle() {
        let bounds = Rect::new(4, 18, 52, 42);
        let strips = around(bounds, SHAPE, 8);
        let has = |x, y| {
            let at = |s: &Rect| x >= s.loc.x && x < s.right() && y >= s.loc.y && y < s.bottom();
            strips.iter().filter(|s| at(s)).count()
        };
        for y in bounds.loc.y..bounds.bottom() {
            for x in bounds.loc.x..bounds.right() {
                let shown = shade(SHAPE, 8, (6, 4), x, y) > 0.0;
                assert!(has(x, y) <= 1 && (has(x, y) == 1 || !shown), "{x},{y}");
            }
        }
        assert_eq!(has(30, 35), 0);
    }

    #[test]
    fn a_gradient_runs_across_the_shape_the_way_of_its_angle() {
        let at = |angle, x, y| along(SHAPE, direction(angle), x, y);
        assert!(at(0, 10, 35) < 0.05 && at(0, 49, 35) > 0.95);
        assert_eq!(at(0, 10, 20), at(0, 10, 49));
        assert!(at(90, 30, 20) < 0.05 && at(90, 30, 49) > 0.95);
        assert!(at(225, 10, 20) > at(225, 49, 49));
    }
}
