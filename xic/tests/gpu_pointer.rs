//! The pointer xic draws itself, on this machine's GPU (`cargo test
//! --features hw`): the same pixels as the CPU renderer, whole and where only
//! the damage of a motion is drawn, also across the screen's edge.
#![cfg(feature = "hw")]

mod client;
mod validated;

use client::screen;
use validated::Validated;
use xic::backend::Event;
use xic::backend::gpu_choice;
use xic::backend::xcursor::Themes;
use xic::event_loop::{EventLoop, Input};
use xic::render::cpu;
use xic::render::scene::Scene;
use xic::render::vulkan::Renderer;

fn point(server: &mut EventLoop, (x, y): (i32, i32)) {
    server.input(Input::Backend(Event::Pointer { x, y }));
}

fn compare(renderer: &mut Renderer, server: &mut EventLoop, what: &str) {
    let mut got = Vec::new();
    renderer.read_back(&mut got).unwrap();
    let (size, wanted) = server.picture();
    assert_eq!(got.len(), wanted.len(), "{what}");
    let mut pairs = got.iter().zip(&wanted);
    let off = pairs.position(|(a, b)| a & 0xff_ffff != b & 0xff_ffff);
    let found = off.map(|i| (i as i32 % size.w, i as i32 / size.w, got[i], wanted[i]));
    assert_eq!(found, None, "{what}: x, y, GPU, CPU");
}

#[test]
fn our_arrow_is_drawn_as_the_cpu_draws_it_also_after_it_moved() {
    let _validated = Validated::ask();
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    let mut renderer = Renderer::new(wanted).expect("a GPU to render with");
    let mut server = screen();
    // No theme anywhere: our own arrow.
    server.draw_pointer(Themes::default(), 48);
    point(&mut server, (300, 200));
    let mut before = Scene::default();
    server.with_pixels(|scene, pixels| {
        before.copy_from(scene);
        renderer.draw(scene, pixels).unwrap();
    });
    compare(&mut renderer, &mut server, "whole");
    for at in [(900, 700), (-3, -2)] {
        point(&mut server, at);
        server.with_pixels(|scene, pixels| {
            let mut areas = Vec::new();
            cpu::damage(Some(&before), scene, &mut areas);
            renderer.draw_image(0, scene, &areas, pixels).unwrap();
            before.copy_from(scene);
        });
        compare(&mut renderer, &mut server, &format!("{at:?}"));
    }
}
