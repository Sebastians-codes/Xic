//! Clients' pixels on this machine's GPU (`cargo test --features hw`): the
//! same picture as the CPU renderer, only damage copied, nothing allocated
//! while nothing new appears.
#![cfg(feature = "hw")]

mod validated;

#[path = "../wire/tests/counting/mod.rs"]
mod counting;

use counting::allocations;
use layout::{Rect, Size};
use validated::Validated;
use xic::backend::gpu_choice;
use xic::render::cpu::{self, Canvas, Image, Pixels};
use xic::render::scene::{Content, Element, Scene, Shown, SurfaceKey};
use xic::render::vulkan::Renderer;
use xic::server::Handle;
use xic::surface::HISTORY;

const SIZE: Size = Size { w: 640, h: 360 };

/// Two clients' buffers of our own: an opaque one at scale 2 and a
/// translucent one, each pixel telling where it came from.
struct Buffers {
    pixels: [(Image, Vec<u32>); 2],
    /// A third client claims a buffer of this size, which holds nothing.
    claimed: Option<(i32, i32)>,
}

fn name(n: u32) -> SurfaceKey {
    SurfaceKey {
        client: Handle::made(n),
        surface: Handle::made(n),
    }
}

impl Buffers {
    fn new() -> Self {
        let make = |width: i32, height: i32, opaque: bool| {
            let pixel = |i: i32| {
                let (x, y) = ((i % width) as u32, (i / width) as u32);
                let colour = (x % 256) << 16 | (y % 256) << 8 | (x * y % 256);
                match opaque {
                    // Alpha a client leaves unset must not show.
                    true => colour,
                    // Premultiplied half.
                    false => 0x8000_0000 | (colour >> 1) & 0x007f_7f7f,
                }
            };
            let image = Image {
                width,
                height,
                opaque,
                import: None,
            };
            (image, (0..width * height).map(pixel).collect())
        };
        Buffers {
            pixels: [make(600, 400, true), make(200, 150, false)],
            claimed: None,
        }
    }

    fn found(&self, key: SurfaceKey) -> Option<&(Image, Vec<u32>)> {
        (0..2)
            .find(|&n| name(n) == key)
            .map(|n| &self.pixels[n as usize])
    }
}

impl Pixels for Buffers {
    fn row(&mut self, shown: &Shown, size: (i32, i32), from: (i32, i32), into: &mut [u32]) {
        let Some((image, pixels)) = self.found(shown.key) else {
            return;
        };
        let sampling = shown.sampling(size);
        let y = (sampling.position(1, from.1) >> 16) as i32;
        for (i, under) in into.iter_mut().enumerate() {
            let x = (sampling.position(0, from.0 + i as i32) >> 16) as i32;
            if x >= image.width || y >= image.height {
                return;
            }
            let over = pixels[(y * image.width + x) as usize];
            *under = match image.opaque {
                true => over & 0x00ff_ffff,
                false => {
                    let rest = 255 - (over >> 24);
                    let channel = |shift: u32| {
                        let (u, o) = ((*under >> shift) & 0xff, (over >> shift) & 0xff);
                        (o + (u * rest + 127) / 255).min(255) << shift
                    };
                    channel(16) | channel(8) | channel(0)
                }
            };
        }
    }

    fn image(&mut self, key: SurfaceKey) -> Option<Image> {
        if let Some((width, height)) = self.claimed.filter(|_| key == name(2)) {
            return Some(Image {
                width,
                height,
                opaque: true,
                import: None,
            });
        }
        self.found(key).map(|f| f.0)
    }

    fn read(&mut self, key: SurfaceKey, at: (i32, i32), into: &mut [u32]) -> bool {
        let Some((image, pixels)) = self.found(key) else {
            return false;
        };
        let start = (at.1 * image.width + at.0) as usize;
        into.copy_from_slice(&pixels[start..start + into.len()]);
        true
    }
}

fn surface(n: u32, rect: Rect, scale: i32, version: u64, damage: Rect) -> Element {
    let mut recent = [Rect::default(); HISTORY];
    recent[0] = damage;
    let shown = Shown {
        key: name(n),
        source: [0, 0, rect.size.w * scale * 256, rect.size.h * scale * 256],
        transform: Default::default(),
        version,
        recent,
    };
    Element::new(Content::Surface(shown), rect, 0)
}

/// A window of the first client, partly off the screen, and the second's
/// translucent popup over it.
fn scene(left: i32, versions: [(u64, Rect); 2]) -> Scene {
    let background = Element::new(Content::Fill, Rect::new(0, 0, SIZE.w, SIZE.h), 0x20_3040);
    let mut window = surface(
        0,
        Rect::new(left, 20, 300, 200),
        2,
        versions[0].0,
        versions[0].1,
    );
    window.clip = Some(Rect::new(left, 20, 280, 180));
    let popup = surface(
        1,
        Rect::new(120, 90, 200, 150),
        1,
        versions[1].0,
        versions[1].1,
    );
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: SIZE,
        elements: vec![background, window, popup],
    }
}

fn reference(scene: &Scene, buffers: &mut Buffers) -> Vec<u32> {
    let mut pixels = vec![0; (scene.size.w * scene.size.h) as usize];
    let mut areas = Vec::new();
    cpu::damage(None, scene, &mut areas);
    Canvas {
        pixels: &mut pixels,
        size: scene.size,
    }
    .draw(scene, &areas, buffers);
    pixels
}

fn renderer() -> Renderer {
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    Renderer::new(wanted).expect("a GPU to render with")
}

/// Equal where opaque; blending may round a step differently.
fn assert_same(renderer: &mut Renderer, scene: &Scene, buffers: &mut Buffers) {
    renderer.draw(scene, buffers).unwrap();
    let mut got = Vec::new();
    renderer.read_back(&mut got).unwrap();
    let wanted = reference(scene, buffers);
    let off = |a: u32, b: u32| {
        [0, 8, 16]
            .into_iter()
            .map(|s| ((a >> s) & 0xff).abs_diff((b >> s) & 0xff))
            .max()
            .unwrap_or(0)
    };
    let popup = Rect::new(120, 90, 200, 150);
    for (i, (&a, &b)) in got.iter().zip(&wanted).enumerate() {
        let (x, y) = (i as i32 % SIZE.w, i as i32 / SIZE.w);
        let blended =
            (popup.loc.x..popup.right()).contains(&x) && (popup.loc.y..popup.bottom()).contains(&y);
        assert!(
            off(a, b) <= u32::from(blended),
            "at {x},{y}: GPU {a:08x}, CPU {b:08x}"
        );
    }
}

const UNCHANGED: (u64, Rect) = (1, Rect::new(0, 0, 0, 0));

#[test]
fn client_pixels_look_as_the_cpu_renderer_draws_them() {
    let _validated = Validated::ask();
    let (mut renderer, mut buffers) = (renderer(), Buffers::new());
    let first = scene(-40, [UNCHANGED, UNCHANGED]);
    assert_same(&mut renderer, &first, &mut buffers);
    // The window moves; nothing needs copying again.
    assert_same(
        &mut renderer,
        &scene(33, [UNCHANGED, UNCHANGED]),
        &mut buffers,
    );
}

#[test]
fn only_damaged_client_pixels_are_copied() {
    let _validated = Validated::ask();
    let (mut renderer, mut buffers) = (renderer(), Buffers::new());
    assert_same(
        &mut renderer,
        &scene(0, [UNCHANGED, UNCHANGED]),
        &mut buffers,
    );
    // The client paints a rectangle and damages it, in surface coordinates.
    let (image, pixels) = &mut buffers.pixels[0];
    for y in 40..60 {
        for x in 20..80 {
            pixels[(y * image.width + x) as usize] = 0x00_ff00;
        }
    }
    let damaged = scene(0, [(2, Rect::new(10, 20, 30, 10)), UNCHANGED]);
    assert_same(&mut renderer, &damaged, &mut buffers);
    // Painted outside the damage it names, nothing new is copied.
    buffers.pixels[0].1[0] = 0x00_00ff;
    let named = scene(0, [(3, Rect::new(100, 100, 5, 5)), UNCHANGED]);
    renderer.draw(&named, &mut buffers).unwrap();
    let mut got = Vec::new();
    renderer.read_back(&mut got).unwrap();
    assert_ne!(got[20 * SIZE.w as usize] & 0x00ff_ffff, 0x00_00ff);
}

/// A viewport: a part of a buffer from a fraction of a pixel on, stretched
/// by a factor that is not whole.
#[test]
fn a_cropped_and_stretched_surface_looks_as_the_cpu_renderer_draws_it() {
    let _validated = Validated::ask();
    let (mut renderer, mut buffers) = (renderer(), Buffers::new());
    let mut cropped = scene(0, [UNCHANGED, UNCHANGED]);
    let mut window = surface(0, Rect::new(7, 9, 311, 177), 1, 1, Rect::default());
    if let Content::Surface(shown) = &mut window.content {
        shown.source = [10 * 256 + 128, 20 * 256, 200 * 256 + 64, 300 * 256];
    }
    cropped.elements[1] = window;
    assert_same(&mut renderer, &cropped, &mut buffers);
}

/// A sparse file lets a client claim any size for nothing: only its own
/// surface may go missing, and the others are drawn on the GPU as before.
#[test]
fn an_impossibly_large_buffer_costs_only_its_own_surface() {
    let _validated = Validated::ask();
    for size in [(20_000, 20_000), (70_000, 4), (16_000, 9_000)] {
        let (mut renderer, mut buffers) = (renderer(), Buffers::new());
        buffers.claimed = Some(size);
        let mut crowded = scene(0, [UNCHANGED, UNCHANGED]);
        let huge = surface(2, Rect::new(400, 200, 100, 100), 1, 1, Rect::default());
        crowded.elements.push(huge);
        assert_same(&mut renderer, &crowded, &mut buffers);
        assert_same(
            &mut renderer,
            &scene(5, [UNCHANGED, UNCHANGED]),
            &mut buffers,
        );
    }
}

#[test]
fn steady_frames_with_clients_allocate_nothing() {
    let _validated = Validated::ask();
    let (mut renderer, mut buffers) = (renderer(), Buffers::new());
    let frame = |left, version| scene(left, [(version, Rect::new(0, 0, 8, 8)), UNCHANGED]);
    let scenes: Vec<Scene> = (0..60).map(|n| frame(n % 7, 1 + n as u64)).collect();
    for scene in &scenes[..10] {
        renderer.draw(scene, &mut buffers).unwrap();
    }
    renderer.finish().unwrap();
    let counted = allocations(|| {
        for scene in &scenes[10..] {
            renderer.draw(scene, &mut buffers).unwrap();
            renderer.finish().unwrap();
        }
    });
    assert_eq!(counted, 0);
}
