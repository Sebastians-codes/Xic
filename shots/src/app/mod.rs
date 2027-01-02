//! The screen: menus above all, the tools, the picture, and at its side what there is to set and the
//! layers.

mod board;
mod dial;
mod edits;
mod foot;
mod hand;
mod lay;
mod menus;
mod signs;
mod small;
mod stage;
#[cfg(test)]
mod tests;
mod thumbs;
mod tools;
mod touch;
mod typing;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use desk::{News, Title, Wearer};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{App, Cx, Flags, Id, Styled, Ui, View as Look, Widget, WidgetId};
use qxtui::layout::{Direction, Style};
use qxtui::terminal::pictures::Still;
use qxtui::terminal::{Key, KeyEvent, PosixTerminal};
use qxtui::widgets::{Container, MenuBar, Prompt, PromptEvent};
use qxtui::{Color, Point, Size};

use crate::base::{Base, Care};
use crate::deliver;
use crate::draw::Sheet;
use crate::filter::FILTERS;
use crate::history::{Doc, History};
use crate::layers::{Fill, Kind};
use crate::letters::Letters;
use crate::marks::{Mark, What, letters};
use crate::mask::Mask;
use crate::mix::Blend;
use crate::painter::{Lights, STEPS};
use crate::pixels::Rgb;
use crate::save;
use crate::scene::{self, Scene, finished};
use crate::shape::Turn;
use crate::tune::{self, Tune, Tuner};
use crate::view::{Area, At, View, holds};

use board::{BoardView, Said};
use dial::{Bristle, Dial};
use edits::{Merged, New};
use foot::FootView;
use hand::Hand;
use lay::{Plan, Shows, Side};
use menus::Of;
use small::{Made, Small};
use stage::StageView;
use thumbs::{Thumb, Thumbs};
use tools::{MANY, Tool, WAND};
use typing::Typing;

/// What is free around the picture, in pixels: there one can take its corners.
const EDGE: f32 = 16.0;

/// What one draws with. They can be told apart on any picture, and by who sees few colours.
pub const COLORS: [Rgb; 6] =
    [[255, 77, 79], [255, 210, 63], [61, 220, 132], [61, 155, 255], [255, 255, 255], [22, 22, 26]];
/// The one that was taken from the picture comes after them.
const OWN: usize = COLORS.len();
/// How wide lines are, on a picture of a usual size.
pub const WIDES: [f32; 3] = [3.0, 5.0, 9.0];
/// How far beside a mark its double lies, in pixels of the screen.
const BESIDE: f32 = 18.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Take(Tool),
    Color(usize),
    /// Takes the next colour from the picture, or does not after all.
    Pick,
    Wide(usize),
    /// Draws in the other of a tool's two ways, or in the usual one.
    Way(bool),
    /// Chooses a piece of the picture in one of the ways there are.
    By(usize),
    Ratio(usize),
    Turn(Turn),
    Slide(Dial, i16),
    /// Has the light be what this picture wants.
    Auto,
    /// Has a dial, or all of the light, be as it was.
    Rest(Dial),
    Reset,
    /// Shows the picture as it was, and then as it is again.
    LookBack,
    /// Keeps the piece that was cut out and goes on with it.
    Keep,
    /// Copies it and closes.
    Done,
    Copy,
    Save,
    Back,
    Again,
    /// Has what is chosen be gone: that piece of the picture, or else the layer.
    Remove,
    Drop,
    Clear,
    Double,
    /// What can be laid over the picture is there to choose from.
    New,
    Add(New),
    /// Asks for a file to lay on it.
    Ask,
    Paste,
    /// Works on a layer, or on its mask.
    Layer(usize, bool),
    Eye(usize),
    Rename,
    Over(Blend),
    /// Lays a layer over the next one, or below the one before.
    Order(bool),
    Merge,
    MergeAll,
    Mask,
    MaskTurn,
    MaskOn,
    Unmask,
    PickMask,
    PickAll,
    PickNone,
    PickTurn,
    CropPick,
    /// Makes a layer of what is chosen, and may cut it out.
    Carve(bool),
    /// Takes what is chosen into the layer with that number.
    CarryTo(u32),
    Fit,
    Flip(bool),
    /// With or without the panel.
    Panel,
    /// All of the picture in sight, or each of its pixels as one.
    Whole,
    Real,
    Nearer(bool),
    Close,
    Yes,
    No,
}

pub enum Msg {
    Desk(News),
    Act(Act),
    /// Opens a menu there.
    Menu(Of, Point),
    /// What the layer with that number is to be called.
    Named(u32, String),
    /// The file that is to lie on the picture.
    Path(String),
    Placed(Result<(Arc<Base>, String), String>),
    Merged(Merged),
    /// What is chosen now, if all is still as it was when that was looked for.
    Alike(Box<Doc>, Mask),
    Copied(Result<(), String>),
    Saved(Result<PathBuf, String>),
    /// How much there is of each light in what is shown.
    Lights(Box<Lights>),
    /// The small pictures to choose from were made.
    Small(Made, Vec<Still>),
    Thumbs(Vec<(Thumb, Still, Option<Still>)>),
}

/// Where the picture is from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    File(PathBuf),
    /// One of the copies xic keeps.
    Copy(u64),
}

pub struct Shots {
    /// Why there is none is said.
    pub base: Result<Arc<Base>, String>,
    source: Source,
    pub fonts: Option<Arc<Letters>>,
    pub history: History,
    pub tool: Tool,
    /// What is gone on with once a piece was cut out.
    before: Tool,
    /// Which of [`COLORS`], or the one that was taken from the picture.
    color: usize,
    own: Option<Rgb>,
    /// The next colour is taken from the picture, and this is what the pointer is at.
    pub picks: bool,
    spot: Option<Rgb>,
    wide: usize,
    /// Which tools draw in their other way.
    others: [bool; MANY],
    /// Which of a tool's dials the keys slide, and the one that is in the hand.
    pub dial: usize,
    pub holds: Option<Dial>,
    /// What a piece has to be like: which of [`lay::RATIOS`], and whether it stands.
    pub ratio: usize,
    pub stands: bool,
    /// The picture is seen as it was.
    pub looks_back: bool,
    pub lights: Lights,
    /// The light this picture wants.
    pub auto: Tune,
    pub small: Small,
    pub thumbs: Thumbs,
    /// The layer that is worked on, where that is not the picture itself.
    pub chosen: Option<usize>,
    /// It is its mask and not the layer itself.
    pub on_mask: bool,
    /// How many of the layers are out of sight above those that are seen.
    pub first: usize,
    /// How large the brush is, how soft and how strong.
    brush: [i16; 3],
    /// What the wand takes for alike, and how soft the edge is of what is chosen.
    alike: i16,
    edge: i16,
    /// The colour one draws with, by its hue, fullness and lightness.
    tells: [i16; 3],
    /// Which of [`tools::PICKS`].
    pub by: usize,
    /// Where a piece of the picture is to be taken from, and how far that is from where it goes.
    source_at: Option<At>,
    takes: Option<At>,
    /// Where the brush was last, to go on from there.
    dab: Option<At>,
    /// The way around what is being chosen by hand.
    lasso: Vec<At>,
    hand: Option<Hand>,
    pub typing: Option<Typing>,
    /// The pixels there are for the picture.
    room: At,
    pub view: View,
    /// It shows all there is, also when that changes.
    is_whole: bool,
    /// It lies in another way now: nothing glides from how it lay.
    jumps: bool,
    /// What came of the last thing that was asked for, and whether it went wrong.
    pub said: Option<(String, bool)>,
    /// Whether it is asked if all is to be lost.
    pub asks: bool,
    /// What was copied or saved last: until then nothing is lost.
    safe: Doc,
    saved: Option<PathBuf>,
    /// Something is on its way out; and then this is done.
    busy: bool,
    leaves: bool,
    /// What was asked for meanwhile.
    waits: Option<Act>,
    is_closed: bool,
    deliver: deliver::Way,
    fetch: deliver::From,
    wearer: Wearer,
    /// Where everything stands in this window.
    pub plan: Plan,
    pub has_panel: bool,
    /// In a small window, whether that has the layers and not what there is to set.
    pub lists: bool,
    /// The first cell of the picture.
    stage: Point,
    parts: Parts,
}

#[derive(Clone, Copy)]
struct Parts {
    body: Id<Container>,
    menu: Id<MenuBar<Shots>>,
    top: Id<BoardView>,
    tools: Id<BoardView>,
    /// The panel above the picture, and beside it.
    above: Id<BoardView>,
    beside: Id<BoardView>,
    stage: Id<StageView>,
    foot: Id<FootView>,
}

impl Shots {
    /// How large the picture is that was opened.
    pub fn size(&self) -> At {
        self.base.as_ref().map_or([1.0; 2], |base| base.size())
    }

    /// All of it, as it lies now.
    fn all(&self) -> Area {
        [[0.0; 2], self.history.now.shape.size(self.size())]
    }

    /// Lines on a large picture are as wide as they look on a usual one.
    fn unit(&self) -> f32 {
        let [w, h] = self.size();
        (w.max(h) / 1900.0).clamp(1.0, 2.5)
    }

    fn width(&self) -> f32 {
        WIDES[self.wide] * self.unit()
    }

    fn ink(&self) -> Rgb {
        COLORS.get(self.color).copied().or(self.own).unwrap_or(COLORS[0])
    }

    /// The piece that is kept.
    pub fn kept(&self) -> Area {
        scene::kept(self.all(), self.history.now.cut)
    }

    /// What can be in sight: while one cuts, all there was.
    fn seen(&self) -> Area {
        match self.tool {
            Tool::Cut => self.all(),
            _ => scene::outer(self.size(), &self.history.now),
        }
    }

    fn whole(&self) -> View {
        let inner = self.room.map(|side| (side - 2.0 * EDGE).max(1.0));
        let view = View::fitting(self.seen(), inner);
        View { at: view.at.map(|at| at - (EDGE / view.scale).round()), ..view }
    }

    /// Has the view be right where the room, the tool or the piece are others now.
    fn look(&mut self) {
        self.view =
            if self.is_whole { self.whole() } else { self.view.within(self.seen(), self.room) };
    }

    fn has_changes(&self) -> bool {
        !self.history.now.is_like(&self.safe)
    }

    /// Whether a piece was cut out that was not kept yet.
    pub fn is_cutting(&self) -> bool {
        self.tool == Tool::Cut && self.history.now.cut.is_some()
    }

    pub fn mark(&self) -> Option<&Mark> {
        self.history.now.mark(self.chosen?)
    }

    /// What the hand does with the tool, on what it is used right now.
    pub fn hint(&self) -> &'static str {
        match self.tool {
            Tool::Brush if self.on_mask => "On a mask the brush has the layer be seen again.",
            Tool::Eraser if self.on_mask => "On a mask the eraser hides the layer there.",
            Tool::Fade if self.on_mask => "Drag from where the layer is not seen to where it is.",
            Tool::Select if self.by == WAND => {
                "Click on what is alike. Shift adds, Ctrl takes away."
            }
            Tool::Move if self.mark().is_some() => "Drag it, or pull it by its handles.",
            Tool::Move => Tool::Move.hint(),
            _ => self.subject().hint(),
        }
    }

    /// Whether what there is to set is that of the chosen mark.
    pub fn has_mark(&self) -> bool {
        self.mark().is_some_and(|mark| self.subject() == Tool::of(mark))
    }

    /// The gradient or the colour that is chosen.
    pub fn fill(&self) -> Option<Fill> {
        match self.history.now.layers.get(self.chosen?)?.kind {
            Kind::Fill(fill) => Some(fill),
            _ => None,
        }
    }

    /// The filter that is chosen.
    pub fn filter(&self) -> Option<crate::filter::Filter> {
        match self.history.now.layers.get(self.chosen?)?.kind {
            Kind::Filter(filter, _) => Some(filter),
            _ => None,
        }
    }

    /// What there is to set belongs to the chosen mark, or else to the tool.
    pub fn subject(&self) -> Tool {
        match self.mark() {
            Some(mark) if self.tool.draws() || self.tool == Tool::Move => Tool::of(mark),
            None if self.tool == Tool::Move && self.fill().is_some() => Tool::Fade,
            _ => self.tool,
        }
    }

    /// Which colour, width and way it has, where that is one of those that are offered.
    pub fn set(&self) -> (Option<usize>, Option<usize>, bool) {
        let usual = self.others[self.subject() as usize];
        let own = |of: Rgb| {
            let is_own = self.own == Some(of);
            COLORS.iter().position(|color| *color == of).or(is_own.then_some(OWN))
        };
        match (self.mark(), self.fill()) {
            (Some(mark), _) if self.has_mark() => {
                let wide = WIDES.iter().position(|wide| wide * self.unit() == mark.wide);
                (own(mark.color), wide, mark.is_other)
            }
            (_, Some(Fill::Plain(of))) => (own(of), Some(self.wide), usual),
            (_, Some(Fill::Fade(_, [of, _], is_clear))) => (own(of), Some(self.wide), !is_clear),
            _ => (Some(self.color), Some(self.wide), usual),
        }
    }

    /// The colour that stands beside those that are always there.
    pub fn own(&self) -> Option<Rgb> {
        self.spot.filter(|_| self.picks).or(self.own)
    }

    /// What the keys can slide, from the top.
    pub fn dials(&self) -> Vec<Dial> {
        let mut dials = self.subject().dials();
        if let Some(filter) = self.filter().filter(|_| self.tool == Tool::Filter) {
            dials.extend((0..filter.slides().len()).map(|nth| Dial::Set(filter, nth)));
        }
        dials
    }

    /// The dial the keys slide.
    pub fn at_dial(&self) -> Option<Dial> {
        self.dials().get(self.dial).copied()
    }

    /// How far a dial is slid.
    pub fn slid(&self, dial: Dial) -> i16 {
        match dial.is_hand() {
            true => self.slid_in_hand(dial),
            false => dial.of(&self.history.now, self.chosen, self.auto),
        }
    }

    /// Nothing comes of a dial as things are.
    pub fn is_idle(&self, dial: Dial) -> bool {
        dial == Dial::Alike && self.by != WAND || dial.is_idle(&self.history.now, self.chosen)
    }

    pub fn shows(&self) -> Shows {
        Shows {
            tools: Some([self.tool, self.subject()]),
            dial: self.dial,
            filter: self.filter(),
            layers: self.history.now.layers.iter().map(|layer| layer.mask.is_some()).collect(),
            first: self.first,
            lists: self.lists,
        }
    }

    /// What the picture is called.
    pub fn title(&self) -> String {
        match &self.source {
            Source::File(path) => {
                path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into())
            }
            Source::Copy(_) => "copy".into(),
        }
    }

    /// How large what comes of it is, and how near it is looked at.
    pub fn measures(&self) -> [String; 2] {
        let [w, h] = scene::result(self.size(), &self.history.now);
        [format!("{w} × {h}"), format!("{} %", (self.view.scale * 100.0).round())]
    }

    fn take(&mut self, tool: Tool) {
        (self.picks, self.looks_back) = (false, false);
        if tool == self.tool {
            return;
        }
        if self.tool != Tool::Cut {
            self.before = self.tool;
        }
        if [tool, self.tool].iter().any(|tool| matches!(tool, Tool::Cut | Tool::Frame)) {
            self.is_whole = true;
        }
        // what was drawn is let go of by what has nothing to do with it
        let is_by = !tool.draws() && !tool.looks() && tool != Tool::Cut;
        if self.mark().is_some() && !is_by || tool == Tool::Cut || tool == Tool::Frame {
            self.chosen = None;
        }
        if matches!(tool, Tool::Light | Tool::Looks) {
            // the one is chosen that it will change, and not one that has no light
            let now = &self.history.now;
            self.chosen = now.lit(self.chosen).filter(|nth| Some(*nth) != now.photo());
        }
        self.on_mask &= self.chosen.is_some() && (tool.paints() || tool == Tool::Fade);
        (self.tool, self.dial) = (tool, 0);
        if tool == Tool::Select {
            self.choose_by(self.by);
        }
        self.look();
    }

    /// The keys slide how far the wand reaches, and how soft the edge is with all else.
    fn choose_by(&mut self, nth: usize) {
        self.by = nth.min(WAND);
        self.dial = usize::from(self.by != WAND);
    }

    /// Changes the chosen mark, if there is one: a step of its own.
    fn change(&mut self, does: impl FnOnce(&mut Mark)) {
        let Some(nth) = self.chosen.filter(|_| self.mark().is_some()) else { return };
        self.history.step(|doc| _ = doc.mark_mut(nth).map(does));
        self.measure(nth);
    }

    /// Has a text know how large it is.
    fn measure(&mut self, nth: usize) {
        if let (Some(fonts), Some(mark)) = (&self.fonts, self.history.now.mark_mut(nth))
            && let What::Text { says, room, .. } = &mut mark.what
        {
            *room = fonts.room(says, letters(mark.wide));
        }
    }

    fn act(&mut self, ui: &mut Ui<Self>, act: Act) {
        let asked = std::mem::take(&mut self.asks);
        // what is written is there for whatever is done with it
        if !matches!(act, Act::Color(_) | Act::Wide(_) | Act::Way(_) | Act::Pick) {
            self.write_out();
        }
        match act {
            // one after the other, and nothing that was asked for is forgotten
            Act::Done | Act::Copy | Act::Save if self.busy => self.waits = Some(act),
            Act::Take(tool) => self.take(tool),
            Act::Color(OWN) if self.own.is_none() => self.act(ui, Act::Pick),
            Act::Color(nth) => {
                self.color = nth.min(OWN);
                self.picks = false;
                let color = self.ink();
                self.tells = edits::told(color);
                self.recolor(color, false);
            }
            Act::Pick => (self.picks, self.spot) = (!self.picks, None),
            Act::Wide(nth) => {
                self.wide = nth.min(WIDES.len() - 1);
                let wide = self.width();
                self.change(|mark| mark.wide = wide);
            }
            Act::Way(is_other) => {
                self.others[self.subject() as usize] = is_other;
                match self.fill() {
                    Some(Fill::Fade(ends, colors, _)) => {
                        let fill = Fill::Fade(ends, colors, !is_other);
                        self.alter(|layer| layer.kind = Kind::Fill(fill));
                    }
                    _ => self.change(|mark| mark.is_other = is_other),
                }
            }
            Act::By(nth) => {
                self.take(Tool::Select);
                self.choose_by(nth);
            }
            Act::Ratio(nth) => self.fit_ratio(nth),
            Act::Turn(turn) => {
                let of = self.size();
                self.history.step(|doc| doc.lie(of, doc.shape.turned(turn)));
                (self.is_whole, self.jumps) = (true, true);
                self.look();
            }
            Act::Slide(dial, to) => self.slide(dial, to),
            Act::Auto => {
                self.light_up();
                let (auto, nth) = (self.auto, self.chosen);
                self.history.step(|doc| *doc.tune_mut(nth) = auto);
            }
            Act::Rest(dial) => self.slide(dial, dial.range()[2]),
            Act::Reset => {
                let nth = self.chosen;
                self.history.step(|doc| *doc.tune_mut(nth) = Tune::default());
            }
            Act::LookBack => self.looks_back = !self.looks_back,
            Act::Keep => self.take(self.before),
            Act::Done => self.copy(ui, true),
            Act::Copy => self.copy(ui, false),
            Act::Save => self.save(ui),
            Act::Back => self.turn(History::back),
            Act::Again => self.turn(History::again),
            Act::Remove => self.remove(),
            Act::Drop => self.drop_layer(),
            Act::Clear => _ = self.clear_pick(),
            Act::Double => self.double(),
            Act::New => menus::open(ui, self, Of::New, self.stage),
            Act::Add(new) => self.add_new(new),
            Act::Ask => self.ask(ui),
            Act::Paste => self.paste_picture(ui),
            Act::Layer(nth, on_mask) => self.choose(nth, on_mask),
            Act::Eye(nth) => self.see(nth),
            Act::Rename => self.rename(ui),
            Act::Over(blend) => self.over(blend),
            Act::Order(up) => self.order(up),
            Act::Merge => self.merge_down(ui),
            Act::MergeAll => self.merge_all(ui),
            Act::Mask => self.mask(),
            Act::MaskTurn => self.mask_turned(),
            Act::MaskOn => self.mask_is_on(),
            Act::Unmask => self.unmask(),
            Act::PickMask => self.pick_mask(),
            Act::PickAll => self.pick(Some(Mask::plain(true))),
            Act::PickNone => self.pick(None),
            Act::PickTurn => self.pick_turned(),
            Act::CropPick => self.crop_to_pick(),
            Act::Carve(cuts) => _ = self.carve(cuts, None),
            Act::CarryTo(id) => self.carry_to(ui, id),
            Act::Fit => self.fit(),
            Act::Flip(across) => self.flip(across),
            Act::Panel => self.turn_panel(ui),
            Act::Whole => {
                self.is_whole = true;
                self.look();
            }
            Act::Real => {
                let middle = self.room.map(|side| side / 2.0);
                self.nearer(1.0 / self.view.scale, middle);
            }
            Act::Nearer(is_nearer) => {
                let middle = self.room.map(|side| side / 2.0);
                self.nearer(if is_nearer { 1.25 } else { 0.8 }, middle);
            }
            Act::Yes if asked => self.close(ui),
            Act::Close if !self.has_changes() => self.close(ui),
            Act::Close => self.asks = true,
            Act::Yes | Act::No => {}
        }
    }

    /// Slides a dial. What one does with the same dial, one after the other, is one step.
    pub fn slide(&mut self, dial: Dial, to: i16) {
        self.looks_back = false;
        if dial.is_hand() {
            return self.slide_in_hand(dial, to);
        }
        if dial == Dial::Filter && self.filter().is_none() {
            let nth = to.clamp(0, FILTERS.len() as i16 - 1) as usize;
            return self.add_new(New::Filter(FILTERS[nth].0));
        }
        if matches!(dial, Dial::Tune(_) | Dial::Look) {
            self.light_up();
        }
        let (of, auto, chosen) = (self.size(), self.auto, self.chosen);
        // the same dial of another layer is another one
        let kind = dial.kind() + 64 * self.layer().id;
        self.history.step_on(kind, |before, now| dial.slide(before, now, (of, auto), chosen, to));
        self.look();
    }

    /// Slides the dial the keys are at by so much.
    fn slide_by(&mut self, by: i16) {
        if let Some(dial) = self.at_dial() {
            self.slide(dial, self.slid(dial) + by);
        }
    }

    /// Goes to another dial. Small pictures stand in rows, where they are beside the picture.
    fn go_dial(&mut self, by: isize) {
        let many = self.dials().len();
        if many == 1 {
            return self.slide_by(by as i16 * if self.plan.is_wide { 4 } else { 1 });
        }
        self.dial = self.dial.saturating_add_signed(by).min(many - 1);
    }

    fn remove(&mut self) {
        let has_pick = self.history.now.pick.is_some();
        if self.is_cutting() && self.dial == 0 && self.history.now.shape.lean == 0 {
            self.history.step(|doc| doc.cut = None);
            self.look();
        } else if has_pick && self.tool != Tool::Cut && !self.layer().hides() {
            self.clear_pick();
        } else if self.chosen.is_some() {
            self.drop_layer();
        } else if let Some(dial) = self.at_dial().filter(|dial| !dial.is_hand()) {
            self.slide(dial, dial.range()[2]);
        }
    }

    fn drop_layer(&mut self) {
        let nth = self.active();
        if self.history.now.layers.len() == 1 {
            self.said = Some(("It is all there is: there has to be something".into(), true));
            return;
        }
        self.history.step(|doc| _ = doc.layers.remove(nth));
        (self.chosen, self.on_mask) = (None, false);
    }

    /// In a small window the panel has what there is to set, then the layers, and then it is gone.
    fn turn_panel(&mut self, ui: &mut Ui<Self>) {
        (self.has_panel, self.lists) = match (self.plan.is_wide, self.has_panel, self.lists) {
            (true, has, lists) => (!has, lists),
            (false, true, false) => (true, true),
            (false, true, true) => (false, false),
            (false, false, _) => (true, false),
        };
        let Size { w, h } = ui.size();
        self.arrange(ui, [w, h]);
    }

    /// Has each part of the window have its room.
    fn arrange(&mut self, ui: &mut Ui<Self>, [w, h]: [i32; 2]) {
        let plan = Plan::of(w, h, self.has_panel);
        self.plan = plan;
        let Parts { body, menu, top, tools, above, beside, .. } = self.parts;
        let set = |ui: &mut Ui<Self>, id: WidgetId, to: &dyn Fn(&mut Style)| {
            let mut style = ui.style(id).copied().unwrap_or_default();
            let was = style;
            to(&mut style);
            if style != was
                && let Some(own) = ui.style_mut(id)
            {
                *own = style;
            }
        };
        set(ui, body.into(), &|style| {
            style.direction = if plan.is_wide { Direction::Row } else { Direction::Column };
        });
        set(ui, tools.into(), &|style| {
            style.width = plan.is_wide.then_some(plan.tools);
            style.height = (!plan.is_wide).then_some(plan.tools);
        });
        set(ui, above.into(), &|style| style.height = Some(plan.panel));
        set(ui, beside.into(), &|style| style.width = Some(plan.panel));
        // without a picture there is nothing to work with
        let is_none = self.base.is_err();
        ui.set_collapsed(menu, is_none || !plan.has_menu);
        ui.set_collapsed(top, is_none || !plan.has_top);
        ui.set_collapsed(tools, is_none);
        ui.set_collapsed(above, is_none || plan.is_wide || plan.panel == 0);
        ui.set_collapsed(beside, is_none || !plan.is_wide || plan.panel == 0);
    }

    fn rename(&mut self, ui: &mut Ui<Self>) {
        let (id, name) = (self.layer().id, self.layer().name());
        let prompt = Prompt::new("What is it called?", "a name").text(&name).may_be_empty();
        let prompt = ui.open(prompt);
        ui.on(prompt, move |said| match said {
            PromptEvent::Submitted(name) => Some(Msg::Named(id, name)),
            _ => None,
        });
    }

    fn ask(&mut self, ui: &mut Ui<Self>) {
        let prompt = ui.open(Prompt::new("Which picture is to lie on it?", "/the/way/to/it.png"));
        ui.on(prompt, |said| match said {
            PromptEvent::Submitted(path) => Some(Msg::Path(path)),
            _ => None,
        });
    }

    /// The figure that comes after all that are there.
    fn next_number(&self) -> u32 {
        let number = |mark: &Mark| match mark.what {
            What::Number(_, number) => number,
            _ => 0,
        };
        self.history.now.marks().map(number).max().unwrap_or(0) + 1
    }

    /// The colour that is seen at a place of the picture.
    fn color_at(&self, at: At) -> Option<Rgb> {
        let base = self.base.as_ref().ok()?;
        let doc = if self.looks_back { self.history.now.bare() } else { self.history.now.clone() };
        if !holds(self.all(), at) {
            return None;
        }
        let mut one = [0];
        let view = View { scale: 1.0, at };
        let sheet = &mut Sheet { w: 1, h: 1, of: &mut one };
        if doc.shape.is_plain() {
            let scene = Scene { base, doc: &doc, fonts: self.fonts.as_deref() };
            scene.lay_all(sheet, view, Care::Quick);
        } else {
            // to have all of it lie another way takes too long for one place
            sheet.of[0] = base.pixel(doc.shape.source(base.size(), at));
            if let Some(tuner) = Tuner::new(doc.tune) {
                tuner.lay(sheet, self.kept().map(|corner| view.shown(corner)));
            }
        }
        let [_, rgb @ ..] = one[0].to_be_bytes();
        Some(rgb)
    }

    fn turn(&mut self, way: fn(&mut History) -> bool) {
        self.hand = None;
        let was = self.history.now.shape;
        let id = self.chosen.map(|_| self.layer().id);
        if way(&mut self.history) {
            self.chosen = id.and_then(|id| self.history.now.nth(id));
            self.on_mask &= self.chosen.is_some() && self.layer().mask.is_some();
            self.jumps = self.history.now.shape != was;
            self.look();
        }
    }

    fn close(&mut self, ui: &mut Ui<Self>) {
        self.is_closed = true;
        ui.quit();
    }

    fn copy(&mut self, ui: &mut Ui<Self>, leaves: bool) {
        let Ok(base) = &self.base else { return };
        let (base, fonts, doc) = (Arc::clone(base), self.fonts.clone(), self.history.now.clone());
        (self.busy, self.leaves) = (true, leaves);
        self.safe = doc.clone();
        let way = Arc::clone(&self.deliver);
        ui.spawn(move |_| {
            let png = finished(&base, &doc, fonts.as_deref()).png();
            Msg::Copied(png.ok_or_else(|| "it has no pixels".to_owned()).and_then(|png| way(png)))
        });
    }

    fn save(&mut self, ui: &mut Ui<Self>) {
        let Ok(base) = &self.base else { return };
        let (base, fonts, doc) = (Arc::clone(base), self.fonts.clone(), self.history.now.clone());
        self.busy = true;
        self.safe = doc.clone();
        let (source, saved) = (self.source.clone(), self.saved.clone());
        ui.spawn(move |_| {
            let save = || {
                let of = match source {
                    Source::File(path) => path,
                    Source::Copy(_) => {
                        let folder = save::folder(|name| std::env::var(name).ok());
                        let folder = folder.ok_or_else(|| io::Error::other("there is no home"))?;
                        std::fs::create_dir_all(&folder)?;
                        folder.join("copy.png")
                    }
                };
                let made = finished(&base, &doc, fonts.as_deref());
                let (bytes, ending) = save::packed(&made, &of)?;
                match saved.filter(|saved| saved.extension().is_some_and(|was| was == ending)) {
                    Some(saved) => save::again(&saved, &bytes).map(|()| saved),
                    None => save::beside(&of, ending, &bytes),
                }
            };
            Msg::Saved(save().map_err(|why: io::Error| why.to_string()))
        });
    }

    /// Goes some pixels with the chosen layer, or along the picture.
    fn nudge(&mut self, by: At) {
        if self.chosen.is_some() && self.layer().is_free() {
            self.history.begin();
            self.carry(by);
            self.history.settle();
            return;
        }
        let at = [0, 1].map(|side| self.view.at[side] + by[side] * 40.0 / self.view.scale);
        self.is_whole = false;
        self.view = View { at, ..self.view };
        self.look();
    }

    /// An arrow goes that way, `far` or just a step.
    fn arrow(&mut self, [x, y]: [i8; 2], far: bool) {
        let by = if far { 10 } else { 1 };
        let slides = !self.tool.draws() && self.tool != Tool::Move && !self.dials().is_empty();
        match (slides, x, y) {
            (true, 0, y) => self.go_dial(y.into()),
            (true, x, _) => self.slide_by(i16::from(x) * by),
            (false, x, y) => self.nudge([x, y].map(|v| f32::from(v) * f32::from(by))),
        }
    }

    fn key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        self.said = None;
        if self.asks {
            let yes = key.key == Key::Enter || key.ch == 'y';
            self.act(ui, if yes { Act::Yes } else { Act::No });
            return true;
        }
        let way = match key.key {
            Key::Left => Some([-1, 0]),
            Key::Right => Some([1, 0]),
            Key::Up => Some([0, -1]),
            Key::Down => Some([0, 1]),
            _ => None,
        };
        let act = match key.key {
            _ if key.is_ctrl('z') && key.shift || key.is_ctrl('y') => Act::Again,
            _ if key.is_ctrl('z') => Act::Back,
            _ if key.is_ctrl('c') => Act::Copy,
            _ if key.is_ctrl('s') => Act::Save,
            _ if key.is_ctrl('q') => Act::Close,
            _ if self.typing.is_none() && key.ctrl && key.key == Key::Char => {
                match self.letter_with(bare(key), key.shift) {
                    Some(act) => act,
                    None => return false,
                }
            }
            _ if self.typing.is_some() && key.is_ctrl('v') => {
                if let Some(text) = ui.read_clipboard() {
                    self.write(&text);
                }
                return true;
            }
            _ if self.typing.is_some() => return self.type_key(key),
            _ if let Some(way) = way => {
                self.arrow(way, key.shift);
                return true;
            }
            Key::Escape if self.picks => Act::Pick,
            Key::Escape if self.looks_back => Act::LookBack,
            Key::Enter if self.is_cutting() => Act::Keep,
            Key::Enter => Act::Done,
            Key::Delete | Key::Backspace => Act::Remove,
            Key::Tab => Act::Panel,
            Key::F2 => Act::Rename,
            Key::Escape if self.hand.is_some() => {
                self.let_it_be();
                return true;
            }
            Key::Escape if self.history.now.pick.is_some() => Act::PickNone,
            Key::Escape if self.chosen.is_some() => {
                (self.chosen, self.on_mask) = (None, false);
                return true;
            }
            Key::Escape => Act::Close,
            Key::Char if !key.ctrl && !key.alt => match self.letter(key.ch) {
                Some(act) => act,
                None => return false,
            },
            _ => return false,
        };
        self.act(ui, act);
        true
    }

    /// What a letter does where nobody writes.
    fn letter(&self, letter: char) -> Option<Act> {
        let (_, wide, is_other) = self.set();
        let wide = wide.unwrap_or(self.wide);
        Some(match letter {
            'f' if self.subject().ways().is_some() => Act::Way(!is_other),
            'i' if self.subject().has_ink() => Act::Pick,
            'y' => Act::LookBack,
            'w' => Act::By(WAND),
            '0' => Act::Whole,
            '+' | '=' | '-' if self.tool.paints() => {
                let size = Dial::Brush(Bristle::Size);
                let now = self.slid(size);
                let by = (now / 5).max(1);
                Act::Slide(size, if letter == '-' { now - by } else { now + by })
            }
            '+' | '=' => Act::Wide(wide + 1),
            '-' => Act::Wide(wide.saturating_sub(1)),
            '[' => Act::Order(false),
            ']' => Act::Order(true),
            '1'..='9' => {
                let nth = letter as usize - '1' as usize;
                match (self.tool, self.at_dial()) {
                    (Tool::Cut, _) if nth < lay::RATIOS.len() => Act::Ratio(nth),
                    (Tool::Looks, _) if nth < tune::LOOKS.len() => {
                        Act::Slide(Dial::Look, nth as i16)
                    }
                    (Tool::Frame, _) if nth < crate::stand::GROUNDS.len() => {
                        Act::Slide(Dial::Ground, nth as i16)
                    }
                    (_, _) if nth <= OWN && self.subject().has_ink() => Act::Color(nth),
                    _ => return None,
                }
            }
            letter => Act::Take(Tool::by_key(letter)?),
        })
    }

    /// What one does together with Ctrl.
    fn letter_with(&self, letter: char, shift: bool) -> Option<Act> {
        Some(match (letter, shift) {
            ('v', _) => Act::Paste,
            ('j', true) => Act::Carve(true),
            ('j', false) | ('d', _) => Act::Double,
            ('e', true) => Act::MergeAll,
            ('e', false) => Act::Merge,
            ('a', true) => Act::PickNone,
            ('a', false) => Act::PickAll,
            ('i', _) => Act::PickTurn,
            ('+' | '=', _) => Act::Nearer(true),
            ('-', _) => Act::Nearer(false),
            _ => return None,
        })
    }

    fn repaint(&self, ui: &mut Ui<Self>) {
        let Parts { top, tools, above, beside, stage, foot, .. } = self.parts;
        for board in [top, tools, above, beside] {
            ui.invalidate(board);
        }
        ui.invalidate(stage);
        ui.invalidate(foot);
    }

    /// Does what was asked for while something was on its way out. Where that went wrong it is to be
    /// read, and not to go by.
    fn go_on(&mut self, ui: &mut Ui<Self>, is_done: bool) {
        if let Some(act) = self.waits.take().filter(|_| is_done) {
            self.act(ui, act);
        }
    }

    /// What was to be kept is not, so that it is asked for before it is lost.
    fn failed(&mut self, why: String) {
        self.said = Some((why, true));
        self.safe = Doc::default();
        self.leaves = false;
    }
}

impl App for Shots {
    type Msg = Msg;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Desk(news) => self.wearer.take(ui, news, Msg::Desk),
            Msg::Act(act) => {
                self.said = None;
                self.act(ui, act);
            }
            Msg::Lights(lights) => self.lights = *lights,
            Msg::Small(made, of) => self.small.take(ui, made, of),
            Msg::Thumbs(of) => self.thumbs.take(ui, of),
            Msg::Menu(of, at) => menus::open(ui, self, of, at),
            Msg::Named(id, name) => {
                let name = Some(name.trim().to_owned()).filter(|name| !name.is_empty());
                self.history.step(|doc| {
                    if let Some(layer) = doc.layers.iter_mut().find(|layer| layer.id == id) {
                        layer.name = name;
                    }
                });
            }
            Msg::Path(path) => self.place_file(ui, at_home(path.trim(), std::env::home_dir())),
            Msg::Placed(of) => self.place(of),
            Msg::Merged(of) => self.has_merged(of),
            Msg::Alike(doc, pick) => {
                if self.history.now == *doc {
                    self.pick(Some(pick));
                }
            }
            Msg::Copied(done) => {
                self.busy = false;
                let is_done = done.is_ok();
                match done {
                    Ok(()) if self.leaves => self.close(ui),
                    Ok(()) => self.said = Some(("Copied".into(), false)),
                    Err(why) => self.failed(format!("Not copied: {why}")),
                }
                self.go_on(ui, is_done);
            }
            Msg::Saved(done) => {
                self.busy = false;
                let is_done = done.is_ok();
                match done {
                    Ok(path) => {
                        let home = std::env::home_dir();
                        let told = save::told(&path, home.as_deref());
                        self.said = Some((format!("Saved as {told}"), false));
                        self.saved = Some(path);
                    }
                    Err(why) => self.failed(format!("Not saved: {why}")),
                }
                self.go_on(ui, is_done);
            }
        }
        self.repaint(ui);
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        // an open menu or a question has the keys
        if ui.overlay_count() > 0 {
            return false;
        }
        let taken = self.key(ui, key);
        self.repaint(ui);
        taken
    }
}

/// The letter of a key that is held with Ctrl: some terminals make a sign of its own of the two.
fn bare(key: &KeyEvent) -> char {
    match u8::try_from(key.ch) {
        Ok(ch @ 1..=26) => char::from(ch | 0x60),
        _ => key.ch.to_ascii_lowercase(),
    }
}

/// What everything stands on.
struct Page;

impl Styled for Page {}

impl Widget<Shots> for Page {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { fits_children: true, ..Flags::default() }
    }

    fn fit(&mut self, cx: &mut Cx<'_, Shots, ()>) {
        let rect = cx.ui.rect();
        cx.app.arrange(&mut cx.ui, [rect.w, rect.h]);
    }

    fn paint(&mut self, _cx: &Look<'_, Shots>, _canvas: &mut Canvas<'_>) {}
}

/// What somebody wrote as the way to a file: `~` is the home folder.
fn at_home(path: &str, home: Option<PathBuf>) -> PathBuf {
    match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => path.into(),
    }
}

pub fn build(
    ui: &mut Ui<Shots>,
    (source, base): (Source, Result<Base, String>),
    (deliver, fetch): (deliver::Way, deliver::From),
) -> Shots {
    ui.set_theme(Theme::very_vague());
    let column = |style: &mut Style| style.direction = Direction::Column;
    let page = ui.root(Page.styled(column));
    let menu = ui.add(page, menus::bar());
    let top = ui.add(page, BoardView::new(Side::Top).height(1));
    let body = ui.add(page, Container::row().grow(1.0));
    let tools = ui.add(body, BoardView::new(Side::Tools));
    let above = ui.add(body, BoardView::new(Side::Panel));
    let stage = ui.add(body, StageView::default().grow(1.0));
    let beside = ui.add(body, BoardView::new(Side::Panel));
    let foot = ui.add(page, FootView::default().height(1));
    for board in [top, tools, above, beside] {
        ui.on(board, |said| {
            Some(match said {
                Said::Act(act) => Msg::Act(act),
                Said::Menu(of, at) => Msg::Menu(of, at),
            })
        });
    }
    ui.on(foot, |act| Some(Msg::Act(act)));
    ui.focus(stage);
    // typed as keys, a line's end would end the text, and what follows would take tools
    ui.paste_into_inputs(true);
    // other pictures are laid on this one by dropping them there
    ui.accept_drops(true);
    Shots {
        auto: base.as_ref().map_or_else(|_| Tune::default(), |base| tune::auto(base.small())),
        base: base.map(Arc::new),
        source,
        fonts: Letters::find().map(Arc::new),
        history: History::default(),
        tool: Tool::Arrow,
        before: Tool::Arrow,
        color: 0,
        own: None,
        picks: false,
        spot: None,
        wide: 1,
        others: [false; MANY],
        dial: 0,
        holds: None,
        ratio: 0,
        stands: false,
        looks_back: false,
        lights: [[0.0; STEPS]; 3],
        small: Small::default(),
        thumbs: Thumbs::default(),
        chosen: None,
        on_mask: false,
        first: 0,
        brush: [Bristle::Size, Bristle::Soft, Bristle::Much].map(|of| Dial::Brush(of).range()[2]),
        alike: Dial::Alike.range()[2],
        edge: 0,
        tells: edits::told(COLORS[0]),
        by: 0,
        source_at: None,
        takes: None,
        dab: None,
        lasso: Vec::new(),
        hand: None,
        typing: None,
        room: [0.0; 2],
        view: View::PLAIN,
        is_whole: true,
        jumps: false,
        said: None,
        asks: false,
        safe: Doc::default(),
        saved: None,
        busy: false,
        leaves: false,
        waits: None,
        is_closed: false,
        deliver,
        fetch,
        wearer: Wearer::default(),
        plan: Plan::default(),
        has_panel: true,
        lists: false,
        stage: Point::default(),
        parts: Parts { body, menu, top, tools, above, beside, stage, foot },
    }
}

/// The pixels of so many cells; of a size that is usual where a terminal says none.
fn pixels(cells: Size, cell: Size) -> Size {
    let cell = if cell.w > 0 && cell.h > 0 { cell } else { Size::new(10, 20) };
    Size::new(cells.w * cell.w, cells.h * cell.h)
}

/// Runs it on this terminal. Without an `accent` it takes the desktop's, if that has one to tell.
pub fn run(picture: (Source, Result<Base, String>), accent: Option<Color>) -> io::Result<()> {
    let title = Title::new("shots")?;
    let mut ui = Ui::new(80, 24);
    ui.connect(PosixTerminal::new()?)?;
    let mut app = build(&mut ui, picture, (Arc::new(deliver::copy), Arc::new(deliver::pasted)));
    match accent {
        Some(accent) => ui.sender().post(Msg::Desk(News::Shade((accent, None)))),
        None => desk::follow(&ui, &title, Msg::Desk)?,
    }
    ui.run(&mut app);
    Ok(())
}
