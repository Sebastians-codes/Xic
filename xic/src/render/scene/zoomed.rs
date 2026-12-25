//! Windows drawn small, as the overview and the window switcher show them:
//! the elements a window gave, moved and shrunk by one [`Zoom`].

use layout::Zoom;

use super::{Content, Element};

/// Draws the elements from `from` on as `zoom` has them. Their corners and
/// borders shrink with them; what was blurred behind them is left out, as a
/// blurred picture of what lies there cannot be shrunk. The wallpaper's can.
pub fn zoomed(elements: &mut Vec<Element>, from: usize, zoom: Zoom) {
    let mut at = 0;
    elements.retain(|e| {
        at += 1;
        at <= from || !matches!(e.content, Content::Backdrop(_))
    });
    for element in elements.iter_mut().skip(from) {
        element.rect = zoom.rect(element.rect);
        element.clip = element.clip.map(|c| zoom.rect(c));
        element.corner_radius = zoom.length(element.corner_radius);
        element.blur = false;
        match &mut element.content {
            Content::Border(width) if *width > 0 => *width = zoom.length(*width).max(1),
            Content::Gradient { width, .. } if *width > 0 => *width = zoom.length(*width).max(1),
            Content::Shadow { blur, offset } => {
                (*blur, *offset) = (zoom.length(*blur), zoom.length(*offset));
            }
            Content::Surface(_) => element.smooth = zoom.scale < 1.0,
            Content::Frosted(of) => of.drawn = zoom.rect(of.drawn),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use layout::Rect;

    use super::*;

    fn half() -> Zoom {
        Zoom::fit(Rect::new(0, 0, 800, 600), Rect::new(0, 0, 400, 300))
    }

    #[test]
    fn corners_and_borders_shrink_with_the_rectangle_and_stay_seen() {
        let mut ring = Element::new(Content::Border(1), Rect::new(100, 100, 200, 100), 0);
        ring.corner_radius = 12;
        ring.clip = Some(Rect::new(100, 100, 100, 100));
        let mut elements = vec![ring, ring];
        zoomed(&mut elements, 1, half());
        assert_eq!(elements[0], ring);
        let small = elements[1];
        assert_eq!(small.rect, Rect::new(50, 50, 100, 50));
        assert_eq!(small.clip, Some(Rect::new(50, 50, 50, 50)));
        assert_eq!(
            (small.corner_radius, small.content),
            (6, Content::Border(1))
        );
    }
}
