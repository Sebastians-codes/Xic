//! The sizes and places of a blur's passes. Pure.

use layout::{Rect, Size};

use crate::config;
use crate::render::blur::Blur;
use crate::render::blur::grown;
use crate::render::scene::{Backdrop, intersection};

/// What a pass does, as the shader numbers it.
pub const DOWN: u32 = 0;
pub const UP: u32 = 1;
pub const LAST: u32 = 2;

/// Where one blurred picture comes from and where it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Places {
    /// What is drawn to blur from: the area and all within reach of it.
    pub under: Rect,
    /// What the picture shows: the area, as far as it is on the monitor.
    pub shown: Rect,
}

pub fn places(of: Backdrop, screen: Size) -> Places {
    let screen = Rect::new(0, 0, screen.w, screen.h);
    Places {
        under: intersection(grown(of.area, of.blur.reach()), screen),
        shown: intersection(of.area, screen),
    }
}

/// The size of the picture `level` halvings below one of `size`.
pub fn halved(size: Size, level: u32) -> Size {
    let half = |v: i32| (v.max(1) + (1 << level) - 1) >> level;
    Size {
        w: half(size.w),
        h: half(size.h),
    }
}

/// A pass's push constants, as the shader lays them out. Pixel `xy` of the
/// target samples the part `used` of a source image of size `image` at
/// `(from + xy) * scale`, in texture coordinates.
pub fn constants(
    kind: u32,
    (used, image): (Size, Size),
    scale: (f32, f32),
    from: (i32, i32),
    blur: Blur,
) -> [u32; 14] {
    let per = (scale.0 / image.w as f32, scale.1 / image.h as f32);
    let half = blur.offset as f32 * 0.5;
    let low = (0.5 / image.w as f32, 0.5 / image.h as f32);
    let high = (
        (used.w as f32 - 0.5) / image.w as f32,
        (used.h as f32 - 0.5) / image.h as f32,
    );
    let floats = [
        per.0,
        per.1,
        from.0 as f32 * per.0,
        from.1 as f32 * per.1,
        half * per.0,
        half * per.1,
        low.0,
        low.1,
        high.0,
        high.1,
    ];
    let mut words = [0; 14];
    for (word, float) in words.iter_mut().zip(floats) {
        *word = float.to_bits();
    }
    words[10] = kind;
    words[11] = config::BLUR_SATURATION.to_bits();
    words[12] = config::BLUR_NOISE.to_bits();
    words[13] = (blur.ceiling as f32 / 100.0).to_bits();
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::scene::SurfaceKey;
    use crate::server::Handle;

    const SCREEN: Size = Size { w: 400, h: 300 };

    fn backdrop(area: Rect) -> Backdrop {
        let key = SurfaceKey {
            client: Handle::made(1),
            surface: Handle::made(1),
        };
        let blur = Blur {
            on: true,
            passes: 2,
            offset: 3,
            ceiling: 100,
        };
        Backdrop { key, area, blur }
    }

    #[test]
    fn accepts_an_area_at_the_edge_with_all_within_reach_that_is_on_the_monitor() {
        let found = places(backdrop(Rect::new(-10, 0, 100, 20)), SCREEN);
        assert_eq!(found.under, Rect::new(0, 0, 114, 44));
        assert_eq!(found.shown, Rect::new(0, 0, 90, 20));
    }

    #[test]
    fn rejects_a_halved_picture_without_a_pixel() {
        assert_eq!(halved(Size { w: 114, h: 44 }, 2), Size { w: 29, h: 11 });
        assert_eq!(halved(Size { w: 1, h: 3 }, 6), Size { w: 1, h: 1 });
    }
}
