//! The Vulkan renderer on this machine's GPU (`cargo test --features hw`):
//! the same picture as the CPU renderer, and no allocation per frame. The
//! GPU is the one `XIC_GPU` or the host compositor names.
#![cfg(feature = "hw")]

mod validated;

#[path = "../wire/tests/counting/mod.rs"]
mod counting;

#[path = "../src/scratch.rs"]
mod scratch;

use std::path::PathBuf;
use std::time::Duration;
use validated::Validated;

use counting::allocations;
use layout::{Rect, Size};
use xic::backend::{Event, gpu_choice};
use xic::desktop::{Desktop, Options};
use xic::input::bindings::key;
use xic::render::cpu::{self, Canvas, NoPixels};
use xic::render::scene::{Content, Element, Scene};
use xic::render::vulkan::{Error, Renderer};

const SIZE: Size = Size { w: 2560, h: 1600 };

fn renderer() -> Renderer {
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    Renderer::new(wanted).expect("a GPU to render with")
}

fn desktop() -> Desktop {
    let options = Options {
        demo: 5,
        alt_is_mod: false,
    };
    let mut desktop = Desktop::new(options);
    desktop.handle(Event::Resized(SIZE), Duration::ZERO);
    desktop.handle(Event::Frame, Duration::from_secs(5));
    desktop
}

/// The CPU renderer's whole picture of a scene.
fn reference(scene: &Scene) -> Vec<u32> {
    let mut pixels = vec![0; (scene.size.w * scene.size.h) as usize];
    let mut areas = Vec::new();
    cpu::damage(None, scene, &mut areas);
    Canvas {
        pixels: &mut pixels,
        size: scene.size,
    }
    .draw(scene, &areas, &mut NoPixels);
    pixels
}

fn assert_same(renderer: &mut Renderer, scene: &Scene) {
    renderer.draw(scene, &mut NoPixels).unwrap();
    let mut got = Vec::new();
    renderer.read_back(&mut got).unwrap();
    let wanted = reference(scene);
    assert_eq!(got.len(), wanted.len());
    let differ: Vec<usize> = (0..got.len())
        .filter(|&i| got[i] & 0x00ff_ffff != wanted[i])
        .collect();
    assert!(
        differ.is_empty(),
        "{} pixels differ, first at {:?}",
        differ.len(),
        differ
            .first()
            .map(|&i| (i as i32 % scene.size.w, i as i32 / scene.size.w))
    );
}

#[test]
fn the_demo_scene_looks_as_the_cpu_renderer_draws_it() {
    let _validated = Validated::ask();
    let (mut renderer, mut desktop) = (renderer(), desktop());
    println!("{}", renderer.description());
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    assert_same(&mut renderer, &scene);
    // With the overlay, a stacked column and a scrolled strip.
    desktop.show_overlay(true);
    desktop.handle(Event::Modifiers(0x48), Duration::from_secs(5));
    let consume = Event::Key {
        code: key::H,
        pressed: true,
    };
    desktop.handle(consume, Duration::from_secs(5));
    desktop.handle(Event::Frame, Duration::from_millis(5050));
    desktop.compose(&mut scene, |_, _, _, _| {});
    assert_same(&mut renderer, &scene);
}

#[test]
fn a_new_size_is_drawn_right_too() {
    let _validated = Validated::ask();
    let (mut renderer, mut desktop) = (renderer(), desktop());
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    assert_same(&mut renderer, &scene);
    desktop.handle(
        Event::Resized(Size { w: 641, h: 479 }),
        Duration::from_secs(6),
    );
    desktop.compose(&mut scene, |_, _, _, _| {});
    assert_same(&mut renderer, &scene);
}

/// A fence whose wait failed is still in use: submitting with it again is not
/// allowed, so the renderer must give up.
#[test]
fn after_a_wait_that_timed_out_nothing_more_is_submitted() {
    let _validated = Validated::ask();
    let (mut renderer, mut desktop) = (renderer(), desktop());
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    renderer.draw(&scene, &mut NoPixels).unwrap();
    renderer.finish().unwrap();
    renderer.spoil_next_wait();
    renderer.draw(&scene, &mut NoPixels).unwrap();
    assert!(renderer.finish().is_err());
    assert!(matches!(
        renderer.draw(&scene, &mut NoPixels),
        Err(Error::Broken)
    ));
    assert!(matches!(renderer.finish(), Err(Error::Broken)));
    assert!(matches!(
        renderer.read_back(&mut Vec::new()),
        Err(Error::Broken)
    ));
}

#[test]
fn drawing_a_frame_allocates_nothing() {
    let _validated = Validated::ask();
    let (mut renderer, mut desktop) = (renderer(), desktop());
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    for _ in 0..3 {
        renderer.draw(&scene, &mut NoPixels).unwrap();
    }
    renderer.finish().unwrap();
    let counted = allocations(|| {
        for _ in 0..100 {
            renderer.draw(&scene, &mut NoPixels).unwrap();
            assert!(renderer.finish().unwrap().is_some());
        }
    });
    assert_eq!(counted, 0);
}

/// `count` fills of two pixels square, in rows.
fn crowd(count: i32) -> Scene {
    let at = |n: i32| Rect::new(n % 800 * 3, n / 800 * 3, 2, 2);
    let colour = |n: i32| (n.wrapping_mul(2_654_435_761_u32 as i32) as u32) & 0x00ff_ffff;
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: SIZE,
        elements: (0..count)
            .map(|n| Element::new(Content::Fill, at(n), colour(n)))
            .collect(),
    }
}

#[test]
fn a_frame_with_more_rectangles_than_room_was_made_for_draws_them_all() {
    let _validated = Validated::ask();
    let mut renderer = renderer();
    for count in [10, 5_000, 20, 40_000] {
        assert_same(&mut renderer, &crowd(count));
    }
}

#[test]
fn a_frame_with_more_rectangles_than_the_most_is_refused() {
    let _validated = Validated::ask();
    let mut renderer = renderer();
    let refused = renderer.draw(&crowd(70_000), &mut NoPixels);
    assert!(matches!(refused, Err(Error::TooMuch)), "{refused:?}");
    assert_same(&mut renderer, &crowd(10));
}

#[test]
fn what_the_driver_compiled_is_kept_and_a_damaged_file_does_no_harm() {
    let _validated = Validated::ask();
    let parent = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let dir = scratch::Scratch::under(&parent, "pipelines");
    let start = || {
        let wanted = gpu_choice::from_environment().expect("asking which GPU");
        let mut renderer = Renderer::keeping(wanted, Some(&dir)).expect("a renderer");
        assert_same(&mut renderer, &crowd(10));
    };
    start();
    let files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("a folder")
        .map(|f| f.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let written = std::fs::read(&files[0]).unwrap();
    start();
    std::fs::write(&files[0], &written[..written.len() / 2]).unwrap();
    start();
    assert!(std::fs::read(&files[0]).unwrap().len() > written.len() / 2);
}
