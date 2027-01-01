use layout::Size;

use super::*;
use crate::render::vulkan::cache::tests::key;
use crate::surface::HISTORY;

const WHOLE: Rect = Rect::new(0, 0, 100, 60);

fn list(elements: Vec<Element>, areas: &[Rect]) -> Vec<Instance> {
    let scene = Scene {
        fullscreen: false,
        wallpaper: 0,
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
    let smooth = Element {
        smooth: true,
        ..element
    };
    assert_eq!(drawn(vec![smooth])[0].mode, OPAQUE | SMOOTH);
}

#[test]
fn a_rounded_fill_carries_its_shape_and_opacity_goes_into_alpha() {
    let mut round = fill(5, 5, 20, 20);
    round.corner_radius = 6;
    round.opacity = 0.5;
    let found = drawn(vec![round]);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].shape, found[0].round), ([5, 5, 20, 20], 6));
    assert_eq!(found[0].colour[3], 128);
    // Square and opaque, nothing is added.
    let plain = drawn(vec![fill(5, 5, 20, 20)]);
    assert_eq!((plain[0].shape, plain[0].round), ([0; 4], 0));
    assert_eq!(plain[0].colour[3], 255);
}

#[test]
fn a_rounded_border_is_four_strips_as_wide_as_its_corners() {
    let mut ring = fill(0, 0, 40, 30);
    ring.content = Content::Border(2);
    ring.corner_radius = 8;
    let found = drawn(vec![ring]);
    assert_eq!(found.len(), 4);
    assert_eq!(found[0].rect, [0, 0, 40, 8]);
    assert!(found.iter().all(|i| i.round == 8 | 2 << 16));
}

#[test]
fn a_surface_seen_through_and_rounded_by_its_clip() {
    let shown = Shown {
        key: key(1),
        source: [0, 0, 20 * 256, 10 * 256],
        version: 1,
        recent: [Rect::default(); HISTORY],
        transform: Default::default(),
    };
    let mut element = Element::new(Content::Surface(shown), Rect::new(4, 4, 20, 10), 0);
    element.clip = Some(Rect::new(0, 0, 30, 20));
    element.corner_radius = 5;
    element.opacity = 0.9;
    let found = drawn(vec![element]);
    assert_eq!((found[0].shape, found[0].round), ([0, 0, 30, 20], 5));
    assert_eq!(found[0].colour[3], 230);
}

#[test]
fn a_shadow_is_four_strips_around_its_shape_with_its_blur_and_offset() {
    let mut cast = fill(20, 10, 40, 30);
    cast.content = Content::Shadow {
        blur: 5,
        offset: -2,
    };
    cast.corner_radius = 8;
    cast.opacity = 0.5;
    let found = drawn(vec![cast]);
    assert_eq!(found.len(), 4);
    assert_eq!(found[0].rect, [15, 3, 50, 15]);
    for i in &found {
        assert_eq!((i.shape, i.round), ([20, 10, 40, 30], 8));
        assert_eq!((i.mode, i.step), (SHADOW, [5, u32::MAX - 1]));
        assert_eq!((i.texture, i.colour[3]), (NO_TEXTURE, 128));
    }
}

#[test]
fn a_gradient_carries_its_other_colours_and_its_direction() {
    let mut ring = fill(0, 0, 40, 30);
    ring.content = Content::Gradient {
        width: 2,
        middle: Some(0x77_8899),
        end: 0x44_5566,
        angle: 90,
    };
    let found = drawn(vec![ring]);
    assert_eq!(found.len(), 4);
    for i in &found {
        assert_eq!(
            (i.mode, i.shape, i.round),
            (GRADIENT, [0, 0, 40, 30], 2 << 16)
        );
        assert_eq!(i.source, [0xff66_5544, 32767 << 16]);
        assert_eq!(i.step, [0xff99_8877, 0]);
    }
}

fn surface_over(x: i32, y: i32, w: i32, h: i32) -> Element {
    let shown = Shown {
        key: key(1),
        source: [0, 0, w * 256, h * 256],
        version: 1,
        recent: [Rect::default(); HISTORY],
        transform: Default::default(),
    };
    Element::new(Content::Surface(shown), Rect::new(x, y, w, h), 0)
}

#[test]
fn what_an_opaque_element_covers_whole_is_not_drawn() {
    let under = || fill(10, 10, 20, 20);
    // A game's surface over the black of its fullscreen window: one rectangle.
    let found = list(vec![under(), surface_over(0, 0, 100, 60)], &[WHOLE]);
    assert_eq!((found.len(), found[0].texture), (1, 7));
    // What lies over it is still drawn, and each area goes by itself.
    let areas = [Rect::new(0, 0, 40, 60), Rect::new(40, 0, 60, 60)];
    let found = list(vec![under(), fill(0, 0, 40, 60), fill(50, 0, 5, 5)], &areas);
    let rects: Vec<_> = found.iter().map(|i| i.rect).collect();
    assert_eq!(rects, [[0, 0, 40, 60], [40, 0, 60, 60], [50, 0, 5, 5]]);
    assert_eq!(found[0].colour, [0x11, 0x22, 0x33, 255]);
    assert_eq!(found[1].colour, [0, 0, 0, 255]);
}

#[test]
fn what_shows_through_or_around_an_element_is_still_drawn() {
    let covers = surface_over(0, 0, 100, 60);
    let through = [
        Element {
            opacity: 0.9,
            ..covers
        },
        Element {
            corner_radius: 4,
            ..covers
        },
        Element {
            clip: Some(Rect::new(0, 0, 99, 60)),
            ..covers
        },
        Element {
            scale: 0.9,
            ..covers
        },
        surface_over(1, 0, 100, 60),
    ];
    for top in through {
        let found = list(vec![fill(0, 0, 100, 60), top], &[WHOLE]);
        // The fill under it hides the black, and is drawn.
        assert_eq!(found.len(), 2, "{top:?}");
        assert_eq!(found[0].colour, [0x11, 0x22, 0x33, 255]);
    }
    // A buffer with alpha, or one that is not there yet.
    let scene = Scene {
        fullscreen: true,
        wallpaper: 0,
        size: Size { w: 100, h: 60 },
        elements: vec![fill(0, 0, 100, 60), covers],
    };
    for (texture, drawn) in [
        (
            Some(Texture {
                slot: 7,
                opaque: false,
            }),
            2,
        ),
        (None, 1),
    ] {
        let mut count = 0;
        each(&scene, &[WHOLE], |_| texture, |_| count += 1);
        assert_eq!(count, drawn, "{texture:?}");
    }
}

/// What a piece of the wallpaper's picture at `piece` samples, as whole
/// pixels, and how far apart, in 16.16.
fn cut(piece: Rect, monitor: Rect, drawn: Rect) -> ([u32; 2], [u32; 2]) {
    let blur = Default::default();
    let of = Frosted {
        monitor,
        drawn,
        blur,
    };
    let element = Element::new(Content::Frosted(of), piece, 0);
    let scene = Scene {
        fullscreen: false,
        wallpaper: 0,
        size: Size { w: 100, h: 60 },
        elements: vec![element],
    };
    let mut found = None;
    let slot = |key| (key == wallpaper()).then_some(9);
    each_below(
        &scene,
        (1, false),
        &[WHOLE],
        |_| None,
        slot,
        |i| {
            assert_eq!((i.texture, i.mode), (9, OPAQUE));
            found = Some((i.source.map(|v| v >> 16), i.step));
        },
    );
    found.expect("drawn")
}

#[test]
fn a_piece_of_the_wallpaper_is_what_lies_there_or_as_small_as_it_is_drawn() {
    let one = [1 << 16; 2];
    let piece = Rect::new(10, 20, 30, 10);
    assert_eq!(cut(piece, WHOLE, WHOLE), ([10, 20], one));
    // Half as large about another place: every second pixel.
    let half = Rect::new(5, 10, 50, 30);
    assert_eq!(cut(piece, WHOLE, half), ([10, 20], [2 << 16; 2]));
    // Of a scene that is a part of the monitor: the picture has only that.
    let part = Rect::new(-40, -10, 400, 300);
    assert_eq!(cut(piece, part, part), ([10, 20], one));
}
