//! The copies, the newest at the top: text in a line, pictures as pictures.
//!
//! Rows make way for a new one and close up after one that goes. Those that are found are where they
//! belong at once: nobody follows a whole list with the eye.

use std::collections::HashMap;
use std::time::Duration;

use desk::glide::{Light, between, go, part, quick};
use desk::shade;
use desk::sketch::{Shelf, Sketch, cut};
use qxtui::anim::{AnimId, Repeat, Transition};
use qxtui::core::canvas::{Canvas, Sign};
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect};

use super::find::{MARGIN, NAMES, SIGN};
use super::foot::Act;
use super::{Copies, PICTURE, sign};
use crate::item::{Item, Sort};
use crate::shelf::places;
use crate::words::ago;

/// The columns the time of a copy has.
const AGE: i32 = 7;
const BEAT: u32 = 1;

/// How a row is seen: on its way to what it is.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    /// In rows of cells from the first.
    at: f32,
    /// How much of a new one is there, 0 to 1.
    there: f32,
}

#[derive(Default)]
pub struct ListView {
    marks: Sketch,
    places: HashMap<u64, Place>,
    /// The first row of cells that is shown, and how far that is scrolled to.
    top: i32,
    scroll: f32,
    /// The rows there are in all, and those there is room for.
    all: i32,
    room: i32,
    pointer: Option<Point>,
    /// The light on the chosen one and that under the pointer, at their feet, and how high they are.
    beam: Light,
    breath: Light,
    high: [f32; 2],
    last: Duration,
    /// Frames follow each other while something moves.
    beat: Option<AnimId>,
    /// The chosen one is to be in sight.
    follows: bool,
    /// It is another list now: nothing glides to where it is.
    another: bool,
}

impl Styled for ListView {}

impl ListView {
    /// Has the chosen one in sight.
    pub fn follow(&mut self) {
        self.follows = true;
    }

    pub fn is_another(&mut self) {
        (self.another, self.follows) = (true, true);
    }

    /// How many lines make a page.
    pub fn page(&self) -> isize {
        (self.room - 1).max(1) as isize
    }

    /// Goes on towards what is to be seen. Answers whether it is not there yet.
    fn glide(&mut self, app: &Copies, seconds: f32) -> bool {
        let (quick, slow) = (quick(seconds), part(seconds));
        let another = std::mem::take(&mut self.another);
        let mut moving = false;
        let mut before = std::mem::take(&mut self.places);
        let fresh = before.is_empty();
        let mut at = 0;
        // at the foot of the row each light is on
        let mut feet = [None; 2];
        let hover = self.pointer.map(|pointer| pointer.y + self.top);
        for (item, rows) in app.rows() {
            let id = item.copy.id;
            let to = at as f32;
            let there = if fresh { 1.0 } else { 0.0 };
            let mut place = before.remove(&id).unwrap_or(Place { at: to, there });
            if another {
                place.at = to;
            }
            moving |= go(&mut place.at, to, slow.max(quick * 0.7), 0.02);
            moving |= go(&mut place.there, 1.0, slow, 0.01);
            self.places.insert(id, place);
            let is_hover = hover.is_some_and(|y| (at..at + rows).contains(&y));
            for (foot, on) in feet.iter_mut().zip([app.chosen == Some(id), is_hover]) {
                if on {
                    *foot = Some((place.at + rows as f32, rows as f32));
                }
            }
            at += rows;
        }
        self.all = at;
        if feet[0] == feet[1] {
            feet[1] = None;
        }
        for (nth, light) in [&mut self.beam, &mut self.breath].into_iter().enumerate() {
            let foot = feet[nth];
            if light.bright < 0.02
                && let Some((_, high)) = foot
            {
                self.high[nth] = high;
            }
            moving |= light.follow(foot.map(|(at, _)| at), seconds);
            moving |= go(&mut self.high[nth], foot.map_or(1.0, |(_, high)| high), quick, 0.02);
        }
        if std::mem::take(&mut self.follows)
            && let Some((foot, high)) = feet[0]
        {
            let (foot, head) = (foot.round() as i32, (foot - high).round() as i32);
            self.top = self.top.clamp((foot - self.room).min(head), head);
        }
        self.top = self.top.clamp(0, (self.all - self.room).max(0));
        if another {
            self.scroll = self.top as f32;
        }
        moving | go(&mut self.scroll, self.top as f32, quick, 0.01)
    }

    fn item_at<'a>(&self, app: &'a Copies, y: i32) -> Option<&'a Item> {
        let y = y + self.top;
        let mut foot = 0;
        app.rows().into_iter().find_map(|(item, rows)| {
            foot += rows;
            (y < foot).then_some(item)
        })
    }

    /// The light a row stands in: the accent at the chosen one, a breath where the pointer is.
    fn shine(&mut self, canvas: &Canvas<'_>) {
        let (units, theme) = (canvas.units(), canvas.theme());
        let across = [MARGIN, canvas.width() - MARGIN].map(|x| units.of(x, 0)[0]);
        let lights = [(self.breath, theme.text, 0.3, 1), (self.beam, theme.accent, 1.0, 0)];
        for (light, color, bright, nth) in lights {
            let foot = light.at - self.scroll;
            let bright = bright * light.bright * foot.clamp(0.0, 1.0);
            if bright > 0.0 {
                let high = (self.high[nth] - 0.14).min(1.9) * units.row;
                let shelf = Shelf { across, foot: (foot - 0.06) * units.row, high };
                self.marks.shelf(shelf, color, bright);
            }
        }
    }
}

/// A text at a row that may be on its way between two.
fn put(canvas: &mut Canvas<'_>, x: i32, y: f32, text: &str, style: TextStyle) {
    if (y - y.round()).abs() < 0.02 {
        canvas.text(x, y.round() as i32, text, style);
    } else {
        canvas.free_text([x as f32, y], text, style, Anchor::Start);
    }
}

/// A line in which the words that are looked for stand out.
fn put_found(
    canvas: &mut Canvas<'_>,
    (mut x, y): (i32, f32),
    line: &str,
    words: &[String],
    [plain, found]: [TextStyle; 2],
) -> i32 {
    let mut at = 0;
    let marked = places(line, words);
    for (part, style) in marked
        .iter()
        .flat_map(|place| {
            let before = at..place.start;
            at = place.end;
            [(before, plain), (place.clone(), found)]
        })
        .chain([(marked.last().map_or(0, |last| last.end)..line.len(), plain)])
        .collect::<Vec<_>>()
    {
        put(canvas, x, y, &line[part.clone()], style);
        x += width::of_text(&line[part]);
    }
    x
}

impl Widget<Copies> for ListView {
    type Event = Act;

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Copies, Act>) {
        let now = cx.ui.clock_mut().now();
        // what begins to move only now has not moved since it last did
        let since = if self.beat.is_some() { now.saturating_sub(self.last) } else { FRAME };
        self.last = now;
        self.room = cx.ui.rect().h;
        let moving = self.glide(cx.app, since.as_secs_f32().min(0.1));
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
        // pictures that come into sight
        let mut foot = 0;
        let mut wanted = Vec::new();
        for (item, rows) in cx.app.rows() {
            foot += rows;
            let seen = foot > self.top && foot - rows < self.top + self.room;
            let id = item.copy.id;
            if seen && item.sort == Sort::Picture {
                wanted.push(id);
            }
        }
        wanted.into_iter().for_each(|id| cx.app.want_small(id));
    }

    fn pointer_shape(&self, cx: &View<'_, Copies>, at: Point) -> Option<PointerShape> {
        self.item_at(cx.app, at.y - cx.rect().y).map(|_| PointerShape::Hand)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Copies, Act>, event: &MouseEvent) -> bool {
        match event.kind {
            MouseKind::WheelUp => self.top -= 3,
            MouseKind::WheelDown => self.top += 3,
            MouseKind::Motion => {
                let at = Point::new(event.x - cx.ui.rect().x, event.y - cx.ui.rect().y);
                if self.pointer.replace(at) != Some(at) {
                    cx.ui.repaint();
                }
                return false;
            }
            _ => return false,
        }
        true
    }

    fn scrollable(&self, _cx: &View<'_, Copies>) -> bool {
        self.all > self.room
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Copies, Act>, _to: WidgetId) {
        self.pointer = None;
        cx.ui.repaint();
    }

    fn click_element(&self, cx: &View<'_, Copies>, at: Point) -> u64 {
        self.item_at(cx.app, at.y).map_or(0, |item| item.copy.id)
    }

    fn click(&mut self, cx: &mut Cx<'_, Copies, Act>, at: Point) {
        if let Some(id) = self.item_at(cx.app, at.y).map(|item| item.copy.id) {
            cx.app.choose(&mut cx.ui, id);
            self.follow();
        }
    }

    fn double_click(&mut self, cx: &mut Cx<'_, Copies, Act>, at: Point) {
        if self.item_at(cx.app, at.y).is_some() {
            cx.ui.emit(Act::Take);
        }
    }

    fn animate(&mut self, _cx: &mut Cx<'_, Copies, Act>, _key: u32, _value: f32) {}

    fn paint(&mut self, cx: &View<'_, Copies>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h, units) = (canvas.width(), canvas.height(), canvas.units());
        let glides = canvas.has_shapes();
        if !glides {
            // rows of cells can only stand in rows
            self.scroll = self.top as f32;
        }
        let rows = app.rows();
        if rows.is_empty() {
            let ink = TextStyle { fg: theme.dim, bg: theme.panel_bg, bold: false };
            canvas.wrapped(NAMES, 1, w - NAMES - 1, "Nothing you copied has that in it", ink, 3);
            return;
        }
        let seen = |id: u64, rows: i32| {
            let place = self.places.get(&id).copied().unwrap_or_default();
            let y = place.at - self.scroll;
            (y > -(rows as f32) && y < h as f32)
                .then_some((if glides { y } else { y.round() }, place))
        };
        let lines: Vec<_> = rows
            .iter()
            .filter_map(|(item, rows)| seen(item.copy.id, *rows).map(|at| (*item, *rows, at)))
            .collect();

        self.marks.begin(canvas);
        if glides {
            self.shine(canvas);
        } else {
            for (item, rows, (y, _)) in &lines {
                let hover =
                    self.pointer.is_some_and(|p| (*y as i32..*y as i32 + rows).contains(&p.y));
                let chosen = app.chosen == Some(item.copy.id);
                if chosen || hover {
                    let ground = theme.overlay_ground();
                    let bg = if chosen { ground.lifted(14) } else { ground };
                    canvas.fill_rect(Rect::new(0, *y as i32, w, *rows), bg);
                }
            }
        }
        for (item, _, (y, place)) in &lines {
            if let Sort::Color(color) = item.sort {
                let middle = [(MARGIN * 2 + SIGN) as f32, (y + 0.5) * units.row];
                self.marks.disc(middle, units.row * 0.27, color, place.there);
            }
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        canvas.drawing(Rect::new(0, 0, w, h), self.marks.drawn(), still, theme.panel_bg);

        let ground = theme.overlay_ground();
        for (item, rows, (y, place)) in lines {
            let chosen = app.chosen == Some(item.copy.id);
            let lit = |light: Light| if glides { light.on(place.at + rows as f32) } else { 0.0 };
            let on = if glides { lit(self.beam) } else { f32::from(chosen) };
            let bg = match glides {
                true => theme.panel_bg,
                false => canvas.cell(0, y as i32).map_or(theme.panel_bg, |cell| cell.bg),
            };
            // it goes out at the edges of the list, and a new one comes up
            let edge = if glides {
                between(y + rows as f32, 0.0, 0.8) * between(h as f32 - y, 0.0, 0.8)
            } else {
                1.0
            };
            let clear = place.there * edge;
            let ink = |fg: Color| TextStyle { fg: fg.faded(ground, 1.0 - clear), bg, bold: false };
            let awake = lit(self.breath).max(0.72);
            let fg = theme.dim.mix(theme.text, awake).mix(theme.accent, on);
            let found = TextStyle { bold: true, ..ink(theme.accent) };

            let is_now = app.shelf.now == Some(item.copy.id);
            let age = ago(app.age(item));
            let middle = y + (rows - 1) as f32 / 2.0;
            let middle = if glides { middle } else { middle.floor() };
            let age_ink = ink(if is_now { theme.accent } else { theme.dim });
            put(canvas, w - MARGIN - width::of_text(&age), middle, &age, age_ink);

            let end = w - MARGIN - AGE;
            if item.sort == Sort::Picture && rows > 1 {
                let area = Rect::new(NAMES, y.round() as i32, PICTURE.w, PICTURE.h);
                if let Some(Some(picture)) = app.small.get(&item.copy.id) {
                    canvas.picture(area, picture.id(), Rect::new(0, 0, w, h), bg);
                }
                let x = area.right() + 2;
                let up = if glides { 0.5 } else { 0.0 };
                let both = [ink(fg), found];
                put_found(canvas, (x, y + up), &cut(&item.line, end - x), &app.words, both);
                put(canvas, x, y + up + 1.0, &cut(&item.more, end - x), ink(theme.dim));
                continue;
            }
            let kind = match item.sort {
                Sort::Link => Some((Sign::ArrowUpRight, "↗", shade::mark(theme))),
                Sort::Files => Some((Sign::File, "▯", shade::mark(theme))),
                Sort::Picture => Some((Sign::Picture, "▨", shade::level(theme))),
                Sort::Text | Sort::Color(_) => None,
            };
            if let Some((of, letter, color)) = kind {
                let at = Rect::new(MARGIN, y.round() as i32, SIGN, 1);
                sign(canvas, at, (of, letter), ink(theme.dim.mix(color, 0.8)));
            }
            let more = match item.more.is_empty() {
                true => 0,
                false => width::of_text(&item.more) + 2,
            };
            // what there is beside it goes first where there is no room for both
            let more = if end - NAMES - more < 12 { 0 } else { more };
            let line = cut(&item.line, end - NAMES - more);
            let x = put_found(canvas, (NAMES, y), &line, &app.words, [ink(fg), found]);
            if more > 0 {
                put(canvas, x + 2, y, &item.more, ink(theme.dim.mix(ground, 0.25)));
            }
        }
    }
}

/// How long something that begins to move has moved when it is first seen.
const FRAME: Duration = Duration::from_millis(8);
