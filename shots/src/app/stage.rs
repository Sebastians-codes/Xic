//! The picture with what is drawn on it, as large as there is room for it.

use std::sync::Arc;

use desk::Beat;
use desk::glide::{go, part, quick};
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Drag, DropEffect, Flags, Picture, Styled, View as Look, Widget, WidgetId};
use qxtui::render::TextStyle;
use qxtui::terminal::pictures::Format;
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Point, Rect, Size};

use super::dial::Dial;
use super::hand::{Edge, Held, Under};
use super::menus::{self, Of};
use super::tools::Tool;
use super::{Msg, Shots, pixels};
use crate::history::Doc;
use crate::painter::{Painter, Shown};
use crate::view::{At, View};

/// How much is seen of what is cut away.
const AROUND: f32 = 0.3;
/// How much nearer a notch of the wheel goes.
const NOTCH: f32 = 1.18;

#[derive(Default)]
pub struct StageView {
    picture: Option<(Picture, Painter)>,
    doc: Arc<Doc>,
    /// The view as it is seen, on its way to what it is.
    view: Option<View>,
    /// How much is seen of the frame around a piece.
    frame: f32,
    shown: Option<Shown>,
    beat: Beat,
    pointer: Option<At>,
}

impl Styled for StageView {}

/// Goes on towards another view: its middle and how near it is, each by the same part.
fn glide(seen: &mut View, to: View, room: At, part: f32) -> bool {
    if *seen == to {
        return false;
    }
    let middle = |view: &View| view.place(room.map(|side| side / 2.0));
    let (mut at, goal) = (middle(seen), middle(&to));
    let near = 0.3 / to.scale;
    let mut moving = false;
    for side in 0..2 {
        moving |= go(&mut at[side], goal[side], part, near);
    }
    let mut scale = seen.scale.ln();
    moving |= go(&mut scale, to.scale.ln(), part, 0.002);
    *seen = if moving { View::around_free(at, scale.exp(), room) } else { to };
    moving
}

impl StageView {
    /// Where the pointer is, in pixels of the room.
    fn place(&self, cx: &Cx<'_, Shots, ()>, event: &MouseEvent) -> At {
        let (rect, cell) = (cx.ui.rect(), cx.ui.cell_pixels());
        let size = pixels(Size::new(1, 1), cell);
        let is_exact = cell.w > 0
            && event.px >= 0
            && event.px / cell.w == event.x
            && event.py / cell.h.max(1) == event.y;
        match is_exact {
            true => {
                [event.px - rect.x * cell.w, event.py - rect.y * cell.h].map(|v| v as f32 + 0.5)
            }
            false => [
                (event.x - rect.x) as f32 * size.w as f32 + size.w as f32 / 2.0,
                (event.y - rect.y) as f32 * size.h as f32 + size.h as f32 / 2.0,
            ],
        }
    }
}

impl Widget<Shots> for StageView {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags {
            focusable: true,
            clickable: true,
            captures_mouse: true,
            takes_right_button: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Shots, ()>) {
        let Ok(base) = cx.app.base.clone() else { return };
        let (rect, cell) = (cx.ui.rect(), cx.ui.cell_pixels());
        let room = pixels(Size::new(rect.w, rect.h), cell);
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let sides = [room.w as f32, room.h as f32];
        cx.app.stage = Point::new(rect.x, rect.y);
        let is_new = cx.app.has_room(sides);
        if std::mem::take(&mut cx.app.jumps) || is_new {
            // it is another window or lies in another way: nothing glides to where it is
            self.view = None;
            // what is said of it elsewhere was painted before
            cx.app.repaint(&mut cx.ui);
        }
        let since = self.beat.since(cx);
        let goal = cx.app.view;
        let seen = self.view.get_or_insert(goal);
        // in the hand it goes along at once
        let quick = if cx.app.has_hand() { 1.0 } else { quick(since) };
        let mut moving = glide(seen, goal, sides, quick);
        let is_cutting = cx.app.tool == Tool::Cut;
        moving |= go(&mut self.frame, if is_cutting { 1.0 } else { 0.0 }, part(since * 2.0), 0.01);
        self.beat.goes_on(cx, moving);
        cx.app.wave(&mut cx.ui);
        let now = &cx.app.history.now;
        let doc = if cx.app.looks_back { &now.bare() } else { now };
        if *self.doc != *doc {
            self.doc = Arc::new(doc.clone());
        }
        let app = &*cx.app;
        let chosen = app.mark().filter(|_| !app.looks_back && app.has_mark());
        let has_handles = matches!(app.tool, Tool::Move | Tool::Fade) && !app.looks_back;
        let accent = cx.ui.theme().accent.to_rgb();
        let shown = Shown {
            doc: Arc::clone(&self.doc),
            view: *seen,
            room,
            around: self.frame * AROUND,
            frame: self.frame,
            places: match chosen {
                // a text that has only begun has nothing to pull yet
                Some(mark) if mark.is_slip(0.0) => Vec::new(),
                Some(mark) => mark.places(),
                None if has_handles && app.mark().is_none() => app.handles(),
                None => Vec::new(),
            },
            caret: cx.app.caret(),
            accent: [accent.r(), accent.g(), accent.b()],
            is_still: !moving && cx.app.holds.is_none(),
            is_cutting,
            is_turning: matches!(cx.app.holds, Some(Dial::Lean | Dial::Tilt(_))),
            counts: cx.app.tool == Tool::Light,
            masks: cx.app.chosen.filter(|_| cx.app.on_mask),
            brush: match self.pointer {
                Some(at) if cx.app.tool.paints() => Some((seen.place(at), cx.app.brush_wide())),
                _ => None,
            },
            trail: cx.app.trail(),
            ahead: cx.app.ahead(),
        };
        if self.picture.is_none() {
            let (picture, frames) = cx.ui.video(room, Format::Bgra);
            let sender = cx.ui.sender();
            let tell = Box::new(move |lights| sender.post(Msg::Lights(Box::new(lights))));
            let painter = Painter::start(frames, base, cx.app.fonts.clone(), tell);
            self.picture = Some((picture, painter));
            self.shown = None;
        }
        if self.shown.as_ref() != Some(&shown)
            && let Some((_, painter)) = &self.picture
        {
            painter.show(shown.clone());
            self.shown = Some(shown);
        }
    }

    fn pointer_shape(&self, cx: &Look<'_, Shots>, _at: Point) -> Option<PointerShape> {
        let pointer = self.pointer?;
        match cx.app.under(pointer) {
            Under::Mark | Under::Cut(Edge::Corner(_) | Edge::Inside) => Some(PointerShape::Hand),
            Under::Cut(Edge::Left | Edge::Right) => Some(PointerShape::ResizeAcross),
            Under::Cut(Edge::Top | Edge::Foot) => Some(PointerShape::ResizeDown),
            Under::Nothing | Under::Brush => {
                (cx.app.tool == Tool::Text).then_some(PointerShape::Text)
            }
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Shots, ()>, event: &MouseEvent) -> bool {
        let at = self.place(cx, event);
        let held = Held { shift: event.shift, ctrl: event.ctrl };
        self.pointer = Some(at);
        match event.kind {
            MouseKind::Press if event.button == 0 => cx.app.press(at, held),
            MouseKind::Press if event.button == 2 && cx.app.has_menu(at) => {
                let place = Point::new(event.x, event.y);
                let of = if cx.app.history.now.pick.is_some() { Of::Pick } else { Of::Layer };
                menus::open(&mut cx.ui, cx.app, of, place);
            }
            // the wheel's button and the right one move the picture
            MouseKind::Press if event.button <= 2 => cx.app.take_picture(at),
            MouseKind::Motion => {
                cx.app.point(at);
                cx.app.moved(at, held);
            }
            MouseKind::Release => cx.app.let_go(&mut cx.ui),
            MouseKind::WheelUp => cx.app.nearer(NOTCH, at),
            MouseKind::WheelDown => cx.app.nearer(1.0 / NOTCH, at),
            _ => return false,
        }
        cx.app.repaint(&mut cx.ui);
        true
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Shots, ()>, _to: WidgetId) {
        self.pointer = None;
        cx.app.wand_points(None);
        cx.ui.repaint();
    }

    fn drag_over(
        &mut self,
        _cx: &mut Cx<'_, Shots, ()>,
        drag: &mut Drag,
        _at: Point,
    ) -> DropEffect {
        if drag.has_files() { DropEffect::Copy } else { DropEffect::None }
    }

    fn dropped(&mut self, cx: &mut Cx<'_, Shots, ()>, drag: &Drag, _at: Point, _as: DropEffect) {
        for path in drag.files() {
            cx.app.place_file(&mut cx.ui, path);
        }
    }

    fn paste(&mut self, cx: &mut Cx<'_, Shots, ()>, text: &str) -> bool {
        cx.app.write(text);
        cx.app.typing.is_some()
    }

    fn paint(&mut self, cx: &Look<'_, Shots>, canvas: &mut Canvas<'_>) {
        let theme = cx.theme();
        canvas.fill(theme.panel_bg);
        let all = Rect::new(0, 0, canvas.width(), canvas.height());
        if let Err(why) = &cx.app.base {
            let ink = TextStyle { fg: theme.dim, bg: theme.panel_bg, bold: false };
            let wide = qxtui::render::width::of_text(why);
            canvas.text((all.w - wide).max(0) / 2, all.h / 2, why, ink);
        } else if let Some((picture, _)) = &self.picture {
            canvas.picture(all, picture.id(), all, theme.panel_bg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_gets_to_where_it_is_to_be() {
        let room = [800.0, 600.0];
        let to = View { scale: 2.0, at: [100.0, 50.0] };
        let mut seen = View { scale: 0.5, at: [-40.0, 0.0] };
        let mut steps = 0;
        while glide(&mut seen, to, room, 0.15) {
            steps += 1;
            assert!((0.5..=2.0).contains(&seen.scale) && steps < 200);
        }
        assert!(seen == to && steps > 5);
    }
}
