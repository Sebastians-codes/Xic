//! The copies, the newest at the top: text by how it begins, pictures as pictures.
//!
//! Rows make way for a new one and close up after one that goes. Those that are found are where they
//! belong at once: nobody follows a whole list with the eye. From the chosen one a line leads to what
//! is shown of it beside the list.

use std::collections::HashMap;

use desk::Beat;
use desk::glide::{Light, between, go, part, quick};
use desk::sketch::{LIES, Shelf, Sketch, cut};
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect};

use super::find::{MARGIN, NAMES, SIGN};
use super::foot::Act;
use super::{Copies, Line, PICTURE, look, sign};
use crate::item::{Family, Item, Sort};
use crate::shelf::places;
use crate::words::ago;

/// The columns the time of a copy has.
const AGE: i32 = 7;
/// Those the line leads up in, between the list and what is beside it.
const LANE: i32 = 3;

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
    /// The copies there are, their rows in all, and those there is room for.
    many: i32,
    all: i32,
    room: i32,
    pointer: Option<Point>,
    /// The light on the chosen one and that under the pointer, at their feet, and how high they are.
    beam: Light,
    breath: Light,
    high: [f32; 2],
    beat: Beat,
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

    /// How many copies make a page.
    pub fn page(&self) -> isize {
        ((self.room - 1) * self.many / self.all.max(1)).max(1) as isize
    }

    /// Goes on towards what is to be seen. Answers whether it is not there yet.
    fn glide(&mut self, app: &Copies, seconds: f32) -> bool {
        let (quick, slow) = (quick(seconds), part(seconds));
        let another = std::mem::take(&mut self.another);
        let mut moving = false;
        let mut before = std::mem::take(&mut self.places);
        let fresh = before.is_empty();
        // at the foot of the row each light is on
        let mut feet = [None; 2];
        let hover = self.pointer.map(|pointer| pointer.y + self.top);
        let lines = app.lines();
        (self.many, self.all) = (lines.len() as i32, lines.last().map_or(0, Line::foot));
        for line in &lines {
            let (id, to, rows) = (line.item.copy.id, line.at as f32, line.rows as f32);
            let there = if fresh { 1.0 } else { 0.0 };
            let mut place = before.remove(&id).unwrap_or(Place { at: to, there });
            if another {
                place.at = to;
            }
            moving |= go(&mut place.at, to, slow.max(quick * 0.7), 0.02);
            moving |= go(&mut place.there, 1.0, slow, 0.01);
            self.places.insert(id, place);
            let is_hover = hover.is_some_and(|y| (line.at..line.foot()).contains(&y));
            for (foot, on) in feet.iter_mut().zip([app.chosen == Some(id), is_hover]) {
                if on {
                    *foot = Some((place.at + rows, rows));
                }
            }
        }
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
        let chosen = lines.iter().find(|line| app.chosen == Some(line.item.copy.id));
        if std::mem::take(&mut self.follows)
            && let Some(line) = chosen
        {
            // with what stands above it, where there is room for that
            let head = line.top();
            self.top = self.top.clamp((line.foot() - self.room).min(head), head);
        }
        self.top = self.top.clamp(0, (self.all - self.room).max(0));
        if another {
            self.scroll = self.top as f32;
        }
        moving | go(&mut self.scroll, self.top as f32, quick, 0.01)
    }

    fn item_at<'a>(&self, app: &'a Copies, y: i32) -> Option<&'a Item> {
        let y = y + self.top;
        let on = |line: &Line<'_>| (line.at..line.foot()).contains(&y);
        app.lines().into_iter().find(on).map(|line| line.item)
    }

    /// The light a row stands in: the accent at the chosen one, a breath where the pointer is.
    fn shine(&mut self, app: &Copies, canvas: &Canvas<'_>) {
        let (units, theme, w) = (canvas.units(), canvas.theme(), canvas.width());
        let end = if app.beside { w - LANE } else { w - MARGIN };
        let across = [MARGIN, end].map(|x| units.of(x, 0)[0]);
        let lights = [(self.breath, theme.text, 0.3, 1), (self.beam, theme.accent, 1.0, 0)];
        for (light, color, bright, nth) in lights {
            let foot = light.at - self.scroll;
            let bright = bright * light.bright * foot.clamp(0.0, 1.0);
            if bright <= 0.0 {
                continue;
            }
            let high = (self.high[nth] - 0.14).min(1.9) * units.row;
            let shelf = Shelf { across, foot: (foot - LIES) * units.row, high };
            if nth == 0 && app.beside {
                self.marks.light(shelf, color, bright);
                let edge = [w as f32 * 2.0, (1.0 - LIES) * units.row];
                self.marks.lead(shelf, (edge, LANE), color, bright);
            } else {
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
        let since = self.beat.since(cx);
        self.room = cx.ui.rect().h;
        let moving = self.glide(cx.app, since);
        self.beat.goes_on(cx, moving);
        // pictures that come into sight
        let seen = self.top..self.top + self.room;
        let lines = cx.app.lines().into_iter();
        let wanted: Vec<u64> = lines
            .filter(|line| line.foot() > seen.start && line.at < seen.end)
            .filter(|line| line.item.sort == Sort::Picture)
            .map(|line| line.item.copy.id)
            .collect();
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
        let lines = app.lines();
        if lines.is_empty() {
            let ink = TextStyle { fg: theme.dim, bg: theme.panel_bg, bold: false };
            let wide = w - NAMES - LANE;
            let why = match app.only {
                Some(_) => "Nothing of this kind has that in it",
                None => "Nothing you copied has that in it",
            };
            canvas.wrapped(NAMES, 0, wide, why, ink, 3);
            return;
        }
        let seen = |line: &Line<'_>| {
            let place = self.places.get(&line.item.copy.id).copied().unwrap_or_default();
            let y = place.at - self.scroll;
            let y = if glides { y } else { y.round() };
            let above = (line.at - line.top()) as f32;
            (y > -(line.rows as f32) && y - above < h as f32)
                .then_some(Seen { y, there: place.there })
        };
        let lines: Vec<_> =
            lines.into_iter().filter_map(|line| seen(&line).map(|at| (line, at))).collect();

        self.marks.begin(canvas);
        if glides {
            self.shine(app, canvas);
        } else {
            for (line, seen) in &lines {
                let rows = seen.y as i32..seen.y as i32 + line.rows;
                let hover = self.pointer.is_some_and(|p| rows.contains(&p.y));
                let chosen = app.chosen == Some(line.item.copy.id);
                if chosen || hover {
                    let ground = theme.overlay_ground();
                    let bg = if chosen { ground.lifted(14) } else { ground };
                    canvas.fill_rect(Rect::new(0, rows.start, w - 1, line.rows), bg);
                }
            }
        }
        for (line, seen) in lines.iter().filter(|_| glides) {
            if let Sort::Color(color) = line.item.sort {
                let middle = [(MARGIN * 2 + SIGN) as f32, (seen.y + 0.5) * units.row];
                self.marks.disc(middle, units.row * 0.27, color, seen.there);
            }
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        canvas.drawing(Rect::new(0, 0, w, h), self.marks.drawn(), still, theme.panel_bg);
        for (line, seen) in lines {
            self.paint_line(app, canvas, line, seen);
        }
    }
}

/// Where a row is seen now, and how much of it is there.
#[derive(Clone, Copy)]
struct Seen {
    y: f32,
    there: f32,
}

impl ListView {
    fn paint_line(
        &self,
        app: &Copies,
        canvas: &mut Canvas<'_>,
        line: Line<'_>,
        Seen { y, there }: Seen,
    ) {
        let (theme, w, h) = (canvas.theme(), canvas.width(), canvas.height());
        let (item, rows, glides) = (line.item, line.rows as f32, canvas.has_shapes());
        let ground = theme.overlay_ground();
        let chosen = app.chosen == Some(item.copy.id);
        let lit = |light: Light| if glides { light.on(y + self.scroll + rows) } else { 0.0 };
        let on = if glides { lit(self.beam) } else { f32::from(chosen) };
        let bg = match glides {
            true => theme.panel_bg,
            false => canvas.cell(0, y as i32).map_or(theme.panel_bg, |cell| cell.bg),
        };
        // it goes out at the edges of the list, and a new one comes up
        let clear = |y: f32| {
            let edge = between(y + 1.0, 0.0, 0.8) * between(h as f32 - y, 0.0, 0.8);
            there * if glides { edge } else { 1.0 }
        };
        let ink =
            |fg: Color, y: f32| TextStyle { fg: fg.faded(ground, 1.0 - clear(y)), bg, bold: false };
        let faint = theme.dim.mix(ground, 0.3);
        if let Some(heading) = line.heading {
            put(
                canvas,
                NAMES,
                y - 1.0,
                heading,
                TextStyle { bg: theme.panel_bg, ..ink(faint, y - 1.0) },
            );
        }

        let awake = lit(self.breath).max(0.85);
        let fg = theme.dim.mix(theme.text, awake).mix(theme.accent, on);
        let low = theme.dim.mix(ground, 0.12).mix(theme.accent, on * 0.45);
        let found = |y: f32| TextStyle { bold: true, ..ink(theme.accent, y) };
        let end = if app.beside { w - LANE } else { w - MARGIN };
        let age = ago(app.age(item));
        let is_now = app.shelf.now == Some(item.copy.id);
        let age_ink = ink(
            if is_now { theme.accent } else { faint.mix(theme.dim, lit(self.breath).max(on)) },
            y,
        );

        put(canvas, end - width::of_text(&age), y, &age, age_ink);
        let family = item.sort.family();
        let color = match item.sort {
            Sort::Color(color) => color,
            // that of a plain text only says where the next one begins
            Sort::Text => faint,
            _ => theme.dim.mix(look::colour(family, theme), 0.85),
        };
        // a colour is drawn as round as it gets
        if family != Family::Color || !glides {
            let at = Rect::new(MARGIN, y.round() as i32, SIGN, 1);
            sign(canvas, at, look::mark(family), ink(color, y));
        }
        let mut x = NAMES;
        let mut more_at = [end - width::of_text(&item.more), 1];
        if item.sort == Sort::Picture && line.rows == PICTURE.h {
            let area = Rect::new(x, y.round() as i32, PICTURE.w, PICTURE.h);
            if let Some(Some(picture)) = app.small.get(&item.copy.id) {
                canvas.picture(area, picture.id(), Rect::new(0, 0, w, h), bg);
            }
            x = area.right() + 2;
            more_at = [x, 2];
        }
        let both = [ink(fg, y), found(y)];
        put_found(canvas, (x, y), &cut(&item.line, end - AGE - x), app.shelf.words(), both);
        if line.rows > 1 {
            let [more_x, down] = more_at;
            let at = y + down as f32;
            put(canvas, more_x, at, &item.more, ink(faint, at));
            let y = y + 1.0;
            let wide = if down > 1 || item.more.is_empty() { end - x } else { more_x - 2 - x };
            let both = [ink(low, y), found(y)];
            put_found(canvas, (x, y), &cut(&item.under, wide), app.shelf.words(), both);
        }
    }
}
