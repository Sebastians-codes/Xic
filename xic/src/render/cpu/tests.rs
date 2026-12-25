use super::*;
use crate::handles::Handle;
use crate::render::scene::SurfaceKey;
use crate::render::scene::intersection;

const W: i32 = 8;
const H: i32 = 6;

fn scene(elements: Vec<Element>) -> Scene {
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: Size { w: W, h: H },
        elements,
    }
}

fn fill(x: i32, y: i32, w: i32, h: i32, colour: u32) -> Element {
    Element::new(Content::Fill, Rect::new(x, y, w, h), colour)
}

fn drawn(scene: &Scene, areas: &[Rect]) -> Vec<u32> {
    let mut pixels = vec![0xee; (W * H) as usize];
    let mut canvas = Canvas {
        pixels: &mut pixels,
        size: scene.size,
    };
    canvas.draw(scene, areas, &mut NoPixels);
    pixels
}

/// The picture as text: one letter per colour.
fn picture(pixels: &[u32]) -> Vec<String> {
    let letter = |p: &u32| match p {
        0 => '.',
        1 => 'a',
        2 => 'b',
        0xee => '?',
        _ => '#',
    };
    let rows = pixels.chunks(W as usize);
    rows.map(|row| row.iter().map(letter).collect()).collect()
}

fn whole() -> Rect {
    Rect::new(0, 0, W, H)
}

#[test]
fn later_elements_cover_earlier_ones_and_gaps_are_black() {
    let scene = scene(vec![fill(1, 1, 4, 3, 1), fill(3, 2, 9, 9, 2)]);
    assert_eq!(
        picture(&drawn(&scene, &[whole()])),
        [
            "........", ".aaaa...", ".aabbbbb", ".aabbbbb", "...bbbbb", "...bbbbb"
        ]
    );
}

#[test]
fn only_the_damaged_area_is_touched() {
    let scene = scene(vec![fill(-2, -2, 20, 20, 1)]);
    let got = picture(&drawn(&scene, &[Rect::new(6, 4, 9, 9)]));
    assert_eq!(got[3], "????????");
    assert_eq!(got[4], "??????aa");
}

#[test]
fn borders_clips_opacity_and_corners() {
    let mut border = fill(0, 0, 4, 4, 1);
    border.content = Content::Border(1);
    let mut clipped = fill(4, 0, 4, 4, 2);
    clipped.clip = Some(Rect::new(5, 1, 2, 2));
    let got = picture(&drawn(&scene(vec![border, clipped]), &[whole()]));
    assert_eq!(&got[..4], ["aaaa....", "a..a.bb.", "a..a.bb.", "aaaa...."]);

    let mut half = fill(0, 0, 1, 1, 0xff_8000);
    half.opacity = 0.5;
    let pixels = drawn(&scene(vec![fill(0, 0, 1, 1, 0x00_0000), half]), &[whole()]);
    assert_eq!(pixels[0], 0x7f_4000);

    // Corners are rounded in `effects`, whose edges are mixed: no letters.
    let mut round = fill(0, 0, 6, 6, 0xff_ffff);
    round.corner_radius = 3;
    let got = drawn(&scene(vec![round]), &[whole()]);
    assert_eq!(got[0], 0, "the corner is left black");
    assert_eq!(got[3 * W as usize + 3], 0xff_ffff);
}

#[test]
fn scale_shrinks_about_the_centre() {
    let mut small = fill(0, 0, 8, 6, 1);
    small.scale = 0.5;
    assert_eq!(small.scaled(), Rect::new(2, 1, 4, 3));
}

#[test]
fn numbers_are_blocks_in_the_middle() {
    let number = Element::new(Content::Number(1), Rect::new(0, 0, 30, 15), 1);
    let mut blocks = Vec::new();
    digits(number.rect, 1, |b| blocks.push((b.loc.x, b.loc.y)));
    assert_eq!(
        blocks,
        [
            (14, 5),
            (13, 6),
            (14, 6),
            (14, 7),
            (14, 8),
            (13, 9),
            (14, 9),
            (15, 9)
        ]
    );
    // Too small to hold a block: nothing, not a panic.
    digits(Rect::new(0, 0, 2, 2), 1234, |_| panic!("drew"));
}

#[test]
fn damage_is_everything_without_a_comparable_old_picture() {
    let new = scene(vec![fill(0, 0, 1, 1, 1)]);
    let mut other = scene(vec![]);
    other.size.w += 1;
    let mut out = Vec::new();
    for old in [None, Some(&other)] {
        damage(old, &new, &mut out);
        assert_eq!(out, [whole()]);
    }
}

#[test]
fn damage_is_nothing_for_the_same_picture() {
    let new = scene(vec![fill(0, 0, 3, 3, 1)]);
    let mut out = vec![whole()];
    damage(Some(&new), &new, &mut out);
    assert!(out.is_empty());
}

#[test]
fn damage_covers_where_a_moved_element_was_and_is() {
    let old = scene(vec![fill(0, 0, 8, 6, 1), fill(0, 0, 2, 2, 2)]);
    let new = scene(vec![fill(0, 0, 8, 6, 1), fill(4, 2, 2, 2, 2)]);
    let mut out = Vec::new();
    damage(Some(&old), &new, &mut out);
    assert_eq!(out, [Rect::new(0, 0, 2, 2), Rect::new(4, 2, 2, 2)]);
    // Redrawing only that gives the same picture as drawing it all.
    let mut pixels = drawn(&old, &[whole()]);
    let mut canvas = Canvas {
        pixels: &mut pixels,
        size: new.size,
    };
    canvas.draw(&new, &out, &mut NoPixels);
    assert_eq!(pixels, drawn(&new, &[whole()]));
}

#[test]
fn many_damaged_areas_are_joined() {
    let dots = |colour| (0..40).map(|i| fill(i % 8, i / 8, 1, 1, colour)).collect();
    let mut out = Vec::new();
    damage(Some(&scene(dots(1))), &scene(dots(2)), &mut out);
    assert!(out.len() <= MOST_RECTS);
    let all = out.iter().fold(out[0], |a, &b| join(a, b));
    assert_eq!(all, Rect::new(0, 0, 8, 5));
}

/// Pixels that read as their column in the surface shown, and their row.
struct Numbered;

impl Pixels for Numbered {
    fn row(&mut self, _: &Shown, _: (i32, i32), from: (i32, i32), into: &mut [u32]) {
        for (i, pixel) in into.iter_mut().enumerate() {
            *pixel = ((from.0 + i as i32) * 100 + from.1) as u32;
        }
    }
}

fn surface(rect: Rect, crop: i32, version: u64) -> Element {
    let shown = Shown {
        key: key(),
        source: [0, 0, crop * 256, crop * 256],
        transform: Default::default(),
        version,
        recent: [
            Rect::new(0, 0, 1, 1),
            Rect::new(1, 1, 1, 1),
            Rect::new(0, 0, 99, 99),
        ],
    };
    Element::new(Content::Surface(shown), rect, 0)
}

fn key() -> SurfaceKey {
    SurfaceKey {
        client: Handle::dangling(),
        surface: Handle::dangling(),
    }
}

#[test]
fn a_surface_is_fetched_from_where_it_lies() {
    let scene = scene(vec![surface(Rect::new(2, 1, 4, 3), 4, 1)]);
    let mut pixels = vec![0; (W * H) as usize];
    let mut canvas = Canvas {
        pixels: &mut pixels,
        size: scene.size,
    };
    canvas.draw(&scene, &[Rect::new(3, 2, 2, 1)], &mut Numbered);
    // Canvas (3, 2) is surface (1, 1).
    let row = &pixels[(2 * W + 3) as usize..][..2];
    assert_eq!(row, [101, 201]);
}

#[test]
fn only_what_a_surface_says_changed_is_redrawn() {
    let at = Rect::new(1, 1, 6, 4);
    let old = scene(vec![surface(at, 1, 4)]);
    let mut areas = Vec::new();
    damage(Some(&old), &scene(vec![surface(at, 1, 5)]), &mut areas);
    assert_eq!(areas, [Rect::new(1, 1, 1, 1)]);
    damage(Some(&old), &scene(vec![surface(at, 1, 6)]), &mut areas);
    assert_eq!(areas, [Rect::new(1, 1, 1, 1), Rect::new(2, 2, 1, 1)]);
}

#[test]
fn everything_is_redrawn_when_too_much_happened() {
    let at = Rect::new(1, 1, 6, 4);
    let old = scene(vec![surface(at, 1, 4)]);
    let moved = Rect::new(2, 1, 6, 4);
    let mut areas = Vec::new();
    for new in [surface(at, 1, 9), surface(at, 1, 3), surface(moved, 1, 5)] {
        damage(Some(&old), &scene(vec![new]), &mut areas);
        let covered: i32 = areas.iter().map(|a| a.size.w * a.size.h).sum();
        assert!(covered >= 24, "{areas:?}");
    }
}

#[test]
fn no_pixel_is_damaged_twice() {
    let old = scene(vec![fill(0, 0, 4, 4, 1), fill(2, 2, 4, 4, 1)]);
    let new = scene(vec![fill(1, 0, 4, 4, 1), fill(3, 2, 4, 4, 1)]);
    let mut areas = Vec::new();
    damage(Some(&old), &new, &mut areas);
    for (i, a) in areas.iter().enumerate() {
        for b in &areas[i + 1..] {
            let common = intersection(*a, *b).size;
            assert!(common.w == 0 || common.h == 0, "{areas:?}");
        }
    }
}

#[test]
fn a_surface_drawn_small_is_redrawn_whole() {
    let mut small = surface(Rect::new(1, 1, 6, 4), 12, 4);
    small.smooth = true;
    let mut next = surface(Rect::new(1, 1, 6, 4), 12, 5);
    next.smooth = true;
    let mut areas = Vec::new();
    damage(Some(&scene(vec![small])), &scene(vec![next]), &mut areas);
    assert_eq!(areas, [Rect::new(1, 1, 6, 4)]);
}

#[test]
fn a_shadow_that_moved_or_came_leaves_a_still_window_alone() {
    let cast = |x| {
        let content = Content::Shadow { blur: 4, offset: 0 };
        Element::new(content, Rect::new(x, 10, 20, 20), 0)
    };
    let window = |x, colour| Element::new(Content::Fill, Rect::new(x, 10, 20, 20), colour);
    let of = |shadows: &[i32], moving| {
        let mut elements: Vec<_> = shadows.iter().map(|&x| cast(x)).collect();
        elements.extend([window(moving, 1), window(100, 2)]);
        Scene {
            fullscreen: false,
            wallpaper: 0,
            size: Size { w: 200, h: 40 },
            elements,
        }
    };
    let touches_the_still_one = |old: &Scene, new: &Scene| {
        let mut out = Vec::new();
        damage(Some(old), new, &mut out);
        let inside = Rect::new(100, 10, 20, 20);
        out.iter().any(|&r| intersection(r, inside).size.w > 0)
    };
    let old = of(&[10, 100], 10);
    assert!(!touches_the_still_one(&old, &of(&[14, 100], 14)));
    let came = of(&[10, 40, 100], 10);
    assert!(!touches_the_still_one(&old, &came));
    assert!(!touches_the_still_one(&came, &old));
}
