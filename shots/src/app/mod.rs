//! The screen: the tools at the top, the picture below them, and what can be done with it at the
//! foot.

mod bar;
mod foot;
mod hand;
mod stage;
#[cfg(test)]
mod tests;
mod typing;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use desk::{News, Title, Wearer};
use qxtui::core::theme::Theme;
use qxtui::core::{App, Id, Styled, Ui};
use qxtui::layout::Direction;
use qxtui::terminal::{Key, KeyEvent, PosixTerminal};
use qxtui::widgets::Container;
use qxtui::{Color, Size};

use crate::deliver;
use crate::history::{Doc, History};
use crate::letters::Letters;
use crate::marks::{What, letters};
use crate::pixels::Rgb;
use crate::save;
use crate::scene::{Base, finished, kept};
use crate::view::{Area, At, View, sides};

use bar::BarView;
use foot::FootView;
use hand::Hand;
use stage::StageView;
use typing::Typing;

/// What is free around the picture, in pixels: there one can take its corners.
const EDGE: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Cut,
    Arrow,
    Box,
    Pen,
    Marker,
    Text,
    Blur,
}

impl Tool {
    /// Each with its name and which letter of that is its key.
    pub const ALL: [(Tool, &str, usize); 7] = [
        (Tool::Cut, "cut", 0),
        (Tool::Arrow, "arrow", 0),
        (Tool::Box, "box", 0),
        (Tool::Pen, "pen", 0),
        (Tool::Marker, "marker", 0),
        (Tool::Text, "text", 0),
        (Tool::Blur, "blur", 1),
    ];

    fn by_key(key: char) -> Option<Tool> {
        let has = |(_, name, nth): &&(Tool, &str, usize)| name.chars().nth(*nth) == Some(key);
        Tool::ALL.iter().find(has).map(|(tool, ..)| *tool)
    }
}

/// What one draws with. They can be told apart on any picture, and by who sees few colours.
pub const COLORS: [Rgb; 6] =
    [[255, 77, 79], [255, 210, 63], [61, 220, 132], [61, 155, 255], [255, 255, 255], [22, 22, 26]];
/// How wide lines are, on a picture of a usual size.
pub const WIDES: [f32; 3] = [3.0, 5.0, 9.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Take(Tool),
    Color(usize),
    Wide(usize),
    /// Boxes hide what is in them, or not.
    Full,
    /// Keeps the piece that was cut out and goes on with it.
    Keep,
    /// Copies it and closes.
    Done,
    Copy,
    Save,
    Back,
    Again,
    Remove,
    /// All of the picture in sight.
    Whole,
    Close,
    Yes,
    No,
}

pub enum Msg {
    Desk(News),
    Act(Act),
    Copied(Result<(), String>),
    Saved(Result<PathBuf, String>),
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
    pub color: usize,
    pub wide: usize,
    pub is_full: bool,
    /// The mark that is changed by what is chosen next.
    pub chosen: Option<usize>,
    hand: Option<Hand>,
    pub typing: Option<Typing>,
    /// The pixels there are for the picture.
    room: At,
    pub view: View,
    /// It shows all there is, also when that changes.
    is_whole: bool,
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
    is_closed: bool,
    deliver: deliver::Way,
    wearer: Wearer,
    parts: Parts,
}

#[derive(Clone, Copy)]
struct Parts {
    bar: Id<BarView>,
    stage: Id<StageView>,
    foot: Id<FootView>,
}

impl Shots {
    /// Lines on a large picture are as wide as they look on a usual one.
    fn unit(&self) -> f32 {
        let long = self.base.as_ref().map_or([0.0; 2], |base| sides(base.area()));
        (long[0].max(long[1]) / 1900.0).clamp(1.0, 2.5)
    }

    fn width(&self) -> f32 {
        WIDES[self.wide] * self.unit()
    }

    /// The piece that is kept.
    pub fn kept(&self) -> Area {
        self.base.as_ref().map_or([[0.0; 2], [1.0; 2]], |base| kept(base, self.history.now.cut))
    }

    /// What can be in sight: while one cuts, all there was.
    fn seen(&self) -> Area {
        match &self.base {
            Ok(base) if self.tool == Tool::Cut => base.area(),
            _ => self.kept(),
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
        self.history.now != self.safe
    }

    /// Whether a piece was cut out that was not kept yet.
    pub fn is_cutting(&self) -> bool {
        self.tool == Tool::Cut && self.history.now.cut.is_some()
    }

    fn take(&mut self, tool: Tool) {
        if tool == self.tool {
            return;
        }
        if self.tool != Tool::Cut {
            self.before = self.tool;
        }
        if tool == Tool::Cut || self.tool == Tool::Cut {
            self.is_whole = true;
        }
        self.tool = tool;
        self.chosen = None;
        self.look();
    }

    /// Changes the chosen mark, if there is one: a step of its own.
    fn change(&mut self, does: impl FnOnce(&mut crate::marks::Mark)) {
        if let Some(nth) = self.chosen {
            self.history.step(|doc| {
                if let Some(mark) = doc.marks.get_mut(nth) {
                    does(mark);
                }
            });
            self.measure(nth);
        }
    }

    /// Has a text know how large it is.
    fn measure(&mut self, nth: usize) {
        if let (Some(fonts), Some(mark)) = (&self.fonts, self.history.now.marks.get_mut(nth))
            && let What::Text { says, room, .. } = &mut mark.what
        {
            *room = fonts.room(says, letters(mark.wide));
        }
    }

    fn act(&mut self, ui: &mut Ui<Self>, act: Act) {
        let asked = std::mem::take(&mut self.asks);
        // what is written is there for whatever is done with it
        if !matches!(act, Act::Color(_) | Act::Wide(_)) {
            self.write_out();
        }
        match act {
            Act::Take(tool) => self.take(tool),
            Act::Color(nth) => {
                self.color = nth.min(COLORS.len() - 1);
                let color = COLORS[self.color];
                self.change(|mark| mark.color = color);
            }
            Act::Wide(nth) => {
                self.wide = nth.min(WIDES.len() - 1);
                let wide = self.width();
                self.change(|mark| mark.wide = wide);
            }
            Act::Full => {
                self.is_full = !self.is_full;
                let full = self.is_full;
                self.change(|mark| {
                    if let What::Box { is_full, .. } = &mut mark.what {
                        *is_full = full;
                    }
                });
            }
            Act::Keep => self.take(self.before),
            Act::Done => self.copy(ui, true),
            Act::Copy => self.copy(ui, false),
            Act::Save => self.save(ui),
            Act::Back => self.turn(History::back),
            Act::Again => self.turn(History::again),
            Act::Remove => {
                if let Some(nth) = self.chosen.take() {
                    self.history.step(|doc| _ = doc.marks.remove(nth));
                }
            }
            Act::Whole => {
                self.is_whole = true;
                self.look();
            }
            Act::Yes if asked => self.close(ui),
            Act::Close if !self.has_changes() => self.close(ui),
            Act::Close => self.asks = true,
            Act::Yes | Act::No => {}
        }
    }

    fn turn(&mut self, way: fn(&mut History) -> bool) {
        self.hand = None;
        if way(&mut self.history) {
            self.chosen = None;
            self.look();
        }
    }

    fn close(&mut self, ui: &mut Ui<Self>) {
        self.is_closed = true;
        ui.quit();
    }

    fn copy(&mut self, ui: &mut Ui<Self>, leaves: bool) {
        let (Ok(base), false) = (&self.base, self.busy) else { return };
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
        let (Ok(base), false) = (&self.base, self.busy) else { return };
        let (base, fonts, doc) = (Arc::clone(base), self.fonts.clone(), self.history.now.clone());
        self.busy = true;
        self.safe = doc.clone();
        let (source, saved) = (self.source.clone(), self.saved.clone());
        ui.spawn(move |_| {
            let save = || {
                let png = finished(&base, &doc, fonts.as_deref()).png();
                let png = png.ok_or(io::ErrorKind::InvalidInput)?;
                if let Some(saved) = saved {
                    return save::again(&saved, &png).map(|()| saved);
                }
                let beside = match source {
                    Source::File(path) => path,
                    Source::Copy(_) => {
                        let folder = save::folder(|name| std::env::var(name).ok());
                        let folder = folder.ok_or_else(|| io::Error::other("there is no home"))?;
                        std::fs::create_dir_all(&folder)?;
                        folder.join("copy.png")
                    }
                };
                save::beside(&beside, &png)
            };
            Msg::Saved(save().map_err(|why: io::Error| why.to_string()))
        });
    }

    /// Goes some pixels with the chosen mark, or along the picture.
    fn nudge(&mut self, by: At) {
        if self.chosen.is_some() {
            return self.change(|mark| mark.shift(by));
        }
        let at = [0, 1].map(|side| self.view.at[side] + by[side] * 40.0 / self.view.scale);
        self.is_whole = false;
        self.view = View { at, ..self.view };
        self.look();
    }

    fn key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        self.said = None;
        if self.asks {
            let yes = key.key == Key::Enter || key.ch == 'y';
            self.act(ui, if yes { Act::Yes } else { Act::No });
            return true;
        }
        let far = if key.shift { 10.0 } else { 1.0 };
        let act = match key.key {
            _ if key.is_ctrl('z') && key.shift || key.is_ctrl('y') => Act::Again,
            _ if key.is_ctrl('z') => Act::Back,
            _ if key.is_ctrl('c') => Act::Copy,
            _ if key.is_ctrl('s') => Act::Save,
            _ if key.is_ctrl('q') => Act::Close,
            _ if self.typing.is_some() && key.is_ctrl('v') => {
                if let Some(text) = ui.read_clipboard() {
                    self.write(&text);
                }
                return true;
            }
            _ if self.typing.is_some() => return self.type_key(key),
            Key::Enter if self.is_cutting() => Act::Keep,
            Key::Enter => Act::Done,
            Key::Delete | Key::Backspace => Act::Remove,
            Key::Escape if self.hand.is_some() => {
                self.let_it_be();
                return true;
            }
            Key::Escape if self.chosen.is_some() => {
                self.chosen = None;
                return true;
            }
            Key::Escape => Act::Close,
            Key::Left => return self.nudged([-far, 0.0]),
            Key::Right => return self.nudged([far, 0.0]),
            Key::Up => return self.nudged([0.0, -far]),
            Key::Down => return self.nudged([0.0, far]),
            Key::Char if !key.ctrl && !key.alt => match key.ch {
                'f' => Act::Full,
                '0' => Act::Whole,
                '+' | '=' => Act::Wide(self.wide + 1),
                '-' => Act::Wide(self.wide.saturating_sub(1)),
                '1'..='6' => Act::Color(key.ch as usize - '1' as usize),
                letter => match Tool::by_key(letter) {
                    Some(tool) => Act::Take(tool),
                    None => return false,
                },
            },
            _ => return false,
        };
        self.act(ui, act);
        true
    }

    fn nudged(&mut self, by: At) -> bool {
        self.nudge(by);
        true
    }

    fn repaint(&self, ui: &mut Ui<Self>) {
        ui.invalidate(self.parts.bar);
        ui.invalidate(self.parts.stage);
        ui.invalidate(self.parts.foot);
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
            Msg::Copied(done) => {
                self.busy = false;
                match done {
                    Ok(()) if self.leaves => self.close(ui),
                    Ok(()) => self.said = Some(("Copied".into(), false)),
                    Err(why) => self.failed(format!("Not copied: {why}")),
                }
            }
            Msg::Saved(done) => {
                self.busy = false;
                match done {
                    Ok(path) => {
                        let home = std::env::home_dir();
                        let told = save::told(&path, home.as_deref());
                        self.said = Some((format!("Saved as {told}"), false));
                        self.saved = Some(path);
                    }
                    Err(why) => self.failed(format!("Not saved: {why}")),
                }
            }
        }
        self.repaint(ui);
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let taken = self.key(ui, key);
        self.repaint(ui);
        taken
    }
}

impl Shots {
    /// What was to be kept is not, so that it is asked for before it is lost.
    fn failed(&mut self, why: String) {
        self.said = Some((why, true));
        self.safe = Doc::default();
        self.leaves = false;
    }
}

pub fn build(
    ui: &mut Ui<Shots>,
    (source, base): (Source, Result<Base, String>),
    deliver: deliver::Way,
) -> Shots {
    ui.set_theme(Theme::very_vague());
    let page = ui.root(Container::row().styled(|style| style.direction = Direction::Column));
    let bar = ui.add(page, BarView::default().height(2));
    let stage = ui.add(page, StageView::default().grow(1.0));
    let foot = ui.add(page, FootView::default().height(1));
    ui.on(bar, |act| Some(Msg::Act(act)));
    ui.on(foot, |act| Some(Msg::Act(act)));
    ui.focus(stage);
    // typed as keys, a line's end would end the text, and what follows would take tools
    ui.paste_into_inputs(true);
    Shots {
        base: base.map(Arc::new),
        source,
        fonts: Letters::find().map(Arc::new),
        history: History::default(),
        tool: Tool::Arrow,
        before: Tool::Arrow,
        color: 0,
        wide: 1,
        is_full: false,
        chosen: None,
        hand: None,
        typing: None,
        room: [0.0; 2],
        view: View::PLAIN,
        is_whole: true,
        said: None,
        asks: false,
        safe: Doc::default(),
        saved: None,
        busy: false,
        leaves: false,
        is_closed: false,
        deliver,
        wearer: Wearer::default(),
        parts: Parts { bar, stage, foot },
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
    let mut app = build(&mut ui, picture, Arc::new(deliver::copy));
    match accent {
        Some(accent) => ui.sender().post(Msg::Desk(News::Shade((accent, None)))),
        None => desk::follow(&ui, &title, Msg::Desk)?,
    }
    ui.run(&mut app);
    Ok(())
}
