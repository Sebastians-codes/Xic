//! Blur on this machine's GPU (`cargo test --features hw`): what lies under a
//! backdrop is blurred in its place and nowhere else, pictures are made only
//! when something under them changed, and drawing the damage alone gives the
//! same picture as drawing all.
#![cfg(feature = "hw")]

mod validated;

use layout::{Rect, Size};
use validated::Validated;
use xic::backend::gpu_choice;
use xic::render::blur::{Blur, Spread};
use xic::render::cpu::{self, NoPixels};
use xic::render::scene::{Backdrop, Content, Element, Frosted, Scene, SurfaceKey};
use xic::render::vulkan::Renderer;
use xic::server::Handle;

const SIZE: Size = Size { w: 640, h: 360 };
const BLUR: Blur = Blur {
    on: true,
    passes: 3,
    offset: 4,
    ceiling: 100,
};
/// Across the middle, and off the left edge.
const AREA: Rect = Rect {
    loc: layout::Point { x: -20, y: 100 },
    size: Size { w: 500, h: 80 },
};

fn fill(rect: Rect, colour: u32) -> Element {
    Element::new(Content::Fill, rect, colour)
}

fn backdrop(area: Rect, radius: i32) -> Element {
    let key = SurfaceKey {
        client: Handle::made(1),
        surface: Handle::made(1),
    };
    let blur = BLUR;
    let content = Content::Backdrop(Backdrop { key, area, blur });
    let mut element = Element::new(content, area, 0);
    element.corner_radius = radius;
    element
}

/// Black left of `edge`, white from it on, a square of `mark` at the bottom,
/// and the blur over it all.
fn scene(edge: i32, mark: u32, radius: i32) -> Scene {
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: SIZE,
        elements: vec![
            fill(Rect::new(0, 0, SIZE.w, SIZE.h), 0),
            fill(Rect::new(edge, 0, SIZE.w - edge, SIZE.h), 0xff_ffff),
            fill(Rect::new(40, 330, 20, 20), mark),
            backdrop(AREA, radius),
        ],
    }
}

fn renderer() -> Renderer {
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    Renderer::new(wanted).expect("a GPU to render with")
}

fn drawn(renderer: &mut Renderer, scene: &Scene) -> Vec<u32> {
    renderer.draw(scene, &mut NoPixels).unwrap();
    read(renderer)
}

fn read(renderer: &mut Renderer) -> Vec<u32> {
    let mut pixels = Vec::new();
    renderer.read_back(&mut pixels).unwrap();
    pixels
}

/// The green of a pixel.
fn at(pixels: &[u32], x: i32, y: i32) -> u32 {
    (pixels[(y * SIZE.w + x) as usize] >> 8) & 0xff
}

#[test]
fn what_lies_under_is_blurred_in_its_place_and_nothing_else_changes() {
    let _validated = Validated::ask();
    let mut renderer = renderer();
    let got = drawn(&mut renderer, &scene(300, 0, 0));
    // Far from the edge the colours stay, give or take the grain.
    assert!(at(&got, 10, 140) <= 8, "{}", at(&got, 10, 140));
    assert!(at(&got, 440, 140) >= 247, "{}", at(&got, 440, 140));
    // At it they run into each other, evenly about the edge.
    let (left, right) = (at(&got, 290, 140), at(&got, 309, 140));
    assert!((40..128).contains(&left), "{left}");
    assert!((128..216).contains(&right), "{right}");
    assert!((left + right).abs_diff(255) <= 20, "{left} {right}");
    let row: Vec<u32> = (260..340).step_by(8).map(|x| at(&got, x, 140)).collect();
    assert!(row.windows(2).all(|w| w[0] <= w[1] + 8), "{row:?}");
    // Above and below the area the edge is as sharp as it was.
    for y in [99, 180] {
        assert_eq!((at(&got, 299, y), at(&got, 300, y)), (0, 255), "row {y}");
    }
    assert_eq!(renderer.blurred(), 1);
}

#[test]
fn under_a_ceiling_white_is_dimmed_and_dark_is_left() {
    let _validated = Validated::ask();
    let mut renderer = renderer();
    let under = |ceiling| {
        let mut scene = scene(300, 0, 0);
        // Grey below the knee left of the edge, white right of it.
        scene.elements[0] = fill(Rect::new(0, 0, SIZE.w, SIZE.h), 0x3c_3c3c);
        let Some(Content::Backdrop(of)) = scene.elements.last_mut().map(|e| &mut e.content) else {
            panic!("no backdrop");
        };
        of.blur.ceiling = ceiling;
        scene
    };
    let (low, free) = (under(40), under(100));
    let (got, was) = (drawn(&mut renderer, &low), drawn(&mut renderer, &free));
    for x in (320..440).step_by(7) {
        for y in (110..170).step_by(7) {
            let white = at(&got, x, y);
            assert!((95..=103).contains(&white), "({x}, {y}): {white}");
        }
    }
    assert_eq!(at(&got, 10, 140), at(&was, 10, 140), "dark as it was");
    assert!(at(&was, 440, 140) >= 247);
}

#[test]
fn rounded_corners_leave_what_lies_under_as_it_is() {
    let _validated = Validated::ask();
    let mut renderer = renderer();
    // The edge runs through the top right corner of the area, which ends at
    // x 480.
    let got = drawn(&mut renderer, &scene(478, 0, 20));
    assert_eq!((at(&got, 477, 100), at(&got, 478, 100)), (0, 255), "corner");
    let blurred = at(&got, 477, 140);
    assert!(
        blurred > 8 && blurred < 247,
        "middle of the side: {blurred}"
    );
}

#[test]
fn pictures_are_made_only_when_something_under_them_changes() {
    let _validated = Validated::ask();
    let mut renderer = renderer();
    let first = drawn(&mut renderer, &scene(300, 0, 0));
    assert_eq!(renderer.blurred(), 1);
    assert_eq!(drawn(&mut renderer, &scene(300, 0, 0)), first);
    // Something changes further off than the blur reaches.
    drawn(&mut renderer, &scene(300, 0x00_ff00, 0));
    assert_eq!(renderer.blurred(), 1, "nothing under it changed");
    drawn(&mut renderer, &scene(200, 0x00_ff00, 0));
    assert_eq!(renderer.blurred(), 2);
}

#[test]
fn drawing_only_the_damage_gives_the_picture_drawing_all_gives() {
    let _validated = Validated::ask();
    let (mut partly, mut wholly) = (renderer(), renderer());
    let (before, after) = (scene(300, 0, 12), scene(316, 0, 12));
    drawn(&mut partly, &before);
    let mut areas = Vec::new();
    cpu::damage(Some(&before), &after, &mut areas);
    Spread::default().spread(Some(&before), &after, &mut areas);
    partly.draw_image(0, &after, &areas, &mut NoPixels).unwrap();
    let (got, wanted) = (read(&mut partly), drawn(&mut wholly, &after));
    let off = got.iter().zip(&wanted).position(|(a, b)| a != b);
    let found = off.map(|i| (i as i32 % SIZE.w, i as i32 / SIZE.w, got[i], wanted[i]));
    assert_eq!(found, None, "x, y, damage only, whole");
}

#[test]
fn a_small_change_over_the_blur_drawn_alone_gives_the_picture_drawing_all_gives() {
    let _validated = Validated::ask();
    let (mut partly, mut wholly) = (renderer(), renderer());
    let over = |colour| {
        let mut scene = scene(300, 0, 12);
        scene
            .elements
            .push(fill(Rect::new(280, 130, 40, 16), colour));
        scene
    };
    let (before, after) = (over(0xff_0000), over(0x00_ff00));
    drawn(&mut partly, &before);
    let mut areas = Vec::new();
    cpu::damage(Some(&before), &after, &mut areas);
    Spread::default().spread(Some(&before), &after, &mut areas);
    assert_eq!(areas, [Rect::new(280, 130, 40, 16)]);
    partly.draw_image(0, &after, &areas, &mut NoPixels).unwrap();
    assert_eq!(partly.blurred(), 1, "its picture is kept");
    assert_eq!(read(&mut partly), drawn(&mut wholly, &after));
}

#[test]
fn each_monitor_keeps_its_own_pictures_while_another_is_drawn() {
    let _validated = Validated::ask();
    let mut renderer = renderer();
    let modifiers = renderer.modifiers();
    let left = scene(300, 0, 0);
    let mut right = scene(200, 0, 0);
    let Some(Content::Backdrop(of)) = right.elements.last_mut().map(|e| &mut e.content) else {
        panic!("no backdrop");
    };
    of.key.surface = Handle::made(2);
    let whole = [Rect::new(0, 0, SIZE.w, SIZE.h)];
    for (monitor, scene) in [(0, &left), (1, &right)] {
        let (image, _export) = renderer.share_at(SIZE, &modifiers).unwrap();
        renderer.on(monitor);
        renderer
            .draw_image(image, scene, &whole, &mut NoPixels)
            .unwrap();
    }
    assert_eq!(renderer.blurred(), 2);
    for (image, scene) in [(0, &left), (1, &right), (0, &left)] {
        renderer.on(image as u32);
        renderer
            .draw_image(image, scene, &whole, &mut NoPixels)
            .unwrap();
    }
    assert_eq!(renderer.blurred(), 2, "nothing changed on either");
}

/// The black and white of [`scene`] as a wallpaper, a red window all over it
/// and two pieces that are seen through to the wallpaper, the second drawn
/// half as large.
fn seen_through() -> Scene {
    let monitor = Rect::new(0, 0, SIZE.w, SIZE.h);
    let piece = |rect: Rect, drawn: Rect| {
        let of = Frosted {
            monitor,
            drawn,
            blur: BLUR,
        };
        Element::new(Content::Frosted(of), rect, 0)
    };
    let half = Rect::new(320, 180, SIZE.w / 2, SIZE.h / 2);
    let mut scene = scene(300, 0, 0);
    scene.elements.truncate(2);
    scene.wallpaper = 2;
    scene.elements.extend([
        fill(monitor, 0xff_0000),
        piece(Rect::new(100, 20, 400, 100), monitor),
        piece(half, half),
    ]);
    scene
}

#[test]
fn the_wallpaper_is_blurred_once_for_all_and_shown_as_large_as_it_is_drawn() {
    let _validated = Validated::ask();
    let mut renderer = renderer();
    let got = drawn(&mut renderer, &seen_through());
    assert_eq!(renderer.blurred(), 1);
    // The window between is in neither piece, and as it is beside them.
    assert_eq!(got[(10 * SIZE.w + 10) as usize] & 0xff_ffff, 0xff_0000);
    let grey = |x: i32, y: i32| {
        let pixel = got[(y * SIZE.w + x) as usize];
        ((pixel >> 16) & 0xff).abs_diff(pixel & 0xff) <= 8
    };
    for (left, edge, right, y) in [(110, 300, 490, 70), (330, 470, 630, 270)] {
        assert!([left, edge, right].iter().all(|&x| grey(x, y)));
        assert!(at(&got, left, y) <= 8, "{}", at(&got, left, y));
        assert!(at(&got, right, y) >= 247, "{}", at(&got, right, y));
        let middle = at(&got, edge, y);
        assert!((60..196).contains(&middle), "{edge}: {middle}");
    }
    // Another window between them changes no picture.
    let mut moved = seen_through();
    moved.elements[2].colour = 0x00_ff00;
    drawn(&mut renderer, &moved);
    assert_eq!(renderer.blurred(), 1);
}
