//! All that is beside the picture: the buttons above it, the tools, what there is to set, and the
//! layers. Each part of the window is one of these.

use std::collections::HashMap;

use desk::glide::{go, part, quick};
use desk::sketch::{LIES, Shelf, Sketch, cut, figures_wide, grain};
use desk::{Beat, shade};
use qxtui::core::canvas::{Canvas, Part, PartState};
use qxtui::core::theme::Theme;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect, Size};

use super::bend::FINE;
use super::dial::{Bristle, Dial};
use super::ink::{code, mixed};
use super::lay::{LAYER, Laid, Side, THUMB, Thing, is_bare, ratio, track};
use super::menus::Of;
use super::signs::{Draws, draws, folder, letter, sign};
use super::thumbs::is_shown;
use super::tools::{PICKS, TELLS, Tool};
use super::typing::USUAL;
use super::wheel::{self, Grip, Knobs, Wheel};
use super::{Act, COLORS, Shots, WIDES, pixels};
use crate::curve::{Curves, OF};
use crate::filter::FILTERS;
use crate::layers::{Kind, Layer, capital};
use crate::letters::STANDS;
use crate::marks::{Mark, What};
use crate::mix::{BLENDS, Blend};
use crate::painter::{Lights, STEPS};
use crate::save::{FORMATS, heavy};
use crate::shape::Turn;
use crate::stand::GROUNDS;
use crate::tune::{Knob, LOOKS};

/// How much of what there is to set is seen at once when it is another.
const AT_ONCE: f32 = 0.3;
/// How large a sign is, in rows: on a button of one row, and on one of two.
const SMALL: f32 = 0.56;
const LARGE: f32 = 0.92;
/// How wide the lines are that stand for the widths there are, in units.
const LINES: [f32; WIDES.len()] = [0.34, 0.66, 1.25];
const KNOB: f32 = 0.95;
/// How far one pulls a dial without a way from its least to its most, in units.
const FAR: f32 = 90.0;

/// How much there is of each light, as it is seen.
struct Much(Lights);

/// The corners of where the line is that one bends, in units: there is room around it for its places.
fn plot(area: Rect, row: f32) -> [[f32; 2]; 2] {
    let (x, y) = (area.x as f32 * 2.0, area.y as f32 * row);
    [[x + 0.9, y + 0.9], [x + area.w as f32 * 2.0 - 0.9, y + area.h as f32 * row - 0.9]]
}

/// What a line for all colours or for one of them is drawn in.
fn line_ink(nth: usize, theme: &Theme) -> Color {
    match nth {
        0 => theme.text,
        nth => color([[255, 92, 92], [92, 214, 128], [92, 148, 255]][nth - 1]),
    }
}

/// The line as well as letters can.
fn write_curve(app: &Shots, canvas: &mut Canvas<'_>, Rect { x, y, w, h }: Rect) {
    let theme = canvas.theme();
    let (curves, line) = (app.curves(), app.bend.line);
    let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
    let row = |up: f32| y + h - 1 - (up * (h - 1) as f32).round() as i32;
    for column in 0..w {
        let up = curves.at(line, column as f32 / (w - 1).max(1) as f32);
        canvas.text(x + column, row(up), "·", ink(line_ink(line, theme)));
    }
    for (nth, at) in curves.of[line].iter().enumerate() {
        let is_on = nth == app.place_of(&curves);
        let column = x + (at[0] * (w - 1) as f32).round() as i32;
        canvas.text(column, row(at[1]), "●", ink(if is_on { theme.accent } else { theme.text }));
    }
}

/// What is done by something on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said {
    Act(Act),
    Menu(Of, Point),
}

pub struct BoardView {
    side: Side,
    marks: Sketch,
    laid: Laid,
    pointer: Option<Thing>,
    /// What the button of the mouse went down on.
    pressed: Option<Thing>,
    /// The layer in the hand, on its way to another place among them.
    carries: bool,
    /// The one that was chosen last: it is to be seen as soon as it is another.
    chosen: Option<usize>,
    /// Where each dial is seen, on its way to where it is.
    slid: HashMap<Dial, f32>,
    /// Where one that is pulled by what it says was taken, and how far it was slid then.
    pulled: Option<(f32, i16)>,
    /// What the hand has of the wheel, and where its knobs are seen.
    grip: Option<Grip>,
    knobs: Knobs,
    lights: Much,
    /// What there is to set, and how much of that is seen.
    of: Option<Tool>,
    there: f32,
    /// How many units a pixel is wide, and the pixels of a cell.
    pixel: f32,
    cell: Size,
    beat: Beat,
}

impl Styled for BoardView {}

fn color([r, g, b]: [u8; 3]) -> Color {
    Color::rgb(r, g, b)
}

/// What a dial's way looks like at a place along it: like what comes of sliding it there.
fn way(app: &Shots, dial: Dial, at: f32, theme: &Theme) -> Color {
    let (low, high) = (theme.dim.mix(theme.overlay_ground(), 0.75), theme.text);
    let two = |from: [u8; 3], to: [u8; 3]| match at < 0.5 {
        true => color(from).mix(theme.dim, at * 2.0),
        false => theme.dim.mix(color(to), at * 2.0 - 1.0),
    };
    let rainbow = || color(mixed([(at * 359.0) as i16, 75, 58]));
    match dial {
        Dial::Tune(Knob::Exposure | Knob::Highlights | Knob::Shadows) => low.mix(high, at),
        Dial::Tune(Knob::Fade) => high.mix(theme.dim, at),
        Dial::Tune(Knob::Vignette) => theme.dim.mix(low, at),
        Dial::Tune(Knob::Warmth) => two([72, 148, 255], [255, 168, 56]),
        Dial::Tune(Knob::Tint) => two([64, 208, 120], [232, 92, 212]),
        Dial::Tune(Knob::Colour) => theme.dim.mix(rainbow(), at),
        Dial::Ink(nth) => {
            let mut of = app.mixes();
            // a hue is to be seen also where the colour that is chosen has none
            if nth == 0 {
                of = [0, of[1].max(70), of[2].clamp(40, 65)];
            }
            of[nth] = (at * f32::from(dial.range()[1])) as i16;
            color(mixed(of))
        }
        Dial::Set(..) if matches!(dial.name(), "dark" | "light") => rainbow(),
        Dial::Much | Dial::Brush(Bristle::Much) => low.mix(high, at),
        _ => theme.dim,
    }
}

/// How far one notch of the wheel slides a dial.
fn notch(dial: Dial) -> i16 {
    match dial {
        Dial::Lean | Dial::Tilt(_) | Dial::Turned => 1,
        Dial::Size | Dial::Large => 5,
        _ => 4,
    }
}

/// The units between which the knob of a dial in `area` goes.
fn run(area: Rect) -> [f32; 2] {
    let [from, to] = track(area);
    [from as f32 * 2.0 + KNOB, to as f32 * 2.0 - KNOB - 0.6]
}

/// What a click does, and whether it does so only once it is let go: as a button does, and nothing else.
fn act(app: &Shots, thing: Thing) -> Option<(Act, bool)> {
    Some(match thing {
        Thing::Button(act, _) | Thing::Sign(act, _) => (act, true),
        Thing::Tool(tool) => (Act::Take(tool), false),
        Thing::Color(nth) => (Act::Color(nth), false),
        Thing::Pick => (Act::Pick, false),
        Thing::Code => (Act::Code, true),
        Thing::Used(nth) => (Act::Used(nth), false),
        Thing::Wide(nth) => (Act::Wide(nth), false),
        Thing::Way(is_other) => (Act::Way(is_other), false),
        Thing::By(nth) => (Act::By(nth), false),
        Thing::Ratio(nth) => (Act::Ratio(nth), false),
        Thing::Line(nth) => (Act::Line(nth), false),
        Thing::Format(nth) => (Act::Format(nth), false),
        Thing::Font => (Act::Font, true),
        Thing::Bold => (Act::Bold(!app.script().is_bold), false),
        Thing::Leans => (Act::Leans(!app.script().leans), false),
        Thing::Stands(nth) => (Act::Stands(nth), false),
        Thing::Keeps(nth) => (Act::Keeps(nth), false),
        Thing::Small(dial, nth) => (Act::Slide(dial, nth as i16), false),
        Thing::Near => (Act::Real, true),
        Thing::Eye(nth) => (Act::Eye(nth), false),
        Thing::Fold(nth) => (Act::Fold(nth), true),
        Thing::Mask(nth) => (Act::Layer(nth, true), false),
        // the same layer once more is no step
        Thing::Layer(nth) if app.marked() == [app.id(nth)] && !app.on_mask => return None,
        Thing::Layer(nth) => (Act::Layer(nth, false), false),
        Thing::Label(_)
        | Thing::Head(_)
        | Thing::Dial(_)
        | Thing::Lights
        | Thing::Figures
        | Thing::Hint
        | Thing::Tells
        | Thing::Curve
        | Thing::Place
        | Thing::Weight
        | Thing::Blend
        | Thing::Wheel
        | Thing::Swatch
        | Thing::Title => return None,
    })
}

/// What a click opens.
fn menu(thing: Thing) -> Option<Of> {
    match thing {
        Thing::Sign(Act::New, _) => Some(Of::New),
        Thing::Blend => Some(Of::Blend),
        _ => None,
    }
}

/// Whether something comes of it now.
fn can(app: &Shots, act: Act) -> bool {
    let (nth, now) = (app.active(), &app.history.now);
    let (many, has_pick) = (now.layers.len(), now.pick.is_some());
    let step = |up| now.step(nth, up, |id| app.is_shut(id)).is_some();
    match act {
        Act::Back => app.history.can_go_back(),
        Act::Again => app.history.can_go_again(),
        Act::Merge => nth > 0 || app.layer().is_group(),
        Act::Order(up) => step(up),
        Act::Remove => has_pick || app.chosen.is_some() && many > 1,
        Act::Carve(_) | Act::PickNone => has_pick,
        Act::Fit | Act::Flip(_) => app.chosen.is_some_and(|nth| now.is_free(nth)),
        Act::LookBack => app.looks_back || !now.is_like(&now.bare()),
        Act::Mask => !app.layer().hides(),
        Act::Straight => !app.curves().is_plain(),
        Act::Reset => !now.tune_of(app.chosen).is_plain(),
        // what nobody was told can't be told on
        Act::Used(nth) => nth < app.used.len(),
        Act::Keeps(_) => app.base.as_ref().is_ok_and(|base| !base.about.is_empty()),
        _ => true,
    }
}

/// What a button without a name does, and by which key.
fn told(app: &Shots, thing: Thing) -> Option<String> {
    let has_pick = app.history.now.pick.is_some();
    let says = match thing {
        Thing::Tool(tool) => {
            return Some(format!("{}  {}", capital(tool.name()), tool.keys()));
        }
        Thing::Sign(act, _) => match act {
            Act::Back => "Undo  Ctrl+Z",
            Act::Again => "Redo  Ctrl+Y",
            Act::LookBack => "As it was  Y",
            Act::Panel => "The panel  Tab",
            Act::Take(Tool::Save) => "As what, how good and where to  Ctrl+Shift+S",
            Act::Whole => "All of it  0",
            Act::Nearer(true) => "Nearer  Ctrl++",
            Act::Nearer(false) => "Further  Ctrl+-",
            Act::New => "A new layer",
            Act::Mask if has_pick => "A mask of what is chosen",
            Act::Mask if app.layer().mask.is_some() => "Paint on its mask, or not any more",
            Act::Mask => "Add a mask",
            Act::Double if has_pick => "Copy what is chosen to a layer  Ctrl+J",
            Act::Double => "A copy of it  Ctrl+J",
            Act::Merge if app.layer().is_group() => "Merge all that is in it  Ctrl+E",
            Act::Merge => "Merge with the one below  Ctrl+E",
            Act::Order(true) => "Further up  ]",
            Act::Order(false) => "Further down  [",
            Act::Remove if has_pick => "Delete what is chosen of it  Del",
            Act::Remove if app.marked().len() > 1 => "Delete those that are marked  Del",
            Act::Remove => "Delete the layer  Del",
            Act::Turn(Turn::Left) => "Turn it left",
            Act::Turn(Turn::Right) => "Turn it right",
            Act::Turn(Turn::Mirror) => "Mirror it",
            Act::Turn(Turn::Flip) => "Flip it over",
            _ => return None,
        },
        Thing::Near => "Pixel for pixel",
        Thing::Blend => "How it lies over the layers below",
        Thing::Eye(nth) => match app.history.now.layers.get(nth)?.is_seen {
            true => "Hide it",
            false => "Show it",
        },
        Thing::Fold(nth) if app.is_shut(app.id(nth)) => "Show what is in it",
        Thing::Fold(_) => "Show no more than that it is there",
        Thing::Mask(_) => "Paint on its mask",
        Thing::Button(Act::Stretch(false), _) => "From black to white, all colours together",
        Thing::Button(Act::Stretch(true), _) => "From black to white, each colour by itself",
        Thing::Pick => "Take a colour from the picture  I",
        Thing::Code => "Write it  #",
        Thing::Used(nth) if nth < app.used.len() => "One that was used before",
        _ => return None,
    };
    Some(says.into())
}

/// One of some words beside each other.
fn word(app: &Shots, thing: Thing) -> String {
    match thing {
        Thing::By(nth) => PICKS[nth].into(),
        Thing::Ratio(nth) => ratio(nth, app.ratio == nth && app.stands),
        Thing::Line(nth) => OF[nth].into(),
        Thing::Format(nth) => FORMATS[nth].1.into(),
        Thing::Keeps(nth) => TELLS[nth].1.into(),
        Thing::Bold => "bold".into(),
        Thing::Leans => "slanted".into(),
        Thing::Stands(nth) => STANDS[nth].1.into(),
        _ => String::new(),
    }
}

/// The button one is most likely here for.
fn is_main(act: Act) -> bool {
    matches!(act, Act::Save | Act::Export)
}

fn word_of(app: &Shots) -> &'static str {
    FORMATS[app.format() as usize].1
}

/// How many columns are free before it in its area.
fn free_at(app: &Shots, thing: Thing, area: Rect) -> i32 {
    (area.w - width::of_text(&word(app, thing)) - 1).clamp(0, 1)
}

/// The sign of a layer that is nothing by itself to be seen.
fn stands_for(layer: &Layer) -> Option<Tool> {
    match &layer.kind {
        Kind::Light(_) => Some(Tool::Light),
        Kind::Filter(..) => Some(Tool::Filter),
        Kind::Curves(_) => Some(Tool::Curves),
        Kind::Mark(Mark { what: What::Spot(_), .. }) => Some(Tool::Spot),
        Kind::Mark(Mark { what: What::Blur(_), .. }) => Some(Tool::Blur),
        _ => None,
    }
}

/// How far to the right a layer stands in the list: further where it is in a group.
fn inset(layer: &Layer) -> i32 {
    if layer.within.is_some() { 2 } else { 0 }
}

/// Whether it is the lowest in its group.
fn is_lowest(app: &Shots, nth: usize) -> bool {
    app.history.now.whole(nth).start == nth
}

/// What is told of a layer below its name. `many` are in it, if it is a group.
fn about(layer: &Layer, many: usize) -> String {
    let some = format!("{many} layers");
    let mut says = match &layer.kind {
        Kind::Group(_) if many == 0 => "nothing is in it",
        Kind::Group(_) if many == 1 => "one layer",
        Kind::Group(_) => &some,
        Kind::Photo => "what was opened",
        Kind::Placed(_) => "picture",
        Kind::Paint(_) => "painted",
        Kind::Fill(_) => "fill",
        Kind::Light(_) | Kind::Filter(..) | Kind::Curves(_) => "of all below",
        Kind::Mark(_) if layer.hides() => "for good",
        Kind::Mark(Mark { what: What::Text { .. }, .. }) => "text",
        Kind::Mark(_) => "drawn",
    }
    .to_owned();
    if layer.blend != Blend::Normal {
        says = blend(layer.blend).into();
    }
    if layer.kind == Kind::Group(true) {
        says += " · apart";
    }
    if layer.much < 100 {
        says += &format!(" · {} %", layer.much);
    }
    says
}

fn blend(of: Blend) -> &'static str {
    BLENDS.iter().find(|(blend, _)| *blend == of).map_or("", |(_, name)| name)
}

impl BoardView {
    pub fn new(side: Side) -> Self {
        Self {
            side,
            marks: Sketch::default(),
            laid: Laid::default(),
            pointer: None,
            pressed: None,
            carries: false,
            chosen: None,
            slid: HashMap::new(),
            pulled: None,
            grip: None,
            knobs: Knobs::default(),
            lights: Much([[0.0; STEPS]; 3]),
            of: None,
            there: 1.0,
            pixel: 0.2,
            cell: Size::default(),
            beat: Beat::default(),
        }
    }

    fn at(&self, x: i32, y: i32) -> Option<(Rect, Thing)> {
        let on = |(area, _): &&(Rect, Thing)| area.contains(x, y);
        self.laid.all.iter().find(on).copied()
    }

    fn area(&self, of: Thing) -> Option<Rect> {
        self.laid.all.iter().find(|(_, thing)| *thing == of).map(|(area, _)| *area)
    }

    /// The layers that are in sight, the highest first.
    fn layers(&self) -> Vec<usize> {
        let of = |(_, thing): &(Rect, Thing)| match thing {
            Thing::Layer(nth) => Some(*nth),
            _ => None,
        };
        self.laid.all.iter().filter_map(of).collect()
    }

    /// Goes on towards what is to be seen. Answers whether it is not there yet.
    fn glide(&mut self, app: &Shots, seconds: f32) -> bool {
        let (slow, quick) = (part(seconds * 1.6), quick(seconds));
        let mut moving = false;
        let subject = app.subject();
        if self.of.replace(subject).is_some_and(|before| before != subject) {
            self.there = AT_ONCE;
            self.slid.clear();
        }
        moving |= go(&mut self.there, 1.0, quick * 0.6, 0.01);
        for (_, thing) in &self.laid.all {
            let Thing::Dial(dial) = *thing else { continue };
            let to = dial.place(app.slid(dial));
            let seen = self.slid.entry(dial).or_insert(to);
            // it is where the hand has it
            let part = if app.holds == Some(dial) { 1.0 } else { quick };
            moving |= go(seen, to, part, 0.002);
        }
        if self.area(Thing::Wheel).is_some() {
            let ([turn, across, up], quick) = (wheel::knobs(app.mixes()), quick * 0.9);
            let seen = &mut self.knobs;
            if self.grip.is_some() || app.holds.is_some() {
                *seen = [turn, across, up];
            } else {
                seen[0] = wheel::nearer(seen[0], turn, quick);
                moving |= seen[0] != turn;
                moving |= go(&mut seen[1], across, quick, 0.002);
                moving |= go(&mut seen[2], up, quick, 0.002);
            }
        }
        if self.area(Thing::Lights).is_some() {
            for (seen, to) in self.lights.0.iter_mut().flatten().zip(app.lights.iter().flatten()) {
                moving |= go(seen, *to, slow, 0.004);
            }
        }
        moving
    }

    /// Has the layer that was chosen last be among those in sight.
    fn follow(&mut self, app: &mut Shots) -> bool {
        let (rows, seen) = (app.rows(), self.laid.rows);
        let many = rows.len();
        if seen == 0 {
            return false;
        }
        let was = app.first;
        app.first = was.min(many.saturating_sub(seen));
        let chosen = Some(app.active());
        if std::mem::replace(&mut self.chosen, chosen) != chosen
            && let Some(row) = rows.iter().position(|nth| Some(*nth) == chosen)
        {
            app.first = app.first.clamp((row + 1).saturating_sub(seen), row);
        }
        app.first != was
    }

    fn slide(&self, cx: &mut Cx<'_, Shots, Said>, event: &MouseEvent) {
        let Some(dial) = cx.app.holds else { return };
        let Some(area) = self.area(Thing::Dial(dial)) else { return };
        let at = cx.ui.units_at(event)[0];
        if let Some((from, was)) = self.pulled {
            let [least, most, _] = dial.range();
            let by = (at - from) / FAR * f32::from(most - least);
            return cx.app.slide(dial, was + by.round() as i16);
        }
        let [from, to] = run(area);
        let place = (at - from) / (to - from).max(1.0);
        cx.app.slide(dial, dial.at(place));
    }

    fn wheel(&self, cx: &Cx<'_, Shots, Said>) -> Option<Wheel> {
        Some(Wheel::of(self.area(Thing::Wheel)?, cx.ui.units().row))
    }

    /// Has the colour be what it is on the wheel where the hand is.
    fn mix(&self, cx: &mut Cx<'_, Shots, Said>, event: &MouseEvent) {
        if let Some((wheel, grip)) = self.wheel(cx).zip(self.grip) {
            let at = cx.ui.units_at(event);
            cx.app.mix(wheel.pulled(grip, cx.app.mixes(), at));
        }
    }

    /// Where something on the line one bends is, from dark to bright and from the foot up, and how near
    /// one has to be to a place of it.
    fn on_curve(&self, cx: &Cx<'_, Shots, Said>, event: &MouseEvent) -> Option<[[f32; 2]; 2]> {
        let [a, b] = plot(self.area(Thing::Curve)?, cx.ui.units().row);
        let at = cx.ui.units_at(event);
        let size = [b[0] - a[0], b[1] - a[1]];
        let at = [(at[0] - a[0]) / size[0], (b[1] - at[1]) / size[1]];
        // no nearer than the middle of a cell, which is all that some terminals tell
        Some([at, size.map(|side| 2.6 / side)])
    }

    fn press(&mut self, cx: &mut Cx<'_, Shots, Said>, event: &MouseEvent, thing: Thing) {
        cx.app.said = None;
        if let (Thing::Curve, Some([at, near])) = (thing, self.on_curve(cx, event)) {
            if event.button == 0 {
                cx.app.take_curve(at, near);
            } else if let Some(place) = cx.app.place_at(at, near) {
                cx.app.unbend(place);
            }
            return;
        }
        if let Thing::Dial(dial) = thing {
            if cx.app.is_idle(dial) {
                return;
            }
            if let Some(nth) = cx.app.dials().iter().position(|of| *of == dial) {
                cx.app.dial = nth;
            }
            if event.button != 0 {
                return cx.ui.emit(Said::Act(Act::Rest(dial)));
            }
            cx.app.holds = Some(dial);
            // how far the wand reached is no step by itself, but one with what it found
            if dial != Dial::Alike {
                cx.app.history.begin();
            }
            let is_bare = self.area(thing).is_some_and(is_bare);
            self.pulled = is_bare.then(|| (cx.ui.units_at(event)[0], cx.app.slid(dial)));
            return self.slide(cx, event);
        }
        if thing == Thing::Wheel && event.button == 0 {
            let at = cx.ui.units_at(event);
            self.grip = self.wheel(cx).and_then(|wheel| wheel.grip(at));
            if self.grip.is_some() {
                cx.app.history.begin();
            }
            return self.mix(cx, event);
        }
        if event.button == 2
            && let Thing::Layer(nth) | Thing::Eye(nth) | Thing::Mask(nth) | Thing::Fold(nth) = thing
        {
            // what is marked is meant together
            if !cx.app.marked().contains(&cx.app.id(nth)) {
                cx.ui.emit(Said::Act(Act::Layer(nth, false)));
            }
            return cx.ui.emit(Said::Menu(Of::Layer, Point::new(event.x, event.y)));
        }
        if event.button != 0 {
            return;
        }
        if let Thing::Layer(nth) | Thing::Mask(nth) = thing
            && (event.shift || event.ctrl)
        {
            return cx.ui.emit(Said::Act(Act::With(nth, event.shift)));
        }
        self.pressed = Some(thing);
        self.carries = matches!(thing, Thing::Layer(_) | Thing::Fold(_));
        if let Some((act, false)) = act(cx.app, thing) {
            cx.ui.emit(Said::Act(act));
        }
    }

    /// The button is let go over something: one that was pressed and not left does what it does.
    fn release(&mut self, cx: &mut Cx<'_, Shots, Said>, on: Option<(Rect, Thing)>) {
        if cx.app.let_line_go() {
            return;
        }
        let (dial, grip) = (cx.app.holds.take(), self.grip.take());
        if dial.is_some() || grip.is_some() {
            cx.app.history.settle();
        }
        if std::mem::take(&mut self.carries) {
            cx.app.put_down();
        }
        let pressed = self.pressed.take();
        let Some((area, thing)) = on.filter(|(_, thing)| pressed == Some(*thing)) else { return };
        if let Some(of) = menu(thing) {
            let rect = cx.ui.rect();
            let at = Point::new(rect.x + area.x, rect.y + area.bottom());
            cx.ui.emit(Said::Menu(of, at));
        } else if let Some((act, true)) = act(cx.app, thing).filter(|(act, _)| can(cx.app, *act)) {
            cx.ui.emit(Said::Act(act));
        }
    }

    /// Has the layer in the hand lie where the pointer is.
    fn carry(&mut self, cx: &mut Cx<'_, Shots, Said>, on: Option<Thing>) {
        let Some(Thing::Layer(to) | Thing::Eye(to) | Thing::Mask(to) | Thing::Fold(to)) = on else {
            return;
        };
        if let Some(Thing::Fold(nth)) = self.pressed
            && nth != to
        {
            // what one takes by its sign is not chosen yet
            cx.app.choose(nth, false);
        }
        if to != cx.app.active() {
            self.pressed = None;
            if cx.app.carry_over(to) {
                // what is where is known again once it is laid out, and until then nothing is under the hand
                self.laid = Laid::default();
            }
            // it stays in sight as it is
            self.chosen = Some(cx.app.active());
        }
    }
}

impl Widget<Shots> for BoardView {
    type Event = Said;

    fn flags(&self) -> Flags {
        Flags {
            clickable: true,
            captures_mouse: true,
            takes_right_button: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Shots, Said>) {
        let (rect, cell) = (cx.ui.rect(), cx.ui.cell_pixels());
        if rect.w <= 0 || rect.h <= 0 {
            self.laid = Laid::default();
            return;
        }
        self.pixel = if cell.w > 0 { 2.0 / cell.w as f32 } else { 0.2 };
        if std::mem::replace(&mut self.cell, cell) != cell {
            // what is drawn stands elsewhere where a row is higher
            cx.ui.repaint();
        }
        if self.area(Thing::Curve).is_some() {
            cx.app.want_below(&mut cx.ui);
        }
        if self.area(Thing::Weight).is_some() {
            cx.app.want_weight(&mut cx.ui);
        }
        let app = &mut *cx.app;
        let (plan, size) = (app.plan, [rect.w, rect.h]);
        self.laid = Laid::of(self.side, plan, size, &app.shows());
        if self.follow(app) {
            self.laid = Laid::of(self.side, plan, size, &app.shows());
        }
        let small = self.laid.all.iter().find_map(|(area, thing)| match thing {
            Thing::Small(dial, 0) => Some((*dial, *area)),
            _ => None,
        });
        if let Some((dial, area)) = small {
            let room = pixels(Size::new(area.w, area.h - 1), cell);
            app.want_small(&mut cx.ui, dial, room);
        }
        let layers = self.layers();
        if let Some(nth) = layers.first()
            && self.area(Thing::Layer(*nth)).is_some_and(|area| area.h == LAYER)
        {
            app.want_thumbs(&mut cx.ui, &layers, pixels(Size::new(THUMB - 1, LAYER), cell));
        }
        let since = self.beat.since(cx);
        let moving = self.glide(cx.app, since);
        self.beat.goes_on(cx, moving);
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Shots, Said>, event: &MouseEvent) -> bool {
        let rect = cx.ui.rect();
        let at = self.at(event.x - rect.x, event.y - rect.y);
        let on = at.map(|(_, thing)| thing);
        let up = event.kind == MouseKind::WheelUp;
        match (event.kind, on) {
            (MouseKind::Press, Some(thing)) => self.press(cx, event, thing),
            (MouseKind::Motion, _) if cx.app.holds.is_some() => self.slide(cx, event),
            (MouseKind::Motion, _) if self.grip.is_some() => self.mix(cx, event),
            (MouseKind::Motion, _) if cx.app.bend.is_held() => {
                if let Some([at, near]) = self.on_curve(cx, event) {
                    let off = at[1] < -2.5 * near[1] || at[1] > 1.0 + 2.5 * near[1];
                    cx.app.bend_to(at, off);
                }
            }
            (MouseKind::Motion, on) if self.carries => self.carry(cx, on),
            (MouseKind::Motion, on) => {
                if std::mem::replace(&mut self.pointer, on) != on {
                    cx.ui.repaint();
                }
                return true;
            }
            (MouseKind::Release, _) => self.release(cx, at),
            (MouseKind::WheelUp | MouseKind::WheelDown, Some(Thing::Dial(dial))) => {
                if !cx.app.is_idle(dial) {
                    let by = if up { notch(dial) } else { -notch(dial) };
                    cx.app.slide(dial, cx.app.slid(dial) + by);
                }
            }
            (MouseKind::WheelUp | MouseKind::WheelDown, Some(Thing::Wheel)) => {
                // round and round, and not to an end
                let [turn, full, light] = cx.app.mixes();
                cx.app.mix([(turn + if up { 5 } else { -5 }).rem_euclid(360), full, light]);
            }
            (
                MouseKind::WheelUp | MouseKind::WheelDown,
                Some(Thing::Layer(_) | Thing::Eye(_) | Thing::Mask(_) | Thing::Fold(_)),
            ) => {
                let most = cx.app.rows().len().saturating_sub(self.laid.rows);
                let by = if up { -1 } else { 1 };
                cx.app.first = cx.app.first.saturating_add_signed(by).min(most);
            }
            _ => return false,
        }
        cx.app.repaint(&mut cx.ui);
        true
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Shots, Said>, _to: WidgetId) {
        self.pointer = None;
        cx.ui.repaint();
    }

    fn pointer_shape(&self, cx: &View<'_, Shots>, at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        let (app, thing) = (cx.app, self.at(at.x - rect.x, at.y - rect.y)?.1);
        match thing {
            Thing::Dial(dial) => (!app.is_idle(dial)).then_some(PointerShape::ResizeAcross),
            Thing::Curve | Thing::Wheel => Some(PointerShape::Hand),
            _ if menu(thing).is_some() => Some(PointerShape::Hand),
            _ => act(app, thing).filter(|(act, _)| can(app, *act)).map(|_| PointerShape::Hand),
        }
    }

    fn hover_item(&self, cx: &View<'_, Shots>, x: i32, y: i32) -> Option<u64> {
        let rect = cx.rect();
        let is_on = |(area, _): &(Rect, Thing)| area.contains(x - rect.x, y - rect.y);
        let nth = self.laid.all.iter().position(is_on)?;
        told(cx.app, self.laid.all[nth].1).map(|_| nth as u64)
    }

    fn tooltip(&self, cx: &View<'_, Shots>, item: u64) -> Option<String> {
        told(cx.app, self.laid.all.get(item as usize)?.1)
    }

    fn hover_rect(&self, cx: &View<'_, Shots>, item: u64) -> Option<Rect> {
        let (area, _) = self.laid.all.get(item as usize)?;
        let rect = cx.rect();
        Some(Rect::new(area.x + rect.x, area.y + rect.y, area.w, area.h))
    }

    fn paint(&mut self, cx: &View<'_, Shots>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let laid = std::mem::take(&mut self.laid);
        for card in &laid.cards {
            canvas.part(Part::Surface(theme.border), *card, PartState::default());
        }
        for &(area, thing) in &laid.all {
            self.lay(app, canvas, &laid, (area, thing));
        }
        self.marks.begin(canvas);
        if canvas.has_shapes() {
            for &(area, thing) in &laid.all {
                self.draw(app, canvas, area, thing);
            }
            let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
            let all = Rect::new(0, 0, canvas.width(), canvas.height());
            canvas.drawing(all, self.marks.drawn(), still, theme.panel_bg);
        }
        for &(area, thing) in &laid.all {
            self.write(app, canvas, area, thing);
        }
        self.laid = laid;
    }
}

/// What lies below what is drawn and written: that of a button, and of what is chosen.
impl BoardView {
    fn state(&self, app: &Shots, thing: Thing) -> PartState {
        let is_on = match thing {
            Thing::Tool(tool) => app.tool == tool,
            Thing::Sign(Act::LookBack, _) => app.looks_back,
            Thing::Sign(Act::Panel, _) => app.has_panel,
            Thing::Sign(Act::Mask, _) => app.on_mask,
            Thing::Sign(Act::Take(tool), _) => app.tool == tool,
            Thing::Eye(nth) | Thing::Layer(nth) | Thing::Fold(nth) => {
                app.active() == nth || app.marked().contains(&app.id(nth))
            }
            Thing::By(nth) => app.by == nth,
            Thing::Way(is_other) => app.set().2 == is_other,
            Thing::Ratio(nth) => app.ratio == nth,
            Thing::Line(nth) => app.bend.line == nth,
            Thing::Format(nth) => app.format() as usize == nth,
            Thing::Keeps(nth) => app.export.keeps == TELLS[nth].0,
            Thing::Bold => app.script().is_bold,
            Thing::Leans => app.script().leans,
            Thing::Stands(nth) => app.script().stands == STANDS[nth].0,
            Thing::Pick => app.picks,
            _ => false,
        };
        let disabled = match act(app, thing) {
            Some((act, _)) => !can(app, act),
            None => false,
        };
        PartState {
            hover: self.pointer == Some(thing) && !disabled,
            pressed: self.pressed == Some(thing) && !disabled,
            current: is_on,
            disabled,
            focus: false,
        }
    }

    fn lay(&self, app: &Shots, canvas: &mut Canvas<'_>, laid: &Laid, (area, thing): (Rect, Thing)) {
        let ground = canvas.theme().panel_bg;
        let state = self.state(app, thing);
        let plain = PartState { current: false, ..state };
        match thing {
            Thing::Tool(_) if state.current => {
                canvas.part(Part::Button { ground, main: true }, area, plain);
            }
            Thing::Tool(_) | Thing::Sign(..) | Thing::Pick if state.hover || state.current => {
                canvas.part(Part::Control(ground), area, plain);
            }
            Thing::Button(act, _) => {
                canvas.part(Part::Button { ground, main: is_main(act) }, area, plain);
            }
            Thing::Blend | Thing::Font => canvas.part(Part::Control(ground), area, plain),
            // a pill around one of some words, as far as the gap between them goes
            Thing::Way(_) if state.current => canvas.part(Part::Control(ground), area, plain),
            Thing::By(_)
            | Thing::Ratio(_)
            | Thing::Format(_)
            | Thing::Keeps(_)
            | Thing::Bold
            | Thing::Leans
            | Thing::Stands(_)
            | Thing::Line(_)
                if state.current && !state.disabled =>
            {
                // the gap before it is a part of it where there is no other
                let off = 1 - free_at(app, thing, area);
                let pill = Rect::new(area.x - off, area.y, area.w + off, 1);
                canvas.part(Part::Control(ground), pill, plain);
            }
            Thing::Eye(nth) => {
                let hover =
                    [Thing::Eye(nth), Thing::Fold(nth), Thing::Layer(nth), Thing::Mask(nth)]
                        .iter()
                        .any(|thing| self.pointer == Some(*thing));
                let of = [Thing::Layer(nth), Thing::Mask(nth)];
                let parts = laid.all.iter().filter(|(_, thing)| of.contains(thing));
                let end = parts.map(|(area, _)| area.right()).max().unwrap_or(area.right());
                let row = Rect::new(area.x, area.y, end - area.x, area.h);
                canvas.part(Part::Row(ground), row, PartState { hover, ..state });
            }
            _ => {}
        }
    }
}

/// What is drawn, where a terminal can.
impl BoardView {
    fn draw(&mut self, app: &Shots, canvas: &Canvas<'_>, area: Rect, thing: Thing) {
        let (units, theme) = (canvas.units(), canvas.theme());
        let row = units.row;
        let (x, y) = (area.x as f32 * 2.0, area.y as f32 * row);
        let (wide, high) = (area.w as f32 * 2.0, area.h as f32 * row);
        let middle = y + high / 2.0;
        let state = self.state(app, thing);
        let is_near = state.hover;
        let (ink, width, _) = app.set();
        // in the middle of its area
        let square = |rows: f32| {
            let side = row * rows;
            ([x + (wide - side) / 2.0, middle - side / 2.0], side)
        };
        self.marks.fade(1.0);
        match thing {
            Thing::Tool(tool) => {
                let (at, side) = square(if area.h > 1 { LARGE } else { SMALL });
                let color = match state.current {
                    true => canvas.ink_on(theme.accent),
                    false => tool_ink(tool, is_near, theme),
                };
                return sign(&mut self.marks, tool, at, side, color);
            }
            Thing::Sign(_, of) => {
                let (at, side) = square(SMALL);
                let (ink, seen) = sign_ink(state, theme);
                return draws(&mut self.marks, of, at, side, ink, seen);
            }
            Thing::Eye(nth) => {
                let is_on = app.history.now.layers.get(nth).is_some_and(|layer| layer.is_seen);
                let (at, side) = square(0.5);
                let of = if is_on { Draws::Eye } else { Draws::Shut };
                let ink = if app.history.now.is_seen(nth) { theme.text } else { theme.dim };
                let seen = if is_near { 1.0 } else { 0.75 };
                return draws(&mut self.marks, of, [at[0] + 0.5, at[1]], side, ink, seen);
            }
            Thing::Fold(nth) if area.h == LAYER => {
                let is_shut = app.is_shut(app.id(nth));
                let usual = theme.dim.mix(theme.text, if is_near { 1.0 } else { 0.55 });
                let ink = if app.chosen == Some(nth) { theme.accent } else { usual };
                let small = row * 0.5;
                let of = if is_shut { Draws::Closed } else { Draws::Open };
                draws(&mut self.marks, of, [x, middle - small / 2.0], small, ink, 1.0);
                let side = row * 0.98;
                let at = [x + 2.0 * THUMB as f32 - side - 2.6, middle - side * 0.53];
                return folder(&mut self.marks, !is_shut, at, side, ink);
            }
            Thing::Layer(nth) if area.h == LAYER => {
                let Some(layer) = app.history.now.layers.get(nth) else { return };
                let (off, x) = (inset(layer) as f32 * 2.0, x + inset(layer) as f32 * 2.0);
                if off > 0.0 {
                    // what is in a group hangs on a line that comes from that
                    let (x, faint) = (x - off + 0.5, theme.dim);
                    let end = if is_lowest(app, nth) { middle } else { y + high };
                    self.marks.stroke([x, y], [x, end], 0.2, faint, 0.8);
                    self.marks.stroke([x, middle], [x + 1.3, middle], 0.2, faint, 0.8);
                }
                let room = [x, y, (THUMB - 1) as f32 * 2.0, high];
                if let Some(tool) = stands_for(layer) {
                    let side = row * LARGE;
                    let at = [x + (room[2] - side) / 2.0, middle - side / 2.0];
                    sign(&mut self.marks, tool, at, side, tool_ink(tool, false, theme));
                } else if app.chosen == Some(nth) && !app.on_mask && layer.mask.is_some() {
                    self.around(room, theme.accent);
                }
                return;
            }
            Thing::Mask(nth) if area.h == LAYER => {
                let Some(layer) = app.history.now.layers.get(nth) else { return };
                let room = [x, y, (THUMB - 1) as f32 * 2.0, high];
                if app.chosen == Some(nth) && app.on_mask {
                    self.around(room, theme.accent);
                }
                if layer.has_mask().is_none() {
                    let (a, b) = ([x + 1.0, y + 1.0], [x + room[2] - 1.0, y + high - 1.0]);
                    self.marks.stroke(a, b, 0.45, theme.danger, 1.0);
                }
                return;
            }
            _ => {}
        }
        self.marks.fade(self.there);
        match thing {
            Thing::Pick => {
                let (at, side) = square(SMALL);
                let (ink, seen) = sign_ink(state, theme);
                draws(&mut self.marks, Draws::Drop, at, side, ink, seen);
            }
            Thing::Color(nth) => {
                let at = [x + 1.3, middle];
                let of = COLORS.get(nth).copied().or(app.own());
                let Some(of) = of.map(color) else {
                    // there is room for one that is taken from the picture
                    let seen = if is_near { 0.9 } else { 0.5 };
                    return self.ring(at, row * 0.28, 0.24, theme.dim, seen);
                };
                self.dot(at, row, of, (ink == Some(nth), is_near));
            }
            Thing::Used(nth) => {
                if let Some(of) = app.used.get(nth) {
                    let is_on = ink == Some(COLORS.len()) && app.shade() == *of;
                    self.dot([x + 1.3, middle], row, color(*of), (is_on, is_near));
                }
            }
            Thing::Wheel => {
                let wheel = Wheel::of(area, row);
                wheel.draw(&mut self.marks, theme, self.pixel, self.knobs, self.grip);
            }
            Thing::Swatch => {
                let (of, thick) = (color(app.shade()), high * 0.72);
                let ends = [x + thick / 2.0, x + wide - thick / 2.0 - 0.6].map(|x| [x, middle]);
                self.marks.line(ends[0], ends[1], thick + 0.32, theme.dim, 0.5);
                self.marks.line(ends[0], ends[1], thick, of, 1.0);
            }
            Thing::Wide(nth) => {
                let is_on = width == Some(nth);
                let of = if is_on || is_near { theme.text } else { theme.dim };
                let of = if is_on { theme.accent } else { of };
                let alpha = if is_on || is_near { 1.0 } else { 0.7 };
                if app.subject().width() == "size" {
                    let round = row * [0.13, 0.20, 0.31][nth];
                    return self.marks.disc([x + 2.4, middle], round, of, alpha);
                }
                let (a, b) = ([x + 0.8, middle], [x + wide - 2.0, middle]);
                self.marks.line(a, b, LINES[nth], of, alpha);
            }
            Thing::Dial(dial) => self.draw_dial(app, theme, area, dial, middle),
            Thing::Small(dial, nth) if app.slid(dial) == nth as i16 || is_near => {
                let is_on = app.slid(dial) == nth as i16;
                let foot = (area.bottom() as f32 - LIES) * row;
                let shelf = Shelf { across: [x, x + wide], foot, high: row * 0.9 };
                let color = if is_on { theme.accent } else { theme.text };
                self.marks.shelf(shelf, color, if is_on { 1.0 } else { 0.3 });
            }
            Thing::Lights => self.draw_lights(theme, [x, y], [wide, high]),
            Thing::Curve => self.draw_curve(app, theme, plot(area, row)),
            Thing::Figures => {
                let text = app.measures()[0].replace(" × ", "x");
                let high = (wide / figures_wide(&text)).min(row * 1.5);
                self.marks.figures(&text, [x + 0.4, y + row * 0.2], high, 0.42, theme.text);
            }
            _ => {}
        }
    }

    /// A line around something, of which one sees that it is the one.
    fn around(&mut self, [x, y, w, h]: [f32; 4], color: Color) {
        let off = 0.1;
        let (a, b) = ([x - off, y - off], [x + w + off, y + h + off]);
        for (from, to) in
            [(a, [b[0], a[1]]), ([b[0], a[1]], b), (b, [a[0], b[1]]), ([a[0], b[1]], a)]
        {
            self.marks.stroke(from, to, 0.4, color, 1.0);
        }
    }

    /// A colour to choose.
    fn dot(&mut self, at: [f32; 2], row: f32, of: Color, (is_on, is_near): (bool, bool)) {
        let round = row * if is_on || is_near { 0.36 } else { 0.30 };
        if is_on {
            self.marks.glow(at, round, 2.4, of.mix(Color::rgb(255, 255, 255), 0.25), 0.55);
        }
        // one as dark as what it is on is seen by its edge
        self.marks.disc(at, round + 0.16, Color::rgb(128, 128, 128), 0.5);
        self.marks.disc(at, round, of, 1.0);
    }

    fn ring(&mut self, at: [f32; 2], round: f32, wide: f32, color: Color, alpha: f32) {
        let place = |step: i32| {
            let (sin, cos) = (step as f32 / 18.0 * std::f32::consts::TAU).sin_cos();
            [at[0] + round * sin, at[1] - round * cos]
        };
        for step in 0..18 {
            self.marks.stroke(place(step), place(step + 1), wide, color, alpha);
        }
    }

    fn draw_dial(&mut self, app: &Shots, theme: &Theme, area: Rect, dial: Dial, y: f32) {
        if is_bare(area) {
            return;
        }
        let [from, to] = run(area);
        let at = |place: f32| from + (to - from) * place;
        let is_idle = app.is_idle(dial);
        let is_held = app.holds == Some(dial);
        let is_near = self.pointer == Some(Thing::Dial(dial)) || is_held;
        // a colour is to be seen as it is, and not only what it is like
        let has_color = matches!(dial, Dial::Ink(_));
        let steps = if has_color { 30 } else { 20 };
        let seen = match (is_idle, is_near || has_color) {
            (true, _) => 0.25,
            (_, true) => 0.95,
            _ => 0.6,
        };
        let thick = if has_color { 0.62 } else { 0.3 };
        for step in 0..steps {
            let [a, b] = [step, step + 1].map(|step| step as f32 / steps as f32);
            let ink = way(app, dial, b, theme);
            if step == 0 {
                let first = way(app, dial, 0.0, theme);
                self.marks.stroke([at(a), y], [at(a), y], thick, first, seen);
            }
            self.marks.stroke([at(a), y], [at(b), y], thick, ink, seen);
        }
        if is_idle {
            return;
        }
        let rest = at(dial.place(dial.range()[2]));
        let place = at(self.slid.get(&dial).copied().unwrap_or(0.5));
        let is_on = app.at_dial() == Some(dial);
        // from where it rests, where that is a place like no other
        let has_rest = !dial.is_hand() && !matches!(dial, Dial::Set(..));
        let rest = if has_rest { rest } else { at(0.0) };
        if (place - rest).abs() > 0.1 && !has_color {
            let [a, b] = [rest.min(place), rest.max(place)];
            self.marks.line([a, y], [b, y], 0.5, theme.accent, 1.0);
            if has_rest {
                self.marks.disc([rest, y], 0.42, theme.accent, 1.0);
            }
        }
        let ink = match (is_on, is_near) {
            _ if has_color => theme.text,
            (true, _) => theme.accent,
            (_, true) => theme.text,
            _ => theme.dim.mix(theme.text, 0.5),
        };
        if is_on || is_near {
            self.marks.glow([place, y], KNOB, if is_held { 2.6 } else { 1.8 }, ink, 0.45);
        }
        let round = if is_held { KNOB * 1.15 } else { KNOB };
        self.marks.disc([place, y], round, ink, 1.0);
        if has_color {
            self.marks.disc([place, y], round * 0.66, color(app.shade()), 1.0);
        }
    }

    /// The lines one bends, over how much there is of each light: the chosen one with its places, and
    /// of the others those that are bent.
    fn draw_curve(&mut self, app: &Shots, theme: &Theme, [a, b]: [[f32; 2]; 2]) {
        let [wide, high] = [b[0] - a[0], b[1] - a[1]];
        let at = |[x, y]: [f32; 2]| [a[0] + wide * x, b[1] - high * y];
        for quarter in 0..=4 {
            let part = quarter as f32 / 4.0;
            let seen = if quarter % 4 == 0 { 0.3 } else { 0.16 };
            self.marks.line(at([part, 0.0]), at([part, 1.0]), 0.12, theme.dim, seen);
            self.marks.line(at([0.0, part]), at([1.0, part]), 0.12, theme.dim, seen);
        }
        let (curves, line) = (app.curves(), app.bend.line);
        let ink = line_ink(line, theme);
        if let Some(seen) = &app.below.seen {
            let (of, fine) = (&seen[line], grain(self.pixel));
            for column in 0..(wide / fine) as usize {
                let along = column as f32 * fine;
                let step = along / wide * (FINE - 1) as f32;
                let (nth, part) = (step as usize, step.fract());
                let much = of[nth] * (1.0 - part) + of[(nth + 1).min(FINE - 1)] * part;
                let places =
                    [(b[1] - much * high * 0.92, ink, 0.05 + 0.13 * much), (b[1], ink, 0.02)];
                self.marks.column(a[0] + along, fine, places);
            }
        }
        self.marks.line(at([0.0; 2]), at([1.0; 2]), 0.14, theme.dim, 0.4);
        let others = (0..OF.len()).filter(|nth| *nth != line);
        let plain = Curves::default();
        let bent = others.filter(|nth| curves.of[*nth] != plain.of[*nth]);
        for (nth, width, seen) in bent.map(|nth| (nth, 0.2, 0.45)).chain([(line, 0.42, 1.0)]) {
            let place = |step: i32| {
                let x = step as f32 / 90.0;
                at([x, curves.at(nth, x)])
            };
            self.marks.stroke(place(0), place(0), width, line_ink(nth, theme), seen);
            for step in 1..=90 {
                let (from, to) = (place(step - 1), place(step));
                self.marks.stroke(from, to, width, line_ink(nth, theme), seen);
            }
        }
        let chosen = app.place_of(&curves);
        for (nth, place) in curves.of[line].iter().enumerate() {
            let (at, is_on) = (at(*place), nth == chosen);
            if is_on {
                let reach = if app.bend.is_held() { 2.6 } else { 1.6 };
                self.marks.glow(at, 0.9, reach, theme.accent, 0.5);
            }
            self.marks.disc(at, 0.95, if is_on { theme.accent } else { theme.text }, 1.0);
            self.marks.disc(at, 0.5, theme.panel_bg, 1.0);
        }
    }

    /// How much there is of each light, dark at the left: a curve with light below it for red, green and
    /// blue.
    fn draw_lights(&mut self, theme: &Theme, [x, y]: [f32; 2], [wide, high]: [f32; 2]) {
        let foot = y + high - 0.3;
        let step = wide / (STEPS - 1) as f32;
        let inks = [[255, 92, 92], [92, 214, 128], [92, 148, 255]].map(color);
        for (of, ink) in self.lights.0.into_iter().zip(inks) {
            let at = |nth: usize| [x + nth as f32 * step, foot - of[nth] * (high - 0.9)];
            let fine = grain(self.pixel);
            for column in 0..(wide / fine) as usize {
                let along = column as f32 * fine;
                let (nth, part) = ((along / step) as usize, (along / step).fract());
                let next = of[(nth + 1).min(STEPS - 1)];
                let much = of[nth.min(STEPS - 1)] * (1.0 - part) + next * part;
                let places =
                    [(foot - much * (high - 0.9), ink, 0.05 + 0.2 * much), (foot, ink, 0.0)];
                self.marks.column(x + along, fine, places);
            }
            self.marks.stroke(at(0), at(0), 0.28, ink, 0.85);
            for nth in 1..STEPS {
                self.marks.stroke(at(nth - 1), at(nth), 0.28, ink, 0.85);
            }
        }
        self.marks.line([x, foot + 0.15], [x + wide, foot + 0.15], 0.2, theme.dim, 0.5);
    }
}

/// What draws has the second accent, what makes something of the picture the third, and what works on
/// layers neither.
fn tool_ink(tool: Tool, is_near: bool, theme: &Theme) -> Color {
    let usual = theme.dim.mix(theme.text, 0.55);
    let of = match tool.draws() {
        _ if !shade::several(theme) => usual,
        true => shade::level(theme),
        false if tool.looks() || tool == Tool::Cut => shade::mark(theme),
        false => usual,
    };
    theme.dim.mix(of, 0.85).mix(theme.text, if is_near { 0.5 } else { 0.0 })
}

/// The colour of a button's sign, and how much of it is seen.
fn sign_ink(state: PartState, theme: &Theme) -> (Color, f32) {
    match () {
        () if state.disabled => (theme.dim, 0.45),
        () if state.current => (theme.accent, 1.0),
        () if state.hover => (theme.text, 1.0),
        () => (theme.dim.mix(theme.text, 0.6), 1.0),
    }
}

/// What is written.
impl BoardView {
    fn write(&self, app: &Shots, canvas: &mut Canvas<'_>, area: Rect, thing: Thing) {
        let (theme, glides) = (canvas.theme(), canvas.has_shapes());
        let ground = theme.overlay_ground();
        let firm = |fg: Color| TextStyle { fg, bg: theme.panel_bg, bold: false };
        let ink = |fg: Color| firm(fg.faded(ground, 1.0 - self.there));
        let state = self.state(app, thing);
        let is_near = state.hover;
        // one of several, of which one is chosen
        let one_of = |is_on: bool| match (is_on, is_near) {
            (true, _) => theme.accent,
            (_, true) => theme.text,
            _ => theme.dim.mix(theme.text, 0.3),
        };
        let faint = theme.dim.mix(ground, 0.3);
        let (color_on, wide_on, _) = app.set();
        let Rect { x, y, w, h } = area;
        match thing {
            Thing::Tool(tool) if !glides => {
                let fg = if state.current { theme.accent } else { tool_ink(tool, is_near, theme) };
                canvas.text(x + (w - 1) / 2, y, letter(tool), firm(fg));
            }
            Thing::Sign(_, of) if !glides => {
                canvas.text(x + (w - 1) / 2, y, of.letter(), firm(sign_ink(state, theme).0));
            }
            Thing::Button(act, name) => {
                let is_main = is_main(act);
                let usual = if is_main { theme.accent } else { theme.text };
                let fg = match state.disabled {
                    true => theme.dim,
                    false => canvas.button_ink(is_main, usual),
                };
                let ends = if glides { ["", ""] } else { ["[", "]"] };
                let style = TextStyle { bold: is_main, ..firm(fg) };
                canvas.text(x + 2, y, name, style);
                canvas.text(x, y, ends[0], firm(theme.dim));
                canvas.text(x + w - 1, y, ends[1], firm(theme.dim));
            }
            Thing::Title => {
                let name = cut(&app.title(), w);
                let wide = width::of_text(&name);
                let fg =
                    if app.has_changes() { theme.text } else { theme.dim.mix(theme.text, 0.6) };
                let x = x + (w - wide) / 2;
                canvas.text(x, y, &name, firm(fg));
                if app.has_changes() && w > wide + 3 {
                    canvas.text(x + wide + 1, y, "•", firm(theme.accent));
                }
            }
            Thing::Near => {
                let says = &app.measures()[1];
                let x = x + (w - width::of_text(says)) / 2;
                canvas.text(x, y, says, firm(one_of(false)));
            }
            Thing::Head(says) => {
                let style = TextStyle { bold: true, ..firm(theme.title) };
                canvas.text(x, y, &capital(says), style);
                if says == "layers" {
                    let many = app.history.now.layers.len().to_string();
                    canvas.text(x + 7, y, &many, firm(theme.dim));
                }
            }
            Thing::Font => {
                let says = app.script().font.as_deref().unwrap_or(USUAL);
                canvas.text(x + 2, y, &cut(says, w - 5), firm(theme.text));
                canvas.text(x + w - 3, y, "▾", firm(theme.dim));
            }
            Thing::Blend => {
                let says = capital(blend(app.layer().blend));
                canvas.text(x + 2, y, &cut(&says, w - 5), firm(theme.text));
                canvas.text(x + w - 3, y, "▾", firm(theme.dim));
            }
            Thing::Eye(nth) if !glides => {
                let is_seen = app.history.now.layers.get(nth).is_some_and(|layer| layer.is_seen);
                let of = if is_seen { Draws::Eye } else { Draws::Shut };
                canvas.text(x + 1, y, of.letter(), firm(theme.text));
            }
            Thing::Fold(nth) if !glides || h < LAYER => {
                let of = if app.is_shut(app.id(nth)) { Draws::Closed } else { Draws::Open };
                let fg = if app.chosen == Some(nth) { theme.accent } else { one_of(false) };
                canvas.text(x, y, of.letter(), firm(fg));
            }
            Thing::Layer(nth) => self.write_layer(app, canvas, area, nth),
            Thing::Mask(nth) => {
                let id = app.history.now.layers.get(nth).map_or(0, |layer| layer.id);
                let room = Rect::new(x, y, THUMB - 1, h);
                match app.thumbs.get(id) {
                    Some((_, Some(mask))) if h == LAYER => {
                        canvas.picture(room, mask.id(), room, theme.panel_bg);
                    }
                    _ => {
                        let is_on = app.on_mask && app.chosen == Some(nth);
                        canvas.text(x, y, "mask", firm(one_of(is_on)));
                    }
                }
            }
            Thing::Label(says) => _ = canvas.text(x, y, says, ink(theme.dim)),
            Thing::Color(nth) if !glides => {
                let of = COLORS.get(nth).copied().or(app.own()).map_or(theme.dim, color);
                let says = match color_on == Some(nth) {
                    true => "◉",
                    false if nth < COLORS.len() || app.own().is_some() => "●",
                    false => "○",
                };
                canvas.text(x, y, says, ink(of));
            }
            Thing::Code => {
                let fg = if is_near { theme.accent } else { theme.text };
                canvas.text(x, y, &code(app.shade()), ink(fg));
            }
            Thing::Used(nth) if !glides => {
                if let Some(of) = app.used.get(nth) {
                    canvas.text(x, y, "●", ink(color(*of)));
                }
            }
            Thing::Swatch if !glides => {
                let bg = color(app.shade());
                let style = TextStyle { fg: bg, bg, bold: false };
                let row = " ".repeat(w as usize - 1);
                (y..y + h).for_each(|y| _ = canvas.text(x, y, &row, style));
            }
            Thing::Wheel if !glides => self.write_wheel(canvas, area),
            Thing::Pick if !glides => {
                let says = if app.picks { "stop" } else { "pick" };
                canvas.text(x, y, says, ink(one_of(app.picks)));
            }
            Thing::Wide(nth) if !glides => {
                canvas.text(x, y, ["──", "━━", "▬▬"][nth], ink(one_of(wide_on == Some(nth))));
            }
            Thing::Way(way) => {
                let says = app.subject().ways().map_or("", |ways| ways[usize::from(way)]);
                // in the middle of its pill, and where there is none below what stands above it
                canvas.text(x + i32::from(glides), y, says, ink(one_of(state.current)));
            }
            Thing::By(_)
            | Thing::Ratio(_)
            | Thing::Format(_)
            | Thing::Keeps(_)
            | Thing::Bold
            | Thing::Leans
            | Thing::Stands(_)
            | Thing::Line(_) => {
                let x = if glides { x + free_at(app, thing, area) } else { x };
                let fg = if state.disabled { faint } else { one_of(state.current) };
                canvas.text(x, y, &word(app, thing), ink(fg));
            }
            Thing::Weight => {
                let says = match app.weight.bytes {
                    _ if app.weight.is_busy => "weighing…".into(),
                    Some(bytes) => format!("{} as a {}", heavy(bytes), word_of(app)),
                    None => String::new(),
                };
                canvas.text(x, y, &cut(&says, w), ink(theme.text));
            }
            Thing::Place => {
                let says = app.says_place();
                let x = x + w - width::of_text(&says);
                canvas.text(x, y, &says, ink(theme.dim.mix(theme.text, 0.5)));
            }
            Thing::Curve if !glides => write_curve(app, canvas, area),
            Thing::Tells => _ = canvas.wrapped(x, y, w, &app.tells(), ink(faint), h),
            Thing::Dial(dial) => self.write_dial(app, canvas, area, dial),
            Thing::Small(dial, nth) => {
                let room = Rect::new(x, y, w, h - 1);
                if let Some(picture) = app.small.get(dial, nth) {
                    canvas.picture(room, picture.id(), room, theme.panel_bg);
                }
                let name = match dial {
                    Dial::Look => LOOKS[nth].0,
                    Dial::Filter => FILTERS[nth].1,
                    _ => GROUNDS[nth].0,
                };
                let is_on = app.slid(dial) == nth as i16;
                canvas.text(x, y + h - 1, &cut(name, w), ink(one_of(is_on)));
            }
            Thing::Figures if !glides => {
                canvas.text(x, y, &app.measures()[0], ink(theme.text));
            }
            Thing::Hint if app.picks => {
                let own = app.own().filter(|_| app.picks);
                let says = own.map_or("Click on a colour in the picture.".into(), |[r, g, b]| {
                    format!("Click to take #{r:02x}{g:02x}{b:02x}.")
                });
                canvas.wrapped(x, y, w, &says, ink(theme.text), h);
            }
            Thing::Hint => _ = canvas.wrapped(x, y, w, app.hint(), ink(faint), h),
            _ => {}
        }
    }

    /// The wheel as well as letters can: each is two halves of another colour.
    fn write_wheel(&self, canvas: &mut Canvas<'_>, area: Rect) {
        let (row, ground) = (canvas.units().row, canvas.theme().panel_bg);
        let wheel = Wheel::of(area, row);
        let knobs = wheel.places(self.knobs);
        let half = |x: i32, half: i32| {
            let at = [x as f32 * 2.0 + 1.0, (half as f32 + 0.5) * row / 2.0];
            let of = wheel.seen(at, self.knobs).map_or(ground, color);
            let is_knob =
                |knob: &[f32; 2]| (knob[0] - at[0]).abs() <= 1.0 && (knob[1] - at[1]).abs() <= 1.0;
            let is_light = of.to_rgb().luma() > 140;
            match knobs.iter().any(is_knob) {
                true if is_light => Color::rgb(0, 0, 0),
                true => Color::rgb(255, 255, 255),
                false => of,
            }
        };
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let style = TextStyle { fg: half(x, 2 * y), bg: half(x, 2 * y + 1), bold: false };
                if style.fg != ground || style.bg != ground {
                    canvas.text(x, y, "▀", style);
                }
            }
        }
    }

    fn write_layer(&self, app: &Shots, canvas: &mut Canvas<'_>, area: Rect, nth: usize) {
        let Some(layer) = app.history.now.layers.get(nth) else { return };
        let theme = canvas.theme();
        let ink = |fg: Color| TextStyle { fg, bg: theme.panel_bg, bold: false };
        let is_on = app.active() == nth || app.marked().contains(&layer.id);
        let Rect { x, y, w, h } = area;
        let (large, off) = (h == LAYER, inset(layer));
        let has_thumb = large && !layer.is_group();
        let at = off + if has_thumb { THUMB } else { 0 };
        if large && is_shown(layer) {
            let room = Rect::new(x + off, y, THUMB - 1, h);
            if let Some((own, _)) = app.thumbs.get(layer.id) {
                canvas.picture(room, own.id(), room, theme.panel_bg);
            }
        }
        let fg = match (is_on, app.history.now.is_seen(nth)) {
            (true, _) => theme.accent,
            (_, true) => theme.text,
            _ => theme.dim,
        };
        canvas.text(x + at, y, &cut(&layer.name(), w - at - 1), ink(fg));
        if large {
            let says = about(layer, app.history.now.parts(nth).len() - 1);
            canvas.text(x + at, y + 1, &cut(&says, w - at - 1), ink(theme.dim));
        }
    }

    fn write_dial(&self, app: &Shots, canvas: &mut Canvas<'_>, area: Rect, dial: Dial) {
        let theme = canvas.theme();
        let ground = theme.overlay_ground();
        let ink = |fg: Color| TextStyle {
            fg: fg.faded(ground, 1.0 - self.there),
            bg: theme.panel_bg,
            bold: false,
        };
        let (to, rest) = (app.slid(dial), dial.range()[2]);
        let is_idle = app.is_idle(dial);
        let is_near = self.pointer == Some(Thing::Dial(dial)) || app.holds == Some(dial);
        let fg = match app.at_dial() == Some(dial) {
            _ if is_idle => theme.dim.mix(ground, 0.5),
            true => theme.accent,
            false if is_near => theme.text,
            false => theme.dim,
        };
        canvas.text(area.x, area.y, dial.name(), ink(fg));
        if is_idle {
            return;
        }
        let says = dial.said(to);
        let is_plain = to == rest && !dial.is_hand();
        let fg = if is_plain { theme.dim.mix(ground, 0.3) } else { theme.text };
        canvas.text(area.right() - width::of_text(&says), area.y, &says, ink(fg));
        if !canvas.has_shapes() && !is_bare(area) {
            let [from, end] = track(area);
            let long = end - 1 - from;
            let at = |to: i16| from + (dial.place(to) * (long - 1) as f32).round() as i32;
            let (knob, rest) = (at(to), at(rest));
            for x in from..from + long {
                let is_slid = (rest.min(knob)..=rest.max(knob)).contains(&x) && rest != knob;
                let (says, fg) = match x == knob {
                    true => ("●", theme.accent),
                    false if is_slid => ("━", theme.accent),
                    false => ("─", theme.dim),
                };
                canvas.text(x, area.y, says, ink(fg));
            }
        }
    }
}
