use layout::Size;

use super::*;
use crate::handles::Handle;
use crate::render::cpu::NoPixels;
use crate::render::scene::{Content, Scene, SurfaceKey};
use crate::surface::HISTORY;

const W: i32 = 32;
const H: i32 = 24;
const BLUE: u32 = 0x00_00ff;

/// Every pixel of a client's is this, opaque.
struct Solid(u32);

impl Pixels for Solid {
    fn row(&mut self, _: &Shown, _: (i32, i32), _: (i32, i32), into: &mut [u32]) {
        into.fill(self.0);
    }
}

fn drawn(element: Element, pixels: &mut impl Pixels) -> Vec<u32> {
    let whole = Rect::new(0, 0, W, H);
    let under = Element::new(Content::Fill, whole, BLUE);
    let scene = Scene {
        fullscreen: false,
        wallpaper: 0,
        size: Size { w: W, h: H },
        elements: vec![under, element],
    };
    let mut canvas_pixels = vec![0; (W * H) as usize];
    let mut canvas = Canvas {
        pixels: &mut canvas_pixels,
        size: scene.size,
    };
    canvas.draw(&scene, &[whole], pixels);
    canvas_pixels
}

fn at(pixels: &[u32], x: i32, y: i32) -> u32 {
    pixels[(y * W + x) as usize] & 0x00ff_ffff
}

fn red(x: u32) -> u32 {
    x >> 16
}

fn fill() -> Element {
    Element::new(Content::Fill, Rect::new(4, 4, 24, 16), 0xff_0000)
}

fn surface() -> Element {
    let shown = Shown {
        key: SurfaceKey {
            client: Handle::dangling(),
            surface: Handle::dangling(),
        },
        source: [0, 0, 24 * 256, 16 * 256],
        version: 1,
        recent: [Rect::default(); HISTORY],
        transform: Default::default(),
    };
    Element::new(Content::Surface(shown), Rect::new(4, 4, 24, 16), 0)
}

/// The four corner pixels show what is behind, the middle the element, and
/// the edge of the corner a mix.
fn assert_round(pixels: &[u32]) {
    for (x, y) in [(4, 4), (27, 4), (4, 19), (27, 19)] {
        assert_eq!(at(pixels, x, y), BLUE, "{x},{y}");
    }
    for (x, y) in [(16, 12), (16, 4), (4, 12), (27, 12)] {
        assert_eq!(at(pixels, x, y), 0xff_0000, "{x},{y}");
    }
    let edge = red(at(pixels, 5, 5));
    assert!((1..255).contains(&edge), "{edge}");
    assert_eq!(at(pixels, 5, 5), at(pixels, 26, 18), "the same all round");
    assert_eq!(at(pixels, 3, 12), BLUE, "nothing outside");
}

#[test]
fn a_fill_and_a_surface_get_the_same_rounded_corners() {
    let mut rounded = fill();
    rounded.corner_radius = 6;
    let filled = drawn(rounded, &mut NoPixels);
    assert_round(&filled);
    let mut rounded = surface();
    rounded.corner_radius = 6;
    assert_eq!(drawn(rounded, &mut Solid(0xff_0000)), filled);
}

#[test]
fn a_surface_is_rounded_by_what_it_is_clipped_to() {
    let mut inner = surface();
    inner.rect = Rect::new(10, 4, 24, 16);
    inner.clip = Some(Rect::new(4, 4, 24, 16));
    inner.corner_radius = 6;
    let got = drawn(inner, &mut Solid(0xff_0000));
    assert_eq!(at(&got, 27, 4), BLUE, "the window's corner");
    assert_eq!(at(&got, 10, 4), 0xff_0000, "not the surface's own");
}

#[test]
fn opacity_lets_what_is_behind_through_by_the_rest() {
    for (element, pixels) in [(fill(), 0), (surface(), 0xff_0000)] {
        let mut half = element;
        half.opacity = 0.5;
        let got = drawn(half, &mut Solid(pixels));
        let (r, b) = (red(at(&got, 16, 12)), at(&got, 16, 12) & 0xff);
        assert!(r.abs_diff(127) <= 1 && b.abs_diff(127) <= 1, "{r} {b}");
    }
}

#[test]
fn a_surface_wider_than_one_fetch_is_mixed_all_the_way() {
    const WIDE: i32 = 700;
    let mut element = surface();
    element.rect = Rect::new(0, 0, WIDE, 1);
    element.opacity = 0.5;
    let scene = Scene {
        fullscreen: false,
        wallpaper: 0,
        size: Size { w: WIDE, h: 1 },
        elements: vec![element],
    };
    let mut pixels = vec![0; WIDE as usize];
    let mut canvas = Canvas {
        pixels: &mut pixels,
        size: scene.size,
    };
    canvas.draw(&scene, &[Rect::new(0, 0, WIDE, 1)], &mut Solid(0xfe_0000));
    assert!(
        pixels.iter().all(|&p| p == 0x7f_0000),
        "{:x?}",
        &pixels[250..270]
    );
}

#[test]
fn a_rounded_border_is_a_ring_with_its_inside_left_alone() {
    let mut ring = fill();
    ring.content = Content::Border(2);
    ring.corner_radius = 6;
    let got = drawn(ring, &mut NoPixels);
    for (x, y) in [(4, 4), (16, 12), (8, 8), (16, 7)] {
        assert_eq!(at(&got, x, y), BLUE, "{x},{y}");
    }
    for (x, y) in [(16, 4), (16, 5), (4, 12), (27, 12), (16, 19)] {
        assert_eq!(at(&got, x, y), 0xff_0000, "{x},{y}");
    }
    // On the curve, between the sides.
    assert!(red(at(&got, 6, 6)) > 0);
}

#[test]
fn a_shadow_filled_in_runs_is_the_shadow_worked_out_pixel_by_pixel() {
    const SIDE: i32 = 120;
    let shape = Rect::new(20, 30, 70, 60);
    let white = 0xff_ffff;
    for (radius, blur, offset) in [(0, 6, 0), (10, 8, 5), (20, 3, -7)] {
        let content = Content::Shadow { blur, offset };
        let mut shadow = Element::new(content, shape, 0);
        (shadow.corner_radius, shadow.opacity) = (radius, 0.8);
        let paper = Element::new(Content::Fill, Rect::new(0, 0, SIDE, SIDE), white);
        let size = Size { w: SIDE, h: SIDE };
        let draw = |elements| {
            let scene = Scene {
                fullscreen: false,
                wallpaper: 0,
                size,
                elements,
            };
            let mut pixels = vec![0; (SIDE * SIDE) as usize];
            let mut canvas = Canvas {
                pixels: &mut pixels,
                size,
            };
            canvas.draw(&scene, &[Rect::new(0, 0, SIDE, SIDE)], &mut NoPixels);
            pixels
        };
        let got = draw(vec![paper, shadow]);
        // Each pixel on its own, as an area of one.
        let mut wanted = draw(vec![paper]);
        let mut canvas = Canvas {
            pixels: &mut wanted,
            size,
        };
        for y in 0..SIDE {
            for x in 0..SIDE {
                let dark = round::shade(shape, radius, (blur, offset), x, y);
                canvas.fill(Rect::new(x, y, 1, 1), 0, 0.8 * dark);
            }
        }
        let off = (0..got.len()).find(|&i| got[i] != wanted[i]);
        assert_eq!(off, None, "radius {radius}, blur {blur}, offset {offset}");
    }
}
