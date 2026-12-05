use layout::Size;

use super::*;
use crate::render::vulkan::cache::tests::key;
use crate::surface::HISTORY;

const WHOLE: Rect = Rect::new(0, 0, 100, 60);

fn list(elements: Vec<Element>, areas: &[Rect]) -> Vec<Instance> {
    let scene = Scene {
        size: Size { w: 100, h: 60 },
        elements,
    };
    let textured = |_| {
        Some(Texture {
            slot: 7,
            opaque: true,
        })
    };
    let mut found = Vec::new();
    each(&scene, areas, textured, |i| found.push(i));
    found
}

/// Without the black under everything.
fn drawn(elements: Vec<Element>) -> Vec<Instance> {
    list(elements, &[WHOLE]).split_off(1)
}

fn fill(x: i32, y: i32, w: i32, h: i32) -> Element {
    Element::new(Content::Fill, Rect::new(x, y, w, h), 0x11_2233)
}

#[test]
fn rectangles_are_cut_to_the_screen_and_their_clip() {
    let mut clipped = fill(0, 0, 50, 50);
    clipped.clip = Some(Rect::new(10, 20, 5, 5));
    let found = drawn(vec![fill(-5, 50, 20, 20), clipped]);
    let rects: Vec<_> = found.iter().map(|i| i.rect).collect();
    assert_eq!(rects, [[0, 50, 15, 10], [10, 20, 5, 5]]);
    assert_eq!(found[0].colour, [0x11, 0x22, 0x33, 0xff]);
    assert_eq!(found[0].texture, NO_TEXTURE);
}

#[test]
fn only_the_areas_are_redrawn_on_black() {
    let areas = [Rect::new(0, 0, 10, 10), Rect::new(50, 0, 10, 10)];
    let found = list(vec![fill(5, 5, 20, 20)], &areas);
    let rects: Vec<_> = found.iter().map(|i| i.rect).collect();
    assert_eq!(rects, [[0, 0, 10, 10], [5, 5, 5, 5], [50, 0, 10, 10]]);
    assert_eq!(found[0].colour, [0, 0, 0, 255]);
    assert!(list(vec![fill(0, 0, 5, 5)], &[]).is_empty());
}

#[test]
fn what_shows_nothing_is_left_out() {
    let mut clear = fill(0, 0, 5, 5);
    clear.opacity = 0.0;
    assert!(drawn(vec![fill(200, 0, 5, 5), fill(0, 0, 0, 5), clear]).is_empty());
}

#[test]
fn borders_are_four_sides_and_numbers_their_blocks() {
    let mut border = fill(0, 0, 10, 10);
    border.content = Content::Border(1);
    assert_eq!(drawn(vec![border]).len(), 4);
    let number = Element::new(Content::Number(1), Rect::new(0, 0, 30, 15), 1);
    // The digit 1 has eight blocks.
    assert_eq!(drawn(vec![number]).len(), 8);
}

#[test]
fn a_surface_samples_from_where_its_visible_part_begins() {
    let shown = Shown {
        key: key(1),
        source: [0, 0, 40 * 256, 20 * 256],
        transform: Default::default(),
        version: 1,
        recent: [Rect::default(); HISTORY],
    };
    let element = Element::new(Content::Surface(shown), Rect::new(-3, 4, 20, 10), 0);
    let found = drawn(vec![element]);
    assert_eq!(found[0].rect, [0, 4, 17, 10]);
    assert_eq!(found[0].source, [6 << 16, 0]);
    assert_eq!(found[0].step, [2 << 16, 2 << 16]);
    assert_eq!((found[0].texture, found[0].mode), (7, OPAQUE));
}
