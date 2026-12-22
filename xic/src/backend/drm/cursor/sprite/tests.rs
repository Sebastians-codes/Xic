use super::*;
use crate::handles::Handle;
use crate::render::scene::SurfaceKey;
use crate::surface::{HISTORY, Transform};

/// One buffer of 2x2 pixels, whatever surface is asked.
struct Buffer {
    pixels: [u32; 4],
    opaque: bool,
    import: Option<u64>,
    reads: u32,
}

impl Pixels for Buffer {
    fn row(&mut self, _: &Shown, _: (i32, i32), _: (i32, i32), _: &mut [u32]) {}

    fn image(&mut self, _: SurfaceKey) -> Option<Image> {
        Some(Image {
            width: 2,
            height: 2,
            opaque: self.opaque,
            import: self.import,
        })
    }

    fn read(&mut self, _: SurfaceKey, (x, y): (i32, i32), into: &mut [u32]) -> bool {
        self.reads += 1;
        let start = (y * 2 + x) as usize;
        into.copy_from_slice(&self.pixels[start..start + into.len()]);
        true
    }
}

const HALF: u32 = 0x8040_2010;

fn buffer() -> Buffer {
    Buffer {
        pixels: [0xff11_2233, HALF, 0, 0xffff_ffff],
        opaque: false,
        import: None,
        reads: 0,
    }
}

fn surface(rect: Rect, version: u64) -> Element {
    let shown = Shown {
        key: SurfaceKey {
            client: Handle::dangling(),
            surface: Handle::dangling(),
        },
        source: [0, 0, 512, 512],
        transform: Transform::default(),
        version,
        recent: [Rect::new(0, 0, 0, 0); HISTORY],
    };
    Element::new(Content::Surface(shown), rect, 0)
}

fn at(sprite: &Sprite, x: usize, y: usize) -> u32 {
    sprite.pixels()[y * 8 + x]
}

#[test]
fn accepts_a_cursor_with_its_alpha_and_redraws_only_when_it_looks_other() {
    let (mut sprite, mut pixels) = (Sprite::new((8, 8)), buffer());
    let cursor = [surface(Rect::new(100, 50, 2, 2), 1)];
    let placed = sprite.draw(&cursor, &mut pixels);
    let wanted = Placed {
        at: (100, 50),
        redrawn: true,
    };
    assert_eq!(placed, Some(wanted));
    assert_eq!([at(&sprite, 0, 0), at(&sprite, 1, 0)], [0xff11_2233, HALF]);
    assert_eq!([at(&sprite, 0, 1), at(&sprite, 1, 1)], [0, 0xffff_ffff]);
    assert_eq!(at(&sprite, 2, 0), 0, "nothing beyond it");
    let reads = pixels.reads;
    // Moved, off the monitor's edge even, it is the same picture.
    let moved = [surface(Rect::new(-1, 50, 2, 2), 1)];
    let placed = sprite.draw(&moved, &mut pixels).unwrap();
    assert_eq!((placed.at, placed.redrawn), ((-1, 50), false));
    assert_eq!(pixels.reads, reads);
    let drawn_anew = [surface(Rect::new(-1, 50, 2, 2), 2)];
    assert!(sprite.draw(&drawn_anew, &mut pixels).unwrap().redrawn);
}

#[test]
fn surfaces_lie_over_each_other_and_an_opaque_buffers_alpha_does_not_count() {
    let (mut sprite, mut pixels) = (Sprite::new((8, 8)), buffer());
    pixels.opaque = true;
    pixels.pixels[0] = 0x0011_2233;
    // The second one below and right of the first, and at twice the size.
    let both = [
        surface(Rect::new(10, 10, 2, 2), 1),
        surface(Rect::new(12, 12, 4, 4), 1),
    ];
    assert_eq!(sprite.draw(&both, &mut pixels).unwrap().at, (10, 10));
    assert_eq!(at(&sprite, 0, 0), 0xff11_2233);
    assert_eq!([at(&sprite, 2, 2), at(&sprite, 3, 3)], [0xff11_2233; 2]);
    assert_eq!(at(&sprite, 5, 5), 0xffff_ffff);
}

#[test]
fn rejects_what_the_plane_cannot_show() {
    let (mut sprite, mut pixels) = (Sprite::new((8, 8)), buffer());
    let large = [surface(Rect::new(0, 0, 9, 2), 1)];
    assert_eq!(sprite.draw(&large, &mut pixels), None);
    let apart = [
        surface(Rect::new(0, 0, 2, 2), 1),
        surface(Rect::new(20, 0, 2, 2), 1),
    ];
    assert_eq!(sprite.draw(&apart, &mut pixels), None);
    let mut faded = surface(Rect::new(0, 0, 2, 2), 1);
    faded.opacity = 0.5;
    assert_eq!(sprite.draw(&[faded], &mut pixels), None);
    let filled = Element::new(Content::Fill, Rect::new(0, 0, 2, 2), 0);
    assert_eq!(sprite.draw(&[filled], &mut pixels), None);
    pixels.import = Some(1);
    let dmabuf = [surface(Rect::new(0, 0, 2, 2), 1)];
    assert_eq!(sprite.draw(&dmabuf, &mut pixels), None);
    // And once it can be read again, the whole is made anew.
    pixels.import = None;
    assert!(sprite.draw(&dmabuf, &mut pixels).unwrap().redrawn);
    assert_eq!(sprite.draw(&[], &mut pixels), None);
}

#[test]
fn rounded_corners_let_what_lies_under_through() {
    let (mut sprite, mut pixels) = (Sprite::new((8, 8)), buffer());
    pixels.pixels = [0xffff_ffff; 4];
    let mut panel = surface(Rect::new(30, 40, 8, 8), 1);
    panel.corner_radius = 2;
    assert!(sprite.draw(&[panel], &mut pixels).is_some());
    let corner = at(&sprite, 0, 0);
    assert!(corner >> 24 < 0x80, "{corner:#x}");
    assert_eq!(corner & 0xff, corner >> 24, "premultiplied");
    for (x, y) in [(0, 7), (7, 0), (7, 7)] {
        assert_eq!(at(&sprite, x, y), corner);
    }
    assert_eq!([at(&sprite, 4, 0), at(&sprite, 3, 3)], [0xffff_ffff; 2]);
}
