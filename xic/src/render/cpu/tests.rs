use super::*;

const W: i32 = 8;
const H: i32 = 6;

fn scene(elements: Vec<Element>) -> Scene {
    Scene {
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
    canvas.draw(scene, areas);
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

    let mut round = fill(0, 0, 6, 6, 1);
    round.corner_radius = 3;
    let got = picture(&drawn(&scene(vec![round]), &[whole()]));
    assert_eq!(got[0], ".aaaa...");
    assert_eq!(got[2], "aaaaaa..");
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
    canvas.draw(&new, &out);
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
