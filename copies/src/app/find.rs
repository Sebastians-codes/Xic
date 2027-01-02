//! What is typed, which is always for finding.

use desk::Beat;
use desk::glide::{go, quick};
use desk::sketch::{Shelf, Sketch, cut};
use qxtui::Rect;
use qxtui::core::canvas::{Canvas, Sign};
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{KeyEvent, MouseEvent, MouseKind, PointerShape};
use qxtui::widgets::line_edit::{Edit, LineEdit};
use qxtui::{Point, Size};

use super::{Copies, look, sign};
use crate::item::Family;
use crate::words::count;

/// Where things begin, and where words do that stand beside a sign.
pub const MARGIN: i32 = 1;
pub const NAMES: i32 = 4;
/// The columns a sign has, which is in the middle of them.
pub const SIGN: i32 = 3;
const GLASS: look::Mark = (Some(Sign::Search), "⌕");
/// The columns that are kept for what is typed.
const TYPED: i32 = 16;
/// How bright the line is before anything is typed.
const REST: f32 = 0.3;

/// One kind among those there are, or all of them, as it was painted.
struct Named {
    /// From which column to which.
    across: [i32; 2],
    only: Option<Family>,
}

#[derive(Default)]
pub struct FindView {
    edit: LineEdit,
    marks: Sketch,
    named: Vec<Named>,
    pointer: Option<Point>,
    /// The light on the line.
    bright: f32,
    beat: Beat,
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

/// What is said of the copies there are: how many, or how many were found, and of each kind.
struct Told {
    all: String,
    /// The kinds with what is said of them, where there is more than one.
    kinds: Vec<(Family, String, usize)>,
}

impl Told {
    fn of(app: &Copies) -> Self {
        let all = app.shelf.items().len();
        let found = app.shelf.found().count();
        let all = match app.shelf.words().is_empty() {
            _ if all == 0 => String::new(),
            true => count(all, "copy", "copies"),
            false => format!("{found} of {all}"),
        };
        let mut kinds = app.families();
        if kinds.len() < 2 {
            kinds.clear();
        }
        let said = |(of, found): (Family, usize)| {
            let [one, many] = of.names();
            (of, count(found, one, many), found)
        };
        Self { all, kinds: kinds.into_iter().map(said).collect() }
    }

    /// Without what a kind is called: its sign says it.
    fn short(mut self) -> Self {
        for (_, said, found) in &mut self.kinds {
            *said = found.to_string();
        }
        self
    }

    /// Only the one that is shown.
    fn only(mut self, only: Option<Family>) -> Self {
        self.kinds.retain(|(of, ..)| Some(*of) == only);
        self
    }

    fn wide(&self) -> i32 {
        let kinds = self.kinds.iter().map(|(_, said, _)| APART + SIGNED + width::of_text(said));
        width::of_text(&self.all) + kinds.sum::<i32>()
    }
}

/// The columns between two kinds, and those of a sign, which is in the middle of them.
const APART: i32 = 1;
const SIGNED: i32 = SIGN;

impl FindView {
    fn named_at(&self, at: Point) -> Option<Option<Family>> {
        let on = |named: &&Named| (named.across[0]..named.across[1]).contains(&at.x) && at.y == 0;
        self.named.iter().find(on).map(|named| named.only)
    }

    /// Says what there is in at most `room` columns, as much of it as they hold, up to the right edge.
    fn paint_told(&mut self, app: &Copies, canvas: &mut Canvas<'_>, room: i32) {
        self.named.clear();
        let fits = |told: &Told| told.wide() <= room;
        let forms = [Told::of(app), Told::of(app).short(), Told::of(app).only(app.only)];
        let Some(told) = forms.into_iter().find(fits) else { return };
        let theme = canvas.theme();
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        let on = self.pointer.and_then(|at| self.named_at(at));
        let mut x = canvas.width() - MARGIN - told.wide();
        let wide = width::of_text(&told.all);
        let lit = on == Some(None) && app.only.is_some();
        let all = if lit { theme.text } else { theme.dim };
        canvas.text(x, 0, &told.all, ink(all));
        self.named.push(Named { across: [x, x + wide], only: None });
        x += wide;
        for (family, said, found) in told.kinds {
            x += APART;
            let wide = SIGNED + width::of_text(&said);
            let is_only = app.only == Some(family);
            let ground = theme.overlay_ground();
            let gone = if found == 0 { 0.6 } else { 0.0 };
            let fg = match () {
                () if is_only => theme.accent,
                () if on == Some(Some(family)) => theme.text,
                () => theme.dim.mix(ground, gone),
            };
            let color = look::colour(family, theme).mix(ground, gone);
            sign(canvas, Rect::new(x, 0, SIGNED, 1), look::mark(family), ink(color));
            canvas.text(x + SIGNED, 0, &said, TextStyle { bold: is_only, ..ink(fg) });
            self.named.push(Named { across: [x, x + wide], only: Some(family) });
            x += wide;
        }
    }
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

    fn prepare(&mut self, cx: &mut Cx<'_, Copies, ()>) {
        let since = self.beat.since(cx);
        let to = if self.edit.text().is_empty() { REST } else { 1.0 };
        let moving = go(&mut self.bright, to, quick(since), 0.02);
        self.beat.goes_on(cx, moving);
    }

    fn animate(&mut self, _cx: &mut Cx<'_, Copies, ()>, _key: u32, _value: f32) {}

    fn mouse(&mut self, cx: &mut Cx<'_, Copies, ()>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion {
            let at = Point::new(event.x - cx.ui.rect().x, event.y - cx.ui.rect().y);
            if self.pointer.replace(at) != Some(at) {
                cx.ui.repaint();
            }
        }
        false
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Copies, ()>, _to: WidgetId) {
        self.pointer = None;
        cx.ui.repaint();
    }

    fn pointer_shape(&self, cx: &View<'_, Copies>, at: Point) -> Option<PointerShape> {
        let at = Point::new(at.x - cx.rect().x, at.y - cx.rect().y);
        match self.named_at(at) {
            Some(_) => Some(PointerShape::Hand),
            None => (at.y == 0).then_some(PointerShape::Text),
        }
    }

    fn click(&mut self, cx: &mut Cx<'_, Copies, ()>, at: Point) {
        if let Some(only) = self.named_at(at) {
            // the one that is shown alone lets the others come back
            let only = only.filter(|_| only != cx.app.only);
            return cx.app.narrow(&mut cx.ui, only);
        }
        let index = self.edit.index_at(at.x - NAMES, 0, room(cx.ui.rect().w));
        self.edit.move_to(index, false);
        cx.ui.repaint();
    }

    fn paint(&mut self, cx: &View<'_, Copies>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, units) = (canvas.width(), canvas.units());
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };

        let is_empty = self.edit.text().is_empty();
        let glass = Rect::new(MARGIN, 0, SIGN, 1);
        let glass_ink = ink(if is_empty { theme.dim } else { theme.accent });
        if is_empty {
            canvas.text(NAMES + 1, 0, "find a copy", ink(theme.dim));
        }
        let typed = width::of_text(self.edit.text()).max(TYPED) + 2;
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
            sign(canvas, glass, GLASS, glass_ink);
            return self.paint_told(app, canvas, room(w) - typed);
        }
        let across = [MARGIN, w - MARGIN].map(|x| units.of(x, 0)[0]);
        let light = Shelf { across, foot: units.row * 0.98, high: units.row * 0.86 };
        self.marks.shelf(light, theme.accent, self.bright);
        let x = units.of(caret, 0)[0];
        self.marks.line([x, units.row * 0.16], [x, units.row * 0.82], 0.34, theme.accent, 1.0);
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        canvas.drawing(Rect::new(0, 0, w, 1), self.marks.drawn(), still, theme.panel_bg);
        // a sign lies on what was drawn before it
        sign(canvas, glass, GLASS, glass_ink);
        self.paint_told(app, canvas, room(w) - typed);
    }

    fn measure(&mut self, _cx: &View<'_, Copies>, room: Size) -> Size {
        Size::new(room.w, 2)
    }
}
