//! The bar under what has pages or chapters: where one is, and what the pointer can do. It is
//! the viewer's bar, of one row.

use qxtui::core::canvas::Canvas;
use qxtui::render::{TextStyle, width};
use qxtui::{Point, Rect};

use super::bar::{self, Brush};
use super::signs::Sign;
use super::tones::Surface;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Contents,
    Back,
    Next,
    Smaller,
    Fit,
    Larger,
}

/// What the bar says.
pub struct Says<'a> {
    /// Whether the list of chapters shows, if there is one.
    pub contents: Option<bool>,
    /// Where one is, between the two signs that go on from there.
    pub place: Option<&'a str>,
    /// How large it is shown, where that can be changed.
    pub zoom: Option<&'a str>,
}

/// A sign's columns, and those between two groups.
const SIGN: i32 = 3;
const APART: i32 = 2;

/// Where the buttons were painted last.
#[derive(Debug, Default)]
pub struct Foot {
    buttons: Vec<(Rect, Button)>,
    /// The one under the pointer.
    over: Option<Button>,
}

impl Foot {
    /// The button at a point of the widget.
    pub fn at(&self, at: Point) -> Option<Button> {
        let hit = self.buttons.iter().find(|(area, _)| area.contains(at.x, at.y));
        hit.map(|(_, button)| *button)
    }

    /// Lights the button at `at`, or none; whether that looks different.
    pub fn point(&mut self, at: Option<Point>) -> bool {
        let over = at.and_then(|at| self.at(at));
        std::mem::replace(&mut self.over, over) != over
    }

    pub fn paint(&mut self, canvas: &mut Canvas<'_>, y: i32, says: &Says<'_>, surface: &Surface) {
        self.buttons.clear();
        // wide enough that the signs don't move as the pages and sizes go by
        let place = says.place.map(|words| (words, width::of_text(words).max(7)));
        let zoom = says.zoom.map(|words| (words, width::of_text(words).max(10)));
        let mut contents = says.contents;
        let (mut place, mut zoom) = (place, zoom);
        let wide = |contents: bool, place: Option<i32>, zoom: Option<i32>| {
            let groups = [
                contents.then_some(SIGN),
                place.map(|words| words + 2 * SIGN),
                zoom.map(|words| words + 2 * SIGN),
            ];
            let count = groups.iter().flatten().count() as i32;
            groups.iter().flatten().sum::<i32>() + APART * (count - 1).max(0) + 2
        };
        let room = canvas.width() - 2;
        let needs =
            |contents: Option<bool>, place: Option<(&str, i32)>, zoom: Option<(&str, i32)>| {
                wide(contents.is_some(), place.map(|p| p.1), zoom.map(|z| z.1))
            };
        // what matters least goes first
        if needs(contents, place, zoom) > room {
            zoom = None;
        }
        if needs(contents, place, zoom) > room {
            contents = None;
        }
        if needs(contents, place, zoom) > room {
            place = None;
        }
        if contents.is_none() && place.is_none() && zoom.is_none() {
            return;
        }
        let columns = needs(contents, place, zoom);
        let area = Rect::new((canvas.width() - columns) / 2, y, columns, 1);
        let Surface { tones, ground, masks } = *surface;
        bar::pill(canvas, area, tones.body, ground, masks);
        let over = self.over;
        let mut brush = Brush { canvas, masks, tones, bg: tones.body };
        let mut x = area.x + 1;
        let mut sign = |brush: &mut Brush<'_, '_>, x: i32, mark: Sign, plain: &str, button| {
            let cells = Rect::new(x, y, SIGN, 1);
            brush.sign(mark, cells, 22, over == Some(button), plain);
            self.buttons.push((cells, button));
        };
        if let Some(shows) = contents {
            // lit while the list shows
            let tones = brush.tones;
            if shows {
                brush.tones.text = tones.accent;
            }
            sign(&mut brush, x, Sign::List, "◧", Button::Contents);
            brush.tones = tones;
            x += SIGN + APART;
        }
        if let Some((words, columns)) = place {
            sign(&mut brush, x, Sign::Before, "‹", Button::Back);
            brush.write(x + SIGN + (columns - width::of_text(words)) / 2, y, words, tones.text);
            sign(&mut brush, x + SIGN + columns, Sign::After, "›", Button::Next);
            x += columns + 2 * SIGN + APART;
        }
        if let Some((words, columns)) = zoom {
            sign(&mut brush, x, Sign::Less, "−", Button::Smaller);
            sign(&mut brush, x + SIGN + columns, Sign::More, "+", Button::Larger);
            let ink = if over == Some(Button::Fit) { tones.accent } else { tones.dim };
            let style = TextStyle { fg: ink, bg: tones.body, bold: false };
            let from = x + SIGN + (columns - width::of_text(words)) / 2;
            brush.canvas.text(from, y, words, style);
            self.buttons.push((Rect::new(x + SIGN, y, columns, 1), Button::Fit));
        }
    }
}
