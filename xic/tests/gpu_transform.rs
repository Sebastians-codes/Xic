//! Turned and mirrored buffers on this machine's GPU (`cargo test --features
//! hw`): the same pixels as the CPU renderer, also where only damage is
//! copied.
#![cfg(feature = "hw")]

mod client;
mod validated;

use std::fs::File;
use std::os::unix::fs::FileExt;

use client::{Shell, TestClient, pool_file, screen};
use validated::Validated;
use wire::proto::wl_shm::format;
use wire::proto::wl_surface;
use xic::backend::gpu_choice;
use xic::event_loop::EventLoop;
use xic::render::vulkan::Renderer;

/// The buffer's size; not square, and a multiple of every scale used.
const BUFFER: (i32, i32) = (96, 64);

fn colour(x: i32, y: i32) -> u32 {
    ((x as u32 * 2 + 1) << 16) | ((y as u32 * 3 + 1) << 8) | ((x * y) as u32 % 251)
}

struct Shown {
    server: EventLoop,
    c: TestClient,
    surface: u32,
    file: File,
}

fn show(value: i32, scale: i32) -> Shown {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s: Shell = c.shell();
    c.roundtrip(&mut server);
    let (width, height) = BUFFER;
    let rows = (0..height).flat_map(|y| (0..width).map(move |x| colour(x, y)));
    let bytes: Vec<u8> = rows.flat_map(u32::to_ne_bytes).collect();
    let fd = pool_file(bytes.len() as u64);
    let file = File::from(fd.try_clone().unwrap());
    file.write_all_at(&bytes, 0).unwrap();
    let pool = c.pool(s.graphics, fd, bytes.len() as i32);
    let buffer = c.buffer_in(pool, [0, width, height, width * 4], format::XRGB8888);
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let surface = window.surface;
    c.send(|out| wl_surface::req::set_buffer_transform(out, surface, value));
    c.send(|out| wl_surface::req::set_buffer_scale(out, surface, scale));
    c.attach(surface, Some(buffer));
    c.commit(surface);
    c.roundtrip(&mut server);
    Shown {
        server,
        c,
        surface,
        file,
    }
}

fn assert_same(renderer: &mut Renderer, shown: &mut Shown, what: &str) {
    shown
        .server
        .with_pixels(|scene, pixels| renderer.draw(scene, pixels).unwrap());
    let mut got = Vec::new();
    renderer.read_back(&mut got).unwrap();
    let (size, wanted) = shown.server.picture();
    assert_eq!(got.len(), wanted.len(), "{what}");
    let off = got
        .iter()
        .zip(&wanted)
        .position(|(a, b)| (a ^ b) & 0x00ff_ffff != 0);
    let at = off.map(|i| (i as i32 % size.w, i as i32 / size.w, got[i], wanted[i]));
    assert_eq!(at, None, "{what}: x, y, GPU, CPU");
}

/// Paints a block of the buffer anew and says so.
fn repaint(shown: &mut Shown) {
    for y in 5..12 {
        let row: Vec<u8> = (20..37)
            .flat_map(|_| 0x00ff_00ffu32.to_ne_bytes())
            .collect();
        let at = (y * BUFFER.0 + 20) as u64 * 4;
        shown.file.write_all_at(&row, at).unwrap();
    }
    let surface = shown.surface;
    shown
        .c
        .send(|out| wl_surface::req::damage_buffer(out, surface, 20, 5, 17, 7));
    shown.c.commit(surface);
    shown.c.roundtrip(&mut shown.server);
}

#[test]
fn every_transform_looks_on_the_gpu_as_the_cpu_draws_it_also_after_damage() {
    let _validated = Validated::ask();
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    for value in 0..8 {
        for scale in [1, 2] {
            let mut renderer = Renderer::new(wanted).expect("a GPU to render with");
            let mut shown = show(value, scale);
            let what = format!("transform {value} scale {scale}");
            assert_same(&mut renderer, &mut shown, &what);
            repaint(&mut shown);
            assert_same(&mut renderer, &mut shown, &format!("{what}, repainted"));
        }
    }
}
