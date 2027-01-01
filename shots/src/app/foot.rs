//! What can be done with the picture, what came of it, and how large it is.

use qxtui::Point;
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};

use desk::sketch::cut;

use super::{Act, Shots, Tool};
use crate::marks::What;
use crate::view::sides;

const MARGIN: i32 = 2;

#[derive(Default)]
pub struct FootView {
    laid: Vec<([i32; 2], Act)>,
    pointer: Option<i32>,
}

impl Styled for FootView {}

type Word = (&'static str, &'static str, Act);

/// What can be done right now, the most likely first.
fn words(app: &Shots) -> Vec<Word> {
    if app.asks {
        return vec![("Enter", "yes", Act::Yes), ("Esc", "no", Act::No)];
    }
    if app.base.is_err() {
        return vec![("Esc", "close", Act::Close)];
    }
    if app.typing.is_some() {
        // a click beside it does the same
        return vec![("Enter", "done", Act::No), ("Shift Enter", "another line", Act::No)];
    }
    if app.is_cutting() {
        return vec![("Enter", "keep this piece", Act::Keep), ("Ctrl Z", "undo", Act::Back)];
    }
    let mut words = vec![("Enter", "copy and close", Act::Done), ("Ctrl S", "save", Act::Save)];
    if app.history.can_go_back() {
        words.push(("Ctrl Z", "undo", Act::Back));
    }
    let chosen = app.chosen.and_then(|nth| app.history.now.marks.get(nth));
    if app.tool == Tool::Box || chosen.is_some_and(|m| matches!(m.what, What::Box { .. })) {
        words.push(("F", if app.is_full { "outline" } else { "filled" }, Act::Full));
    }
    if chosen.is_some() {
        words.push(("Del", "remove", Act::Remove));
    }
    if app.history.can_go_again() {
        words.push(("Ctrl Y", "redo", Act::Again));
    }
    words
}

impl FootView {
    fn at(&self, x: i32) -> Option<Act> {
        self.laid.iter().find(|([from, to], _)| (*from..*to).contains(&x)).map(|(_, act)| *act)
    }
}

impl Widget<Shots> for FootView {
    type Event = Act;

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Shots, Act>, event: &MouseEvent) -> bool {
        if event.kind != MouseKind::Motion {
            return false;
        }
        self.pointer = Some(event.x - cx.ui.rect().x);
        true
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Shots, Act>, _to: WidgetId) {
        self.pointer = None;
        cx.ui.repaint();
    }

    fn pointer_shape(&self, cx: &View<'_, Shots>, at: Point) -> Option<PointerShape> {
        self.at(at.x - cx.rect().x).map(|_| PointerShape::Hand)
    }

    fn click(&mut self, cx: &mut Cx<'_, Shots, Act>, at: Point) {
        if let Some(act) = self.at(at.x) {
            cx.ui.emit(act);
        }
    }

    fn paint(&mut self, cx: &View<'_, Shots>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        self.laid.clear();
        let mut end = canvas.width() - MARGIN;
        let mut x = MARGIN;
        if app.asks {
            x += canvas.text(x, 0, "Close without keeping it?", ink(theme.warning)) + 3;
        } else if let Some((said, is_bad)) = &app.said {
            let fg = if *is_bad { theme.warning } else { theme.text };
            canvas.text(x, 0, &cut(said, end - x), ink(fg));
            return;
        } else if app.base.is_ok() {
            let long = sides(app.kept()).map(|side| side as i32);
            let near = (app.view.scale * 100.0).round();
            let told = format!("{} × {}   {near} %", long[0], long[1]);
            let wide = width::of_text(&told);
            if wide + 24 < end {
                canvas.text(end - wide, 0, &told, ink(theme.dim));
                end -= wide + 3;
            }
        }
        let hover = self.pointer;
        for (key, does, act) in words(app) {
            let wide = width::of_text(key) + 1 + width::of_text(does);
            if x + wide > end {
                break;
            }
            let is_hover = hover.is_some_and(|at| (x..x + wide).contains(&at));
            canvas.text(x, 0, key, ink(theme.accent));
            let fg = if is_hover { theme.text } else { theme.dim };
            canvas.text(x + wide - width::of_text(does), 0, does, ink(fg));
            self.laid.push(([x, x + wide], act));
            x += wide + 3;
        }
    }
}
