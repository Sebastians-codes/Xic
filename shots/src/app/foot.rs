//! What can be done with the picture, what came of it, and how large it is.

use qxtui::Point;
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};

use desk::sketch::cut;

use super::lay::MARGIN;
use super::tools::Tool;
use super::{Act, Shots};

#[derive(Default)]
pub struct FootView {
    laid: Vec<([i32; 2], Act)>,
    pointer: Option<Act>,
}

impl Styled for FootView {}

type Word = (&'static str, &'static str, Act);

/// What can be done right now, the most likely first.
fn words(app: &Shots) -> Vec<Word> {
    if app.asks {
        let (yes, no) = (("Enter", "yes", Act::Yes), ("Esc", "no", Act::No));
        return match app.work {
            Some(_) => vec![yes, no, ("S", "save its layers and close", Act::Save)],
            None => vec![
                yes,
                no,
                ("S", "save it and close", Act::Save),
                ("L", "with its layers", Act::Layers),
            ],
        };
    }
    if app.base.is_err() {
        return vec![("Esc", "close", Act::Close)];
    }
    if app.typing.is_some() {
        // a click beside it does the same
        return vec![("Enter", "done", Act::No), ("Shift Enter", "another line", Act::No)];
    }
    if app.picks {
        return vec![("Esc", "take no colour", Act::Pick)];
    }
    if app.tool == Tool::Save {
        return vec![("Enter", "save the picture", Act::Export), ("Esc", "go back", Act::Leave)];
    }
    let is_cutting = app.is_cutting();
    let mut words = match is_cutting {
        true => vec![("Enter", "keep this piece", Act::Keep)],
        false => vec![("Enter", "copy and close", Act::Done), ("Ctrl S", "save", Act::Save)],
    };
    if app.history.can_go_back() {
        words.push(("Ctrl Z", "undo", Act::Back));
    }
    if app.history.can_go_again() {
        words.push(("Ctrl Y", "redo", Act::Again));
    }
    if app.history.now.pick.is_some() && !is_cutting {
        words.push(("Ctrl J", "copy it to a layer", Act::Carve(false)));
        words.push(("Del", "delete it", Act::Clear));
        words.push(("Esc", "choose nothing", Act::PickNone));
    } else if app.marked().len() > 1 {
        if app.no_group().is_none() {
            words.push(("Ctrl G", "group them", Act::Group));
        }
        words.push(("Del", "delete them", Act::Drop));
    } else if app.chosen.is_some() {
        words.push(("Del", "delete", Act::Remove));
        words.push(("Ctrl J", "double", Act::Double));
    } else if is_cutting {
        words.push(("Del", "all of it", Act::Remove));
    }
    if app.tool.looks() && !app.history.now.is_like(&app.history.now.bare()) {
        let way = if app.looks_back { "as it is" } else { "as it was" };
        words.push(("Y", way, Act::LookBack));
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
        let on = self.at(event.x - cx.ui.rect().x);
        std::mem::replace(&mut self.pointer, on) != on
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
            let told = app.measures().join("   ");
            let wide = width::of_text(&told);
            if wide + 24 < end {
                canvas.text(end - wide, 0, &told, ink(theme.dim));
                end -= wide + 3;
            }
        }
        for (key, does, act) in words(app) {
            let wide = width::of_text(key) + 1 + width::of_text(does);
            if x + wide > end {
                break;
            }
            // what can be done is there to be read, and not to be looked at
            let [key_ink, does_ink] = match self.pointer == Some(act) {
                true => [theme.accent, theme.text],
                false => [theme.text, theme.dim],
            };
            canvas.text(x, 0, key, ink(key_ink));
            canvas.text(x + wide - width::of_text(does), 0, does, ink(does_ink));
            self.laid.push(([x, x + wide], act));
            x += wide + 3;
        }
    }
}
