//! The picture with what is drawn on it, as large as there is room for it.

use std::sync::Arc;
use std::time::Duration;

use desk::glide::{go, part, quick};
use qxtui::anim::{AnimId, Repeat, Transition};
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Picture, Styled, View as Look, Widget};
use qxtui::render::TextStyle;
use qxtui::terminal::pictures::Format;
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Point, Rect, Size};

use super::hand::{Edge, Held, Under};
use super::{Shots, Tool, pixels};
use crate::history::Doc;
use crate::marks::What;
use crate::painter::{Painter, Shown};
use crate::view::{At, View};

const BEAT: u32 = 1;
/// How long a frame may have been, where nothing moved before it.
const FRAME: f32 = 1.0 / 120.0;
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
    last: Duration,
    beat: Option<AnimId>,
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
        if cx.app.has_room(sides) {
            // it is another window: nothing glides to where it is
            self.view = None;
        }
        let now = cx.ui.clock_mut().now();
        let since = match self.beat {
            Some(_) => now.saturating_sub(self.last).as_secs_f32().min(0.1),
            None => FRAME,
        };
        self.last = now;
        let goal = cx.app.view;
        let seen = self.view.get_or_insert(goal);
        // in the hand it goes along at once
        let quick = if cx.app.has_hand() { 1.0 } else { quick(since) };
        let mut moving = glide(seen, goal, sides, quick);
        let is_cutting = cx.app.tool == Tool::Cut;
        moving |= go(&mut self.frame, if is_cutting { 1.0 } else { 0.0 }, part(since * 2.0), 0.01);
        match (moving, self.beat) {
            (true, None) => {
                let endless = Transition {
                    duration: Duration::from_secs(1),
                    repeat: Repeat::Loop,
                    ..Transition::default()
                };
                self.beat = Some(cx.ui.animate(BEAT, 0.0, 1.0, endless));
            }
            (false, Some(beat)) => {
                cx.ui.cancel(beat);
                self.beat = None;
            }
            _ => {}
        }
        if *self.doc != cx.app.history.now {
            self.doc = Arc::new(cx.app.history.now.clone());
        }
        let chosen = cx.app.chosen.and_then(|nth| self.doc.marks.get(nth));
        let accent = cx.ui.theme().accent.to_rgb();
        let shown = Shown {
            doc: Arc::clone(&self.doc),
            view: *seen,
            room,
            around: self.frame * AROUND,
            frame: self.frame,
            places: match chosen {
                // a text has no corners, but one sees which it is
                Some(mark) if matches!(mark.what, What::Text { .. }) && cx.app.typing.is_none() => {
                    crate::marks::corners(mark.area()).to_vec()
                }
                Some(mark) => mark.places(),
                None => Vec::new(),
            },
            caret: cx.app.caret(),
            accent: [accent.r(), accent.g(), accent.b()],
            is_still: !moving,
        };
        if self.picture.is_none() {
            let (picture, frames) = cx.ui.video(room, Format::Bgra);
            let painter = Painter::start(frames, base, cx.app.fonts.clone());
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
            Under::Nothing => (cx.app.tool == Tool::Text).then_some(PointerShape::Text),
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Shots, ()>, event: &MouseEvent) -> bool {
        let at = self.place(cx, event);
        let held = Held { shift: event.shift, ctrl: event.ctrl };
        self.pointer = Some(at);
        match event.kind {
            MouseKind::Press if event.button == 0 => cx.app.press(at, held),
            // the wheel's button and the right one move the picture
            MouseKind::Press if event.button <= 2 => cx.app.take_picture(at),
            MouseKind::Motion => cx.app.moved(at, held),
            MouseKind::Release => cx.app.let_go(),
            MouseKind::WheelUp => cx.app.nearer(NOTCH, at),
            MouseKind::WheelDown => cx.app.nearer(1.0 / NOTCH, at),
            _ => return false,
        }
        cx.app.repaint(&mut cx.ui);
        true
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
