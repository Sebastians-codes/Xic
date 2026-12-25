//! Clients' sealed shared memory, copied by this machine's GPU from where it
//! is (`cargo test --features hw`).
#![cfg(feature = "hw")]

mod validated;

#[path = "../wire/tests/counting/mod.rs"]
mod counting;

use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;

use counting::allocations;
use layout::{Rect, Size};
use validated::Validated;
use xic::backend::gpu_choice;
use xic::render::cpu::{self, Canvas, Host, Image, Pixels};
use xic::render::scene::{Content, Element, Scene, Shown, SurfaceKey};
use xic::render::vulkan::Renderer;
use xic::server::Handle;
use xic::surface::HISTORY;

const SIZE: Size = Size { w: 640, h: 360 };
const SIDE: i32 = 256;
/// The buffer starts here in its pool, and its rows are wider than it.
const OFFSET: usize = 8192;
const STRIDE: usize = (SIDE as usize + 16) * 4;

/// One client's buffer in a pool sealed against shrinking.
struct Pool {
    file: File,
    length: usize,
    /// Whether the renderer may read it where it is.
    offered: bool,
    pins: usize,
    reads: usize,
}

impl Pool {
    fn new(offered: bool) -> Self {
        Pool::sized(offered, 0)
    }

    /// With at least `least` bytes.
    fn sized(offered: bool, least: usize) -> Self {
        let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
        // SAFETY: the name is a NUL-terminated literal.
        let raw = unsafe { libc::memfd_create(c"pool".as_ptr(), flags) };
        assert!(raw >= 0);
        // SAFETY: a descriptor just created and owned by nothing else.
        let file = File::from(unsafe { OwnedFd::from_raw_fd(raw) });
        let used = OFFSET + STRIDE * SIDE as usize;
        let length = used.max(least).next_multiple_of(4096);
        file.set_len(length as u64).unwrap();
        // SAFETY: adds a seal to our own descriptor.
        let sealed =
            unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) };
        assert_eq!(sealed, 0);
        let mut pool = Pool {
            file,
            length,
            offered,
            pins: 0,
            reads: 0,
        };
        pool.paint(0, SIDE, |x, y| ((x as u32) << 16) | ((y as u32) << 8) | 40);
        pool
    }

    fn paint(&mut self, top: i32, rows: i32, colour: impl Fn(i32, i32) -> u32) {
        for y in top..top + rows {
            let row: Vec<u8> = (0..SIDE).flat_map(|x| colour(x, y).to_ne_bytes()).collect();
            let at = OFFSET + y as usize * STRIDE;
            self.file.write_all_at(&row, at as u64).unwrap();
        }
    }

    /// After `frames`, drawn from where it is by a GPU that imports, and
    /// through the CPU by one that cannot.
    fn read_as(&self, imports: bool, frames: usize) {
        match imports {
            true => assert_eq!((self.pins, self.reads), (frames, 0), "read where it is"),
            false => assert!(self.pins == 0 && self.reads > 0, "copied through the CPU"),
        }
    }

    fn pixel(&self, x: i32, y: i32) -> u32 {
        let mut bytes = [0; 4];
        let at = OFFSET + y as usize * STRIDE + x as usize * 4;
        self.file.read_exact_at(&mut bytes, at as u64).unwrap();
        u32::from_ne_bytes(bytes)
    }
}

impl Pixels for Pool {
    fn row(&mut self, _: &Shown, _: (i32, i32), from: (i32, i32), into: &mut [u32]) {
        for (i, out) in into.iter_mut().enumerate() {
            *out = self.pixel(from.0 + i as i32, from.1) & 0x00ff_ffff;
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

    fn read(&mut self, _: SurfaceKey, at: (i32, i32), into: &mut [u32]) -> bool {
        self.reads += 1;
        for (i, out) in into.iter_mut().enumerate() {
            *out = self.pixel(at.0 + i as i32, at.1);
        }
        true
    }

    fn host(&self, _: SurfaceKey) -> Option<Host<'_>> {
        self.offered.then(|| Host {
            pool: 1,
            file: self.file.as_fd(),
            length: self.length,
            offset: OFFSET,
            stride: STRIDE,
        })
    }

    fn pin(&mut self, _: SurfaceKey) {
        self.pins += 1;
    }
}

fn scene(version: u64, damage: Rect) -> Scene {
    let mut recent = [Rect::default(); HISTORY];
    recent[0] = damage;
    let shown = Shown {
        key: SurfaceKey {
            client: Handle::made(1),
            surface: Handle::made(1),
        },
        source: [0, 0, SIDE * 256, SIDE * 256],
        transform: Default::default(),
        version,
        recent,
    };
    let place = Rect::new(30, 20, SIDE, SIDE);
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: SIZE,
        elements: vec![Element::new(Content::Surface(shown), place, 0)],
    }
}

fn renderer() -> Renderer {
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    Renderer::new(wanted).expect("a GPU to render with")
}

fn assert_same(renderer: &mut Renderer, scene: &Scene, pool: &mut Pool) {
    renderer.draw(scene, pool).unwrap();
    let mut got = Vec::new();
    renderer.read_back(&mut got).unwrap();
    let mut wanted = vec![0; (SIZE.w * SIZE.h) as usize];
    let mut areas = Vec::new();
    cpu::damage(None, scene, &mut areas);
    Canvas {
        pixels: &mut wanted,
        size: SIZE,
    }
    .draw(scene, &areas, pool);
    let differ = got
        .iter()
        .zip(&wanted)
        .filter(|(a, b)| *a & 0x00ff_ffff != **b);
    assert_eq!(differ.count(), 0);
}

#[test]
fn the_gpu_copies_sealed_memory_where_it_is_whole_and_by_damage() {
    let _validated = Validated::ask();
    let (mut renderer, mut pool) = (renderer(), Pool::new(true));
    let imports = renderer.imports_client_memory();
    assert_same(&mut renderer, &scene(1, Rect::default()), &mut pool);
    pool.read_as(imports, 1);
    pool.paint(40, 10, |_, _| 0x0000_ff00);
    let damaged = scene(2, Rect::new(0, 40, SIDE, 10));
    assert_same(&mut renderer, &damaged, &mut pool);
    pool.read_as(imports, 2);
}

#[test]
fn memory_not_offered_is_copied_through_the_cpu() {
    let _validated = Validated::ask();
    let (mut renderer, mut pool) = (renderer(), Pool::new(false));
    assert_same(&mut renderer, &scene(1, Rect::default()), &mut pool);
    assert_eq!(pool.pins, 0);
    assert!(pool.reads > 0);
}

#[test]
fn a_pool_too_large_to_keep_in_memory_is_copied_through_the_cpu() {
    let _validated = Validated::ask();
    let (mut renderer, mut pool) = (renderer(), Pool::sized(true, 65 << 20));
    assert_same(&mut renderer, &scene(1, Rect::default()), &mut pool);
    assert_eq!(pool.pins, 0);
    assert!(pool.reads > 0);
}

#[test]
fn a_client_that_keeps_drawing_into_sealed_memory_allocates_nothing() {
    let _validated = Validated::ask();
    let (mut renderer, mut pool) = (renderer(), Pool::new(true));
    let scenes: Vec<Scene> = (1..40)
        .map(|v| scene(v, Rect::new(0, 0, SIDE, 8)))
        .collect();
    for scene in &scenes[..10] {
        renderer.draw(scene, &mut pool).unwrap();
    }
    renderer.finish().unwrap();
    let counted = allocations(|| {
        for scene in &scenes[10..] {
            renderer.draw(scene, &mut pool).unwrap();
            renderer.finish().unwrap();
        }
    });
    assert_eq!(counted, 0);
    assert_eq!(pool.reads == 0, renderer.imports_client_memory());
}
