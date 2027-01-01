//! What is typed, which is always for finding.

use desk::sketch::{Shelf, Sketch, cut};
use qxtui::Rect;
use qxtui::core::canvas::{Canvas, Sign};
use qxtui::core::{Cx, Flags, Styled, View, Widget};
use qxtui::render::drawing::Camera;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{KeyEvent, PointerShape};
use qxtui::widgets::line_edit::{Edit, LineEdit};
use qxtui::{Point, Size};

use super::{Copies, sign};
use crate::words::count;

/// Where things begin, and where words do that stand beside a sign.
pub const MARGIN: i32 = 1;
pub const NAMES: i32 = 4;
/// The columns a sign has, which is in the middle of them.
pub const SIGN: i32 = 3;

#[derive(Default)]
pub struct FindView {
    edit: LineEdit,
    marks: Sketch,
}

impl Styled for FindView {}

impl FindView {
    pub fn typed(&self) -> &str {
        self.edit.text()
    }

    pub fn is_at_end(&self) -> bool {
        self.edit.cursor() == self.edit.text().len() && self.edit.selection().is_none()
    }

    pub fn empty(&mut self) {
        self.edit.set_text("");
    }

    fn took(&mut self, cx: &mut Cx<'_, Copies, ()>, edit: Edit) -> bool {
        let edit = match edit {
            Edit::Ignored => return false,
            Edit::Paste => match cx.ui.read_clipboard() {
                Some(text) => self.edit.insert(&text),
                None => Edit::Used,
            },
            edit => edit,
        };
        if let Edit::Cut(text) = &edit {
            cx.ui.copy_silently(text);
        }
        cx.app.find(&mut cx.ui, self.edit.text());
        cx.ui.repaint();
        true
    }
}

/// The columns there are for what is typed.
fn room(w: i32) -> i32 {
    (w - NAMES - MARGIN - 1).max(1)
}

impl Widget<Copies> for FindView {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, as_painted: true, ..Flags::default() }
    }

    fn key(&mut self, cx: &mut Cx<'_, Copies, ()>, key: &KeyEvent) -> bool {
        let edit = self.edit.key(key, room(cx.ui.rect().w));
        self.took(cx, edit)
    }

    fn paste(&mut self, cx: &mut Cx<'_, Copies, ()>, text: &str) -> bool {
        let edit = self.edit.insert(text);
        self.took(cx, edit)
    }

    fn pointer_shape(&self, _cx: &View<'_, Copies>, at: Point) -> Option<PointerShape> {
        (at.y == 0).then_some(PointerShape::Text)
    }

    fn click(&mut self, cx: &mut Cx<'_, Copies, ()>, at: Point) {
        let index = self.edit.index_at(at.x - NAMES, 0, room(cx.ui.rect().w));
        self.edit.move_to(index, false);
        cx.ui.repaint();
    }

    fn paint(&mut self, cx: &View<'_, Copies>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, units) = (canvas.width(), canvas.units());
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };

        let (glass, glass_ink) = (Rect::new(MARGIN, 0, SIGN, 1), ink(theme.accent));

        let all = app.shelf.items().len();
        let found = app.shelf.found(&app.words).count();
        let told = match app.words.is_empty() {
            _ if all == 0 => String::new(),
            true => count(all, "copy", "copies"),
            false => format!("{found} of {all}"),
        };
        if self.edit.text().is_empty() {
            canvas.text(NAMES + 1, 0, "find a copy", ink(theme.dim));
        }
        if width::of_text(self.edit.text()).max(11) + width::of_text(&told) + 3 < room(w) {
            canvas.text_right(0, &told, ink(theme.dim), MARGIN);
        }
        let from = self.edit.scroll_to_cursor(room(w));
        let text = self.edit.text();
        canvas.text(NAMES, 0, &cut(&text[from..], room(w)), ink(theme.text));
        if let Some(chosen) = self.edit.selection().filter(|chosen| chosen.end > from) {
            let start = chosen.start.max(from);
            let x = self.edit.columns(from..start);
            let words = cut(&text[start..chosen.end], room(w) - x);
            let marked = TextStyle { bg: theme.accent, ..ink(canvas.ink_on(theme.accent)) };
            canvas.text(NAMES + x, 0, &words, marked);
        }

        self.marks.begin(canvas);
        let caret = NAMES + self.edit.columns(from..self.edit.cursor());
        if self.marks.dots() {
            let on = self.edit.cursor()..self.edit.next(self.edit.cursor());
            let under = if on.is_empty() { " " } else { &text[on] };
            let ink = TextStyle { bg: theme.accent, ..ink(canvas.ink_on(theme.accent)) };
            canvas.text(caret, 0, under, ink);
            return sign(canvas, glass, (Sign::Search, "⌕"), glass_ink);
        }
        let across = [MARGIN, w - MARGIN].map(|x| units.of(x, 0)[0]);
        let light = Shelf { across, foot: units.row * 0.98, high: units.row * 0.86 };
        self.marks.shelf(light, theme.accent, 1.0);
        let x = units.of(caret, 0)[0];
        self.marks.line([x, units.row * 0.16], [x, units.row * 0.82], 0.34, theme.accent, 1.0);
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        canvas.drawing(Rect::new(0, 0, w, 1), self.marks.drawn(), still, theme.panel_bg);
        // a sign lies on what was drawn before it
        sign(canvas, glass, (Sign::Search, "⌕"), glass_ink);
    }

    fn measure(&mut self, _cx: &View<'_, Copies>, room: Size) -> Size {
        Size::new(room.w, 2)
    }
}
