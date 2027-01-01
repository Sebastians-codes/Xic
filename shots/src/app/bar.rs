//! What one draws with: the tools by their names, the colours, and how wide a line is. What is taken
//! stands in light, which goes along to what is taken next.

use std::time::Duration;

use desk::glide::{go, quick};
use desk::sketch::{Shelf, Sketch};
use qxtui::anim::{AnimId, Repeat, Transition};
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect};

use super::{Act, COLORS, Shots, Tool, WIDES};

const MARGIN: i32 = 2;
const BEAT: u32 = 1;
const FRAME: Duration = Duration::from_millis(8);

#[derive(Default)]
pub struct BarView {
    marks: Sketch,
    /// From which column to which each thing stands.
    laid: Vec<([i32; 2], Act)>,
    pointer: Option<i32>,
    /// Where the light under the tool is, in columns, and that under the colour.
    light: Option<[f32; 2]>,
    drop: Option<f32>,
    last: Duration,
    beat: Option<AnimId>,
}

impl Styled for BarView {}

/// Where everything stands in so many columns; what there is no room for is left out.
fn lay(w: i32) -> Vec<([i32; 2], Act)> {
    let names: i32 = Tool::ALL.iter().map(|(_, name, _)| width::of_text(name)).sum();
    let gaps = Tool::ALL.len() as i32 - 1;
    // colours and widths have two columns each, and a gap before them
    let (colors, wides) = (COLORS.len() as i32 * 2, WIDES.len() as i32 * 2);
    let rest = w - 2 * MARGIN - names;
    let gap = ((rest - colors - wides - 7) / gaps).clamp(1, 3);
    let mut out = Vec::new();
    let mut x = MARGIN;
    for (tool, name, _) in Tool::ALL {
        let wide = width::of_text(name);
        out.push(([x, x + wide], Act::Take(tool)));
        x += wide + gap;
    }
    let end = w - MARGIN;
    let first = end - wides;
    let inks = first - 3 - colors;
    if inks > x {
        for nth in 0..COLORS.len() as i32 {
            out.push(([inks + nth * 2, inks + nth * 2 + 2], Act::Color(nth as usize)));
        }
    }
    if inks > x || end - wides > x {
        for nth in 0..WIDES.len() as i32 {
            out.push(([first + nth * 2, first + nth * 2 + 2], Act::Wide(nth as usize)));
        }
    }
    out
}

impl BarView {
    fn at(&self, x: i32) -> Option<Act> {
        self.laid.iter().find(|([from, to], _)| (*from..*to).contains(&x)).map(|(_, act)| *act)
    }

    fn place(&self, of: Act) -> Option<[i32; 2]> {
        self.laid.iter().find(|(_, act)| *act == of).map(|(place, _)| *place)
    }
}

impl Widget<Shots> for BarView {
    type Event = Act;

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Shots, Act>) {
        self.laid = lay(cx.ui.rect().w);
        let now = cx.ui.clock_mut().now();
        let since = if self.beat.is_some() { now.saturating_sub(self.last) } else { FRAME };
        self.last = now;
        let quick = quick(since.as_secs_f32().min(0.1) * 0.8);
        let mut moving = false;
        if let Some(to) = self.place(Act::Take(cx.app.tool)) {
            let to = to.map(|x| x as f32);
            let light = self.light.get_or_insert(to);
            for (at, to) in light.iter_mut().zip(to) {
                moving |= go(at, to, quick, 0.03);
            }
        }
        if let Some([to, _]) = self.place(Act::Color(cx.app.color)) {
            moving |= go(self.drop.get_or_insert(to as f32), to as f32, quick, 0.03);
        }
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
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Shots, Act>, event: &MouseEvent) -> bool {
        if event.kind != MouseKind::Motion {
            return false;
        }
        let rect = cx.ui.rect();
        self.pointer = (event.y == rect.y).then_some(event.x - rect.x);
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
        let units = canvas.units();
        self.marks.begin(canvas);
        if !self.marks.dots() {
            let mut stand = |[from, to]: [f32; 2], color: Color, light: f32| {
                let across = [from, to].map(|x| x * units.of(1, 0)[0]);
                let shelf = Shelf { across, foot: units.row * 0.98, high: units.row * 0.8 };
                self.marks.shelf(shelf, color, light);
            };
            if let Some([from, to]) = self.light {
                // it runs out to the right: a little further than the name does
                stand([from - 0.6, to + 1.6], theme.accent, 1.0);
            }
            if let Some(at) = self.drop {
                let [r, g, b] = COLORS[app.color];
                stand([at - 0.3, at + 2.2], Color::rgb(r, g, b), 0.8);
            }
            let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
            let all = Rect::new(0, 0, canvas.width(), 1);
            canvas.drawing(all, self.marks.drawn(), still, theme.panel_bg);
        }
        let hover = self.pointer.and_then(|x| self.at(x));
        for &([x, _], act) in &self.laid {
            let is_hover = hover == Some(act);
            match act {
                Act::Take(tool) => {
                    let Some((_, name, key)) = Tool::ALL.iter().find(|(of, ..)| *of == tool) else {
                        continue;
                    };
                    let is_on = tool == app.tool;
                    let fg = if is_on || is_hover { theme.text } else { theme.dim };
                    canvas.text(x, 0, name, ink(fg));
                    // the letter that takes it
                    canvas.text(x + *key as i32, 0, &name[*key..=*key], ink(theme.accent));
                }
                Act::Color(nth) => {
                    let [r, g, b] = COLORS[nth];
                    let color = Color::rgb(r, g, b);
                    let is_on = nth == app.color;
                    // where no light can stand below it, a ring tells it
                    let sign = if is_on && self.marks.dots() { "◉" } else { "●" };
                    let seen = if is_on || is_hover { 1.0 } else { 0.72 };
                    canvas.text(x, 0, sign, ink(theme.overlay_ground().mix(color, seen)));
                }
                Act::Wide(nth) => {
                    let fg = match nth == app.wide {
                        true => theme.accent,
                        false if is_hover => theme.text,
                        false => theme.dim,
                    };
                    canvas.text(x, 0, ["·", "•", "●"][nth.min(2)], ink(fg));
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_lies_on_something_else_and_what_has_no_room_is_left_out() {
        for w in 1..140 {
            let laid = lay(w);
            assert!(laid.windows(2).all(|two| two[0].0[1] <= two[1].0[0]), "{w}: {laid:?}");
            assert!(laid.len() >= Tool::ALL.len());
        }
        assert_eq!(lay(90).len(), Tool::ALL.len() + COLORS.len() + WIDES.len());
    }
}
