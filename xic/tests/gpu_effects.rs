//! Rounded corners and opacity on this machine's GPU (`cargo test --features
//! hw`): the CPU renderer's picture, within what rounding two ways may differ.
#![cfg(feature = "hw")]

mod validated;

use layout::{Rect, Size};
use validated::Validated;
use xic::backend::gpu_choice;
use xic::handles::Handle;
use xic::render::cpu::{self, Canvas, Image, Pixels};
use xic::render::scene::{Content, Element, Scene, Shown, SurfaceKey};
use xic::render::vulkan::Renderer;
use xic::surface::HISTORY;

const SIZE: Size = Size { w: 320, h: 200 };
const SIDE: i32 = 64;
/// The most a channel may differ: each renderer rounds its own way.
const NEAR: u32 = 2;

/// A client's opaque pixels: a gradient.
struct Gradient;

fn texel(x: i32, y: i32) -> u32 {
    let (x, y) = (x.clamp(0, SIDE - 1) as u32, y.clamp(0, SIDE - 1) as u32);
    ((x * 4) << 16) | ((y * 4) << 8) | 0x40
}

impl Pixels for Gradient {
    fn row(&mut self, _: &Shown, _: (i32, i32), (x, y): (i32, i32), into: &mut [u32]) {
        for (at, pixel) in into.iter_mut().enumerate() {
            *pixel = texel(x + at as i32, y);
        }
    }

    fn image(&mut self, _: SurfaceKey) -> Option<Image> {
        Some(Image {
            width: SIDE,
            height: SIDE,
            opaque: true,
            import: None,
        })
    }

    fn read(&mut self, _: SurfaceKey, (x, y): (i32, i32), into: &mut [u32]) -> bool {
        self.row(&Self::shown(), (SIDE, SIDE), (x, y), into);
        true
    }
}

impl Gradient {
    fn shown() -> Shown {
        Shown {
            key: SurfaceKey {
                client: Handle::dangling(),
                surface: Handle::dangling(),
            },
            source: [0, 0, SIDE * 256, SIDE * 256],
            version: 1,
            recent: [Rect::default(); HISTORY],
            transform: Default::default(),
        }
    }
}

fn effects() -> Scene {
    let whole = Rect::new(0, 0, SIZE.w, SIZE.h);
    let mut elements = vec![Element::new(Content::Fill, whole, 0x20_4060)];
    let mut add = |content, rect, colour, radius, opacity| {
        let mut element = Element::new(content, rect, colour);
        (element.corner_radius, element.opacity) = (radius, opacity);
        elements.push(element);
    };
    add(
        Content::Fill,
        Rect::new(10, 10, 120, 80),
        0xcc_6666,
        20,
        1.0,
    );
    add(
        Content::Fill,
        Rect::new(70, 40, 100, 90),
        0xb5_bd68,
        12,
        0.6,
    );
    add(
        Content::Border(3),
        Rect::new(180, 10, 130, 90),
        0xff_ffff,
        23,
        1.0,
    );
    add(
        Content::Border(2),
        Rect::new(180, 110, 61, 41),
        0xff_8000,
        9,
        0.5,
    );
    add(
        Content::Fill,
        Rect::new(10, 150, 31, 31),
        0x81_a2be,
        100,
        0.9,
    );
    let surface = Content::Surface(Gradient::shown());
    let at = Rect::new(250, 110, SIDE, SIDE);
    add(surface, at, 0, 14, 0.8);
    // Their own size: `Gradient::row` does no scaling.
    add(surface, Rect::new(80, 130, SIDE, SIDE), 0, 18, 1.0);
    let shadow = |blur, offset| Content::Shadow { blur, offset };
    add(shadow(12, 5), Rect::new(150, 130, 70, 40), 0, 10, 0.7);
    add(shadow(9, -3), Rect::new(20, 100, 40, 30), 0x60_0000, 0, 1.0);
    let ring = |width, middle, angle| Content::Gradient {
        width,
        middle,
        end: 0xc4_a7e7,
        angle,
    };
    add(
        ring(4, None, 135),
        Rect::new(150, 130, 70, 40),
        0x8f_b0e8,
        14,
        0.9,
    );
    let over = ring(3, Some(0xb4_ba8e), 30);
    add(over, Rect::new(20, 100, 40, 30), 0x8f_b0e8, 0, 1.0);
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: SIZE,
        elements,
    }
}

#[test]
fn rounded_and_see_through_elements_look_as_the_cpu_renderer_draws_them() {
    let _validated = Validated::ask();
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    let mut renderer = Renderer::new(wanted).expect("a GPU to render with");
    let scene = effects();
    renderer.draw(&scene, &mut Gradient).unwrap();
    let mut got = Vec::new();
    renderer.read_back(&mut got).unwrap();
    let mut reference = vec![0; (SIZE.w * SIZE.h) as usize];
    let mut areas = Vec::new();
    cpu::damage(None, &scene, &mut areas);
    Canvas {
        pixels: &mut reference,
        size: SIZE,
    }
    .draw(&scene, &areas, &mut Gradient);
    let apart = |a: u32, b: u32| {
        let channel = |shift: u32| (a >> shift & 0xff).abs_diff(b >> shift & 0xff);
        channel(16).max(channel(8)).max(channel(0))
    };
    let off: Vec<_> = (0..got.len())
        .filter(|&i| apart(got[i], reference[i]) > NEAR)
        .map(|i| (i as i32 % SIZE.w, i as i32 / SIZE.w, got[i], reference[i]))
        .collect();
    assert!(
        off.is_empty(),
        "{} pixels, as {:x?}",
        off.len(),
        &off[..off.len().min(8)]
    );
}
