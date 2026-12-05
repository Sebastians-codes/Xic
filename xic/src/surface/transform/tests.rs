use super::*;

const UPRIGHT: (i32, i32) = (3, 2);

/// Where a client that applies `wl_output` transform `value` to content of
/// size `UPRIGHT` puts the pixel `(x, y)` of it, as the protocol words it:
/// mirrored around a vertical axis first for the flipped ones, then turned
/// counter-clockwise by quarters.
fn client(value: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let (mut width, mut height) = UPRIGHT;
    let mut at = match value >= 4 {
        true => (width - 1 - x, y),
        false => (x, y),
    };
    for _ in 0..value % 4 {
        // A quarter counter-clockwise, y pointing down: the right edge
        // becomes the top.
        at = (at.1, width - 1 - at.0);
        (width, height) = (height, width);
    }
    at
}

#[test]
fn accepts_every_transform_by_taking_each_pixel_from_where_the_client_put_it() {
    for value in 0..8 {
        let transform = Transform::from_wire(value);
        for y in 0..UPRIGHT.1 {
            for x in 0..UPRIGHT.0 {
                let wanted = client(value, (x, y));
                assert_eq!(transform.texel((x, y), UPRIGHT), wanted, "{value}");
            }
        }
    }
}

#[test]
fn accepts_areas_both_ways_around_the_same_pixels() {
    let buffer_size = |t: Transform| t.turned(UPRIGHT);
    let area = Rect::new(1, 0, 2, 1);
    for value in 0..8 {
        let t = Transform::from_wire(value);
        let there = t.buffer_area(area, UPRIGHT);
        // Its corners are where the area's pixels are taken from.
        for at in [(1, 0), (2, 0)] {
            let (x, y) = t.texel(at, UPRIGHT);
            let inside = x >= there.x && x < there.x + there.width;
            assert!(inside && y >= there.y && y < there.y + there.height);
        }
        assert_eq!(there.width * there.height, 2, "{value}");
        assert_eq!(t.upright_area(there, buffer_size(t)), area, "{value}");
    }
}

#[test]
fn rejects_what_lies_outside_the_picture_however_far() {
    for value in 0..8 {
        let t = Transform::from_wire(value);
        let buffer = t.turned(UPRIGHT);
        let everything = Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        let huge = Rect::new(0, 0, i32::MAX, i32::MAX);
        let whole = Rect::new(0, 0, UPRIGHT.0, UPRIGHT.1);
        assert_eq!(t.upright_area(huge, buffer), whole, "{value}");
        let none = t.upright_area(everything, buffer);
        assert_eq!(none.width * none.height, 0, "{value}");
    }
}
