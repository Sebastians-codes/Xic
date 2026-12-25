//! The monitor's scale, in 120ths as clients are told it: logical pixels,
//! which the layout and the clients speak, against the window's own, which
//! are drawn. Pure.

use layout::{Rect, Size};

use super::scene::{Content, Element, Scene};

/// Scale 1.
pub const ONE: u32 = 120;
/// And the most: scale 3.
pub const MOST: u32 = 360;

/// `value * to / from`, rounded to the nearest.
fn nearest(value: i32, to: u32, from: u32) -> i32 {
    let from = i64::from(from.max(1));
    let scaled = (i64::from(value) * i64::from(to) + from / 2).div_euclid(from);
    i32::try_from(scaled).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

/// Where a logical position lies on the window.
pub fn physical(value: i32, scale: u32) -> i32 {
    nearest(value, scale, ONE)
}

/// The first pixel whose logical position is `value`, at a scale of one or
/// more: [`logical`] of it is `value` again, which [`physical`]'s nearest
/// one does not promise.
pub fn first_pixel(value: i32, scale: u32) -> i32 {
    let (value, one) = (i64::from(value), i64::from(ONE));
    let found = -(-value * i64::from(scale)).div_euclid(one);
    i32::try_from(found).unwrap_or(i32::MAX)
}

/// The logical position of a pixel of the window.
pub fn logical(value: i32, scale: u32) -> i32 {
    let found = i64::from(value) * i64::from(ONE);
    let found = found.div_euclid(i64::from(scale.max(1)));
    i32::try_from(found).unwrap_or(value)
}

/// The logical size of a window: large enough to cover it.
pub fn logical_size(window: Size, scale: u32) -> Size {
    let side = |v: i32| {
        let covered =
            (i64::from(v) * i64::from(ONE) + i64::from(scale.max(1)) - 1) / i64::from(scale.max(1));
        i32::try_from(covered).unwrap_or(v)
    };
    Size {
        w: side(window.w),
        h: side(window.h),
    }
}

/// The rectangle on the window, by its edges, so that neighbours stay
/// neighbours.
fn rect(r: Rect, scale: u32) -> Rect {
    let (x, y) = (physical(r.loc.x, scale), physical(r.loc.y, scale));
    let right = physical(r.right(), scale);
    let bottom = physical(r.bottom(), scale);
    Rect::new(x, y, right - x, bottom - y)
}

/// Damage within a surface, grown to whole pixels of the window.
fn damage(r: Rect, scale: u32) -> Rect {
    let low = |v: i32| i64::from(v) * i64::from(scale) / i64::from(ONE);
    let high = |v: i64| (v * i64::from(scale) + i64::from(ONE) - 1) / i64::from(ONE);
    let (x, y) = (low(r.loc.x), low(r.loc.y));
    // One more each way: rounding by edges may shift a surface by a pixel.
    let right = high(i64::from(r.loc.x) + i64::from(r.size.w)) + 1;
    let bottom = high(i64::from(r.loc.y) + i64::from(r.size.h)) + 1;
    let fit = |v: i64| i32::try_from(v).unwrap_or(i32::MAX);
    Rect::new(
        fit((x - 1).max(0)),
        fit((y - 1).max(0)),
        fit(right - x + 1),
        fit(bottom - y + 1),
    )
}

/// Turns a scene of logical pixels into one of a window of `window` pixels.
/// Allocates nothing.
pub fn scene(scene: &mut Scene, window: Size, scale: u32) {
    if scale == ONE {
        return;
    }
    scene.size = window;
    elements(&mut scene.elements, scale);
}

/// The same for some elements of a scene. Allocates nothing.
pub fn elements(elements: &mut [Element], scale: u32) {
    if scale == ONE {
        return;
    }
    for element in elements {
        element.rect = rect(element.rect, scale);
        element.clip = element.clip.map(|clip| rect(clip, scale));
        element.corner_radius = physical(element.corner_radius, scale);
        match &mut element.content {
            Content::Border(width) | Content::Gradient { width, .. } => {
                *width = physical(*width, scale).max((*width).min(1));
            }
            Content::Shadow { blur, offset } => {
                (*blur, *offset) = (physical(*blur, scale), physical(*offset, scale));
            }
            Content::Surface(shown) => {
                shown.recent = shown.recent.map(|r| match r.size.w > 0 && r.size.h > 0 {
                    true => damage(r, scale),
                    false => r,
                });
            }
            Content::Backdrop(backdrop) => backdrop.area = rect(backdrop.area, scale),
            Content::Frosted(of) => {
                (of.monitor, of.drawn) = (rect(of.monitor, scale), rect(of.drawn, scale));
            }
            Content::Fill | Content::Number(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logical_screen_covers_the_window_at_any_scale() {
        for scale in ONE..=MOST {
            for width in [1, 799, 800, 1280, 2560] {
                let size = Size { w: width, h: width };
                let covered = physical(logical_size(size, scale).w, scale);
                assert!((width..=width + 3).contains(&covered), "{scale} {width}");
                assert!(logical(width - 1, scale) < logical_size(size, scale).w);
            }
        }
    }

    #[test]
    fn neighbours_stay_neighbours_and_a_ring_never_vanishes() {
        let mut drawn = Scene {
            fullscreen: false,
            wallpaper: 0,
            size: Size { w: 100, h: 100 },
            elements: vec![
                Element::new(Content::Fill, Rect::new(1, 0, 3, 5), 0),
                Element::new(Content::Border(1), Rect::new(4, 0, 3, 5), 0),
            ],
        };
        let window = Size { w: 150, h: 150 };
        scene(&mut drawn, window, 150);
        assert_eq!(drawn.size, window);
        assert_eq!(drawn.elements[0].rect.right(), drawn.elements[1].rect.loc.x);
        assert_eq!(drawn.elements[1].content, Content::Border(1));
        let mut same = Scene {
            fullscreen: false,
            wallpaper: 0,
            size: window,
            elements: drawn.elements.clone(),
        };
        scene(&mut same, Size { w: 1, h: 1 }, ONE);
        assert_eq!(same, drawn);
    }

    #[test]
    fn damage_grows_and_all_of_it_stays_all_of_it() {
        let grown = damage(Rect::new(10, 10, 4, 4), 180);
        assert!(grown.loc.x <= 15 && grown.right() >= 21, "{grown:?}");
        let all = damage(Rect::new(0, 0, i32::MAX, i32::MAX), MOST);
        assert_eq!((all.loc.x, all.size.w), (0, i32::MAX));
    }

    #[test]
    fn a_position_reported_by_its_first_pixel_is_that_position_again() {
        for scale in (ONE..=3 * ONE).step_by(15) {
            for value in -3000..3000 {
                let back = logical(first_pixel(value, scale), scale);
                assert_eq!(back, value, "{value} at {scale}");
            }
        }
    }
}
