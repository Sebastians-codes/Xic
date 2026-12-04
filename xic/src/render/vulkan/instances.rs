//! A scene as the rectangles the GPU draws, back to front: clipping and scale
//! applied, borders and numbers broken into their rectangles. Pure. Corner
//! radius and blur are not drawn yet.

use layout::Rect;

use crate::render::cpu::{digits, sides};
use crate::render::scene::{Content, Element, Scene, intersection};

/// One rectangle, laid out as the vertex shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Instance {
    /// x, y, width, height in pixels.
    pub rect: [i32; 4],
    /// Red, green, blue and alpha, one byte each, red first in memory.
    pub colour: [u8; 4],
}

fn colour(element: &Element) -> [u8; 4] {
    let [_, r, g, b] = element.colour.to_be_bytes();
    let alpha = (element.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    [r, g, b, alpha]
}

/// Calls `emit` with every rectangle of the scene that shows something.
pub fn each(scene: &Scene, mut emit: impl FnMut(Instance)) {
    let screen = Rect::new(0, 0, scene.size.w, scene.size.h);
    for element in &scene.elements {
        let area = intersection(element.bounds(), screen);
        let colour = colour(element);
        if colour[3] == 0 {
            continue;
        }
        let mut show = |rect: Rect| {
            let seen = intersection(rect, area);
            if seen.size.w > 0 && seen.size.h > 0 {
                let rect = [seen.loc.x, seen.loc.y, seen.size.w, seen.size.h];
                emit(Instance { rect, colour });
            }
        };
        let rect = element.scaled();
        match element.content {
            Content::Fill => show(rect),
            Content::Border(width) => sides(rect, width).into_iter().for_each(show),
            Content::Number(value) => digits(rect, value, show),
            // Clients' pixels are not uploaded yet: they come with M4's
            // textures.
            Content::Surface(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use layout::Size;

    use super::*;

    fn list(elements: Vec<Element>) -> Vec<Instance> {
        let scene = Scene {
            size: Size { w: 100, h: 60 },
            elements,
        };
        let mut found = Vec::new();
        each(&scene, |i| found.push(i));
        found
    }

    fn fill(x: i32, y: i32, w: i32, h: i32) -> Element {
        Element::new(Content::Fill, Rect::new(x, y, w, h), 0x11_2233)
    }

    #[test]
    fn rectangles_are_cut_to_the_screen_and_their_clip() {
        let mut clipped = fill(0, 0, 50, 50);
        clipped.clip = Some(Rect::new(10, 20, 5, 5));
        let found = list(vec![fill(-5, 50, 20, 20), clipped]);
        let rects: Vec<_> = found.iter().map(|i| i.rect).collect();
        assert_eq!(rects, [[0, 50, 15, 10], [10, 20, 5, 5]]);
        assert_eq!(found[0].colour, [0x11, 0x22, 0x33, 0xff]);
    }

    #[test]
    fn what_shows_nothing_is_left_out() {
        let mut clear = fill(0, 0, 5, 5);
        clear.opacity = 0.0;
        assert!(list(vec![fill(200, 0, 5, 5), fill(0, 0, 0, 5), clear]).is_empty());
    }

    #[test]
    fn borders_are_four_sides_and_numbers_their_blocks() {
        let mut border = fill(0, 0, 10, 10);
        border.content = Content::Border(1);
        assert_eq!(list(vec![border]).len(), 4);
        let number = Element::new(Content::Number(1), Rect::new(0, 0, 30, 15), 1);
        // The digit 1 has eight blocks.
        assert_eq!(list(vec![number]).len(), 8);
    }
}
