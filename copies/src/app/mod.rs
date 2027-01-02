//! The screen: what is typed at the top, the copies below it, and the chosen one whole beside them.

mod find;
mod foot;
mod list;
mod look;
#[cfg(test)]
mod tests;
mod whole;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use desk::copies::{self, Ask, Kind, Told};
use desk::{News, Title, Wearer};
use qxtui::core::canvas::{Canvas, Part, PartState};
use qxtui::core::theme::Theme;
use qxtui::core::{App, Cx, Flags, Id, Picture, Styled, Ui, View, Widget, WidgetId};
use qxtui::layout::{Direction, Style};
use qxtui::render::TextStyle;
use qxtui::terminal::pictures::Still;
use qxtui::terminal::{Key, KeyEvent, PosixTerminal};
use qxtui::widgets::Container;
use qxtui::{Color, Rect, Size};

use crate::item::{Family, Item};
use crate::picture::{self, Pixels};
use crate::shelf::{self, Shelf};
use crate::words::since_when;

use find::FindView;
use foot::Act;
use list::ListView;
use whole::WholeView;

/// From this width on the chosen one is beside the list, else below it.
const BESIDE: i32 = 72;
/// Rows a window needs to have both below each other.
const BELOW: i32 = 14;
/// The rows of a picture in the list, and the columns.
pub const PICTURE: Size = Size { w: 10, h: 3 };
/// The rows a heading has in the list, and the one it is on is the last of them.
const HEADING: i32 = 2;
/// How round the corners of a picture are, by the height of a cell.
const ROUND: f32 = 0.3;
/// Of a longer text only so much is fetched for it to be found, and so much is shown.
const SEARCHED: usize = 1 << 20;
const SHOWN: usize = 256 << 10;
/// How often it is looked whether somebody keeps the copies, where nobody did.
const AGAIN: Duration = Duration::from_secs(1);
/// How often the times in the list are said anew.
const LATER: Duration = Duration::from_secs(15);

/// Takes what is asked to the keeper. An error is that it is gone.
type Courier = Box<dyn FnMut(Ask) -> io::Result<()> + Send>;

pub enum Msg {
    Desk(News),
    /// The keeper is there, or there again: what was known of its copies is not true any more.
    Met(Courier),
    Alone(Alone),
    Told(Told),
    /// A picture was made as small as it is shown, or can't be.
    Small(u64, Option<Still>),
    /// For that room, and it takes so many cells of it.
    Large(u64, Size, Size, Still),
    /// The terminal has it.
    SmallThere(u64, Picture),
    LargeThere(Large),
    Act(Act),
    Later,
}

/// Why there is nobody to ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alone {
    /// There is no xic here.
    NoDesktop,
    /// There is, and it keeps none.
    NoKeeper,
}

/// The chosen picture, as it is shown.
pub struct Large {
    pub id: u64,
    pub picture: Picture,
    /// The cells it was made for, and the room there was for it.
    pub cells: Size,
    pub room: Size,
}

/// What is asked before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    ForgetAll,
}

/// One of the copies that are found, and where it lies in the list.
#[derive(Clone, Copy)]
pub struct Line<'a> {
    pub item: &'a Item,
    /// Its first row of cells.
    pub at: i32,
    pub rows: i32,
    /// What stands above it.
    pub heading: Option<&'static str>,
}

impl Line<'_> {
    /// Its first row, or that of what stands above it.
    pub fn top(&self) -> i32 {
        self.at - if self.heading.is_some() { HEADING } else { 0 }
    }

    pub fn foot(&self) -> i32 {
        self.at + self.rows
    }
}

pub struct Copies {
    pub shelf: Shelf,
    /// Only these are shown.
    pub only: Option<Family>,
    pub chosen: Option<u64>,
    /// All of each text that was asked for.
    pub texts: HashMap<u64, Arc<str>>,
    /// Pictures as they are in the list; `None` for one that can't be shown.
    pub small: HashMap<u64, Option<Picture>>,
    pub large: Option<Large>,
    /// What was asked for and is not here yet.
    asked: HashSet<u64>,
    /// Pictures that are being made for the list.
    making_small: HashSet<u64>,
    /// The chosen picture that is being made, and for which room.
    making: Option<(u64, Size)>,
    /// The room for the chosen picture, in cells.
    pub room: Size,
    /// The chosen one is beside the list, and not below it.
    pub beside: bool,
    courier: Courier,
    pub alone: Option<Alone>,
    pub question: Option<Question>,
    /// It is being put on the clipboard: then this is done.
    taking: Option<u64>,
    /// What a picture can be drawn on with, if that is there, and the one it is to be opened with
    /// once this is closed.
    editor: Option<PathBuf>,
    edits: Option<u64>,
    is_closed: bool,
    wall: fn() -> u64,
    wearer: Wearer,
    parts: Parts,
}

#[derive(Clone, Copy)]
struct Parts {
    body: Id<Container>,
    list: Id<ListView>,
    whole: Id<WholeView>,
    find: Id<FindView>,
}

fn nobody(_: Ask) -> io::Result<()> {
    Err(io::ErrorKind::NotConnected.into())
}

impl Copies {
    /// Those that are found, in order.
    fn found(&self) -> impl Iterator<Item = &Item> {
        let is_shown = |item: &&Item| self.only.is_none_or(|only| item.sort.family() == only);
        self.shelf.found().filter(is_shown)
    }

    /// The same, each where it lies.
    pub fn lines(&self) -> Vec<Line<'_>> {
        let mut lines: Vec<Line<'_>> = Vec::new();
        let (mut foot, mut last) = (0, None);
        for item in self.found() {
            let rows = match item.copy.kind {
                // one that can't be shown is a line like any other
                Kind::Picture if !matches!(self.small.get(&item.copy.id), Some(None)) => PICTURE.h,
                _ if item.under.is_empty() && item.more.is_empty() => 1,
                _ => 2,
            };
            let when = since_when(self.age(item));
            // of a few that are looked for each says how old it is
            let parts = when != last && !lines.is_empty() && self.shelf.words().is_empty();
            let heading = when.filter(|_| parts);
            let at = foot + if heading.is_some() { HEADING } else { 0 };
            (foot, last) = (at + rows, when);
            lines.push(Line { item, at, rows, heading });
        }
        lines
    }

    /// The kinds there are, and how many of each are found.
    pub fn families(&self) -> Vec<(Family, usize)> {
        let of = |of| self.shelf.items().iter().filter(move |item| item.sort.family() == of);
        let found = |family| (family, of(family).filter(|item| item.is_found).count());
        Family::ALL.into_iter().filter(|family| of(*family).next().is_some()).map(found).collect()
    }

    pub fn chosen(&self) -> Option<&Item> {
        self.shelf.get(self.chosen?)
    }

    /// Seconds since a copy was made.
    pub fn age(&self, item: &Item) -> u64 {
        (self.wall)().saturating_sub(item.copy.when)
    }

    /// Asks the keeper. One that is gone is met again by whoever listens to it.
    fn ask(&mut self, what: Ask) {
        if (self.courier)(what).is_err() {
            self.courier = Box::new(nobody);
        }
    }

    /// Has all of one, once.
    pub fn want(&mut self, id: u64) {
        if self.asked.insert(id) {
            self.ask(Ask::Whole(id));
        }
    }

    /// Has the picture of one for the list, if it is not here.
    pub fn want_small(&mut self, id: u64) {
        if !self.small.contains_key(&id) && !self.making_small.contains(&id) {
            self.want(id);
        }
    }

    /// Asks for what the chosen one is shown by, if that is not here.
    fn want_chosen(&mut self) {
        let Some(item) = self.chosen() else { return };
        let (id, more) = (item.copy.id, item.copy.has_more());
        let is_here = match item.copy.kind {
            Kind::Text | Kind::Files => !more || self.texts.contains_key(&id),
            Kind::Picture => {
                let shown = self.large.as_ref().is_some_and(|l| l.id == id && l.room == self.room);
                let is_made = self.making == Some((id, self.room));
                shown
                    || is_made
                    || matches!(self.small.get(&id), Some(None))
                    || self.room.w * self.room.h == 0
            }
        };
        if !is_here {
            self.want(id);
        }
    }

    /// Keeps one that is there chosen: where the one that was is gone, the one in its place.
    fn settle(&mut self, before: Option<usize>) {
        if !self.shelf.items().iter().any(|item| Some(item.sort.family()) == self.only) {
            self.only = None;
        }
        let found: Vec<u64> = self.found().map(|item| item.copy.id).collect();
        if !self.chosen.is_some_and(|chosen| found.contains(&chosen)) {
            let at = before.unwrap_or(0).min(found.len().saturating_sub(1));
            self.chosen = found.get(at).copied();
        }
        self.want_chosen();
    }

    fn place_of(&self, id: Option<u64>) -> Option<usize> {
        self.found().position(|item| Some(item.copy.id) == id)
    }

    fn told(&mut self, ui: &mut Ui<Self>, told: Told) {
        // one that is at the top stays there: whoever looks wants the newest
        let before = self.place_of(self.chosen);
        self.shelf.told(&told);
        match told {
            Told::Copy(copy) => {
                if before == Some(0) && self.shelf.is_all && self.question.is_none() {
                    self.chosen = None;
                    self.settle(None);
                } else if self.shelf.is_all {
                    self.settle(before);
                }
                if !self.shelf.words().is_empty() {
                    self.know(copy.id);
                }
            }
            Told::All => self.settle(None),
            Told::Gone(id) => {
                self.texts.remove(&id);
                self.small.remove(&id);
                self.asked.remove(&id);
                self.settle(before);
            }
            Told::Whole(id, bytes) => self.came(ui, id, bytes),
            Told::Taken(id) if self.taking == Some(id) => self.close(ui),
            Told::Lost(id) => {
                self.taking = self.taking.filter(|taking| *taking != id);
                self.asked.remove(&id);
            }
            Told::Taken(_) | Told::Now(_) | Told::Rules(_) => {}
        }
    }

    /// All of one is here.
    fn came(&mut self, ui: &mut Ui<Self>, id: u64, bytes: Vec<u8>) {
        self.asked.remove(&id);
        let Some(item) = self.shelf.get(id) else { return };
        if item.copy.kind != Kind::Picture {
            let text: Arc<str> = String::from_utf8_lossy(&bytes).into();
            self.shelf.is_known(id, &text);
            self.texts.insert(id, text);
            return self.settle(self.place_of(self.chosen));
        }
        let size = item.copy.size.map(|side| i32::try_from(side).unwrap_or(0));
        let (cell, room) = (ui.cell_pixels(), self.room);
        let wants_small = !self.small.contains_key(&id) && self.making_small.insert(id);
        let wants_large = self.chosen == Some(id) && room.w * room.h > 0;
        if wants_large {
            self.making = Some((id, room));
        }
        let sender = ui.sender();
        // it is unpacked once for both
        ui.spawn(move |_| {
            let pixels = Pixels::of(bytes);
            let large = pixels.as_ref().filter(|_| wants_large).map(|pixels| {
                let size = picture::fitting(Size::new(size[0], size[1]), times(room, cell));
                let cells = picture::cells(size, cell);
                (cells, pixels.within(size, times(cells, cell), cell.h as f32 * ROUND))
            });
            if let Some((cells, still)) = large {
                sender.post(Msg::Large(id, room, cells, still));
            }
            let small = pixels.filter(|_| wants_small);
            match small {
                _ if !wants_small => Msg::Later,
                Some(pixels) => {
                    let (room, pad) = (times(PICTURE, cell), (cell.h / 6).max(1));
                    Msg::Small(id, Some(pixels.filling(room, pad, cell.h as f32 * ROUND)))
                }
                None => Msg::Small(id, None),
            }
        });
    }

    /// Other words are looked for.
    fn find(&mut self, ui: &mut Ui<Self>, typed: &str) {
        let words = shelf::words(typed);
        if words == self.shelf.words() {
            return;
        }
        let first = self.shelf.words().is_empty();
        self.shelf.seek(words);
        if first {
            let all: Vec<u64> = self.shelf.items().iter().map(|item| item.copy.id).collect();
            all.into_iter().for_each(|id| self.know(id));
        }
        self.is_another(ui);
    }

    /// What is shown is another list now, and its first one is chosen.
    fn is_another(&mut self, ui: &mut Ui<Self>) {
        self.chosen = None;
        self.settle(None);
        if let Some(list) = ui.get_mut(self.parts.list) {
            list.is_another();
        }
    }

    /// Shows one kind only, or all of them again.
    pub fn narrow(&mut self, ui: &mut Ui<Self>, only: Option<Family>) {
        if self.only != only {
            self.only = only;
            self.is_another(ui);
        }
    }

    /// Goes to the next kind of which some are found, and after the last one to all of them.
    fn turn(&mut self, ui: &mut Ui<Self>, by: isize) {
        let mut families = self.families();
        if families.len() < 2 {
            return;
        }
        families.retain(|(of, found)| *found > 0 || Some(*of) == self.only);
        let at = families.iter().position(|(of, _)| Some(*of) == self.only).map_or(0, |at| at + 1);
        let at = (at as isize + by).rem_euclid(families.len() as isize + 1) as usize;
        self.narrow(ui, at.checked_sub(1).map(|at| families[at].0));
    }

    /// Has all of a longer text, so that it is found by any word in it.
    fn know(&mut self, id: u64) {
        let Some(item) = self.shelf.get(id) else { return };
        let long = item.copy.has_more() && item.copy.bytes <= SEARCHED;
        if item.copy.kind == Kind::Text && long && !self.texts.contains_key(&id) {
            self.want(id);
        }
    }

    /// Chooses one so many away from the one that is.
    fn go(&mut self, ui: &mut Ui<Self>, by: isize) {
        let found: Vec<u64> = self.found().map(|item| item.copy.id).collect();
        let Some(last) = found.len().checked_sub(1) else { return };
        let at = self.place_of(self.chosen).unwrap_or(0);
        self.choose(ui, found[at.saturating_add_signed(by).min(last)]);
    }

    pub fn choose(&mut self, ui: &mut Ui<Self>, id: u64) {
        self.chosen = Some(id);
        self.question = None;
        self.want_chosen();
        if let Some(list) = ui.get_mut(self.parts.list) {
            list.follow();
        }
    }

    /// Whether the chosen one is a picture that can be drawn on.
    pub fn can_edit(&self) -> bool {
        let chosen = self.chosen.and_then(|id| self.shelf.get(id));
        self.editor.is_some() && chosen.is_some_and(|item| item.copy.kind == Kind::Picture)
    }

    fn close(&mut self, ui: &mut Ui<Self>) {
        self.is_closed = true;
        ui.quit();
    }

    fn act(&mut self, ui: &mut Ui<Self>, act: Act) {
        let question = self.question.take();
        match (act, question, self.chosen) {
            (Act::Yes, Some(Question::ForgetAll), _) => self.ask(Ask::Clear),
            (Act::Take, _, Some(id)) => {
                self.taking = Some(id);
                self.ask(Ask::Take(id));
            }
            (Act::Edit, _, Some(id)) if self.can_edit() => {
                self.edits = Some(id);
                self.close(ui);
            }
            (Act::Forget, _, Some(id)) => self.ask(Ask::Forget(id)),
            (Act::ForgetAll, _, Some(_)) => self.question = Some(Question::ForgetAll),
            (Act::Close, ..) => self.close(ui),
            _ => {}
        }
    }

    /// The keys that are for the copies and not for what is typed.
    fn key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        if self.question.is_some() {
            let yes = key.key == Key::Enter || key.ch == 'y';
            self.act(ui, if yes { Act::Yes } else { Act::No });
            return true;
        }
        let typed = ui.get(self.parts.find).map_or("", |find| find.typed()).is_empty();
        let page = ui.get(self.parts.list).map_or(1, |list| list.page());
        match key.key {
            Key::Up if key.shift => self.scroll(ui, -1),
            Key::Down if key.shift => self.scroll(ui, 1),
            Key::PageUp if key.shift => self.scroll(ui, -10),
            Key::PageDown if key.shift => self.scroll(ui, 10),
            Key::Up => self.go(ui, -1),
            Key::Down => self.go(ui, 1),
            Key::PageUp => self.go(ui, -page),
            Key::PageDown => self.go(ui, page),
            Key::Home if typed || key.ctrl => self.go(ui, isize::MIN / 2),
            Key::End if typed || key.ctrl => self.go(ui, isize::MAX / 2),
            Key::Enter => self.act(ui, Act::Take),
            Key::Delete if key.shift => self.act(ui, Act::ForgetAll),
            // where there is a letter after the caret it takes that one
            Key::Delete if ui.get(self.parts.find).is_none_or(FindView::is_at_end) => {
                self.act(ui, Act::Forget);
            }
            Key::Tab if !key.shift => self.turn(ui, 1),
            Key::Tab | Key::BackTab => self.turn(ui, -1),
            Key::Escape if typed && self.only.is_some() => self.narrow(ui, None),
            Key::Escape if typed => self.close(ui),
            Key::Escape => {
                if let Some(find) = ui.get_mut(self.parts.find) {
                    find.empty();
                }
                self.find(ui, "");
            }
            _ if key.is_ctrl('p') || key.is_ctrl('k') => self.go(ui, -1),
            _ if key.is_ctrl('n') || key.is_ctrl('j') => self.go(ui, 1),
            _ if key.is_ctrl('c') => self.act(ui, Act::Take),
            // on a text it goes to the line's end, as anywhere
            _ if key.is_ctrl('e') && self.can_edit() => self.act(ui, Act::Edit),
            _ if key.is_ctrl('q') => self.close(ui),
            _ => return false,
        }
        true
    }

    /// Leaves out what there is nothing for, or no room.
    fn fold(&self, ui: &mut Ui<Self>) {
        let (size, empty) = (ui.size(), self.shelf.items().is_empty());
        // where there is none to list, what there is to say has all the room
        ui.set_collapsed(self.parts.list, empty);
        ui.set_collapsed(self.parts.whole, !empty && size.w < BESIDE && size.h < BELOW);
    }

    /// What changed may be seen anywhere.
    fn repaint(&self, ui: &mut Ui<Self>) {
        ui.invalidate(self.parts.find);
        ui.invalidate(self.parts.list);
        ui.invalidate(self.parts.whole);
    }

    fn scroll(&mut self, ui: &mut Ui<Self>, by: i32) {
        if let Some(whole) = ui.get_mut(self.parts.whole) {
            whole.scroll(by);
        }
    }
}

/// `sign` in the middle of `area`, or `letter` there where a terminal can't draw it.
fn sign(canvas: &mut Canvas<'_>, area: Rect, (sign, letter): look::Mark, style: TextStyle) {
    if let Some(sign) = sign {
        let mark = Part::Mark { sign, ink: style.fg, ground: style.bg };
        canvas.part(mark, area, PartState::default());
    }
    canvas.text(area.x + area.w / 2, area.y, letter, style);
}

/// So many cells in pixels.
fn times(cells: Size, cell: Size) -> Size {
    Size::new(cells.w * cell.w.max(1), cells.h * cell.h.max(1))
}

impl App for Copies {
    type Msg = Msg;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Desk(news) => self.wearer.take(ui, news, Msg::Desk),
            Msg::Met(courier) => {
                self.shelf = Shelf::default();
                self.asked.clear();
                self.texts.clear();
                self.small.clear();
                self.making_small.clear();
                (self.large, self.making) = (None, None);
                (self.alone, self.taking, self.question) = (None, None, None);
                self.courier = courier;
                self.ask(Ask::Follow);
            }
            Msg::Alone(alone) => self.alone = Some(alone),
            Msg::Told(told) => self.told(ui, told),
            Msg::Small(id, still) => {
                if still.is_none() {
                    self.making_small.remove(&id);
                }
                match still {
                    Some(still) => {
                        ui.picture_then(still, PICTURE, move |picture| {
                            Msg::SmallThere(id, picture)
                        });
                    }
                    None => _ = self.small.insert(id, None),
                }
                // the chosen one may have become another while it was made
                self.want_chosen();
            }
            Msg::Large(id, room, cells, still) => {
                ui.picture_then(still, cells, move |picture| {
                    Msg::LargeThere(Large { id, picture, cells, room })
                });
            }
            Msg::SmallThere(id, picture) => {
                self.making_small.remove(&id);
                if self.shelf.get(id).is_some() {
                    self.small.insert(id, Some(picture));
                }
            }
            Msg::LargeThere(large) => {
                self.making = self.making.filter(|making| *making != (large.id, large.room));
                if self.chosen == Some(large.id) {
                    self.large = Some(large);
                }
                self.want_chosen();
            }
            Msg::Act(act) => self.act(ui, act),
            Msg::Later => self.want_chosen(),
        }
        self.fold(ui);
        self.repaint(ui);
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let taken = self.key(ui, key);
        self.repaint(ui);
        taken
    }
}

/// What everything stands on.
struct Page;

impl Styled for Page {}

impl Widget<Copies> for Page {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { fits_children: true, ..Flags::default() }
    }

    fn fit(&mut self, cx: &mut Cx<'_, Copies, ()>) {
        let w = cx.ui.rect().w;
        let Parts { body, list, .. } = cx.app.parts;
        let beside = w >= BESIDE;
        let set = |ui: &mut Ui<Copies>, id: WidgetId, to: &dyn Fn(&mut Style)| {
            let mut style = ui.style(id).copied().unwrap_or_default();
            let was = style;
            to(&mut style);
            if style != was
                && let Some(own) = ui.style_mut(id)
            {
                *own = style;
            }
        };
        cx.app.beside = beside;
        cx.app.fold(&mut cx.ui);
        set(&mut cx.ui, body.into(), &|style| {
            style.direction = if beside { Direction::Row } else { Direction::Column };
        });
        set(&mut cx.ui, list.into(), &|style| {
            style.width = beside.then_some((w * 9 / 20).clamp(36, 66));
            style.grow = if beside { 0.0 } else { 1.0 };
        });
    }

    fn paint(&mut self, _cx: &View<'_, Copies>, _canvas: &mut Canvas<'_>) {}
}

pub fn build(ui: &mut Ui<Copies>, wall: fn() -> u64) -> Copies {
    ui.set_theme(Theme::very_vague());
    let page = ui.root(Page.styled(|style| style.direction = Direction::Column));
    let find = ui.add(page, FindView::default().height(2));
    let body = ui.add(page, Container::row().grow(1.0));
    let list = ui.add(body, ListView::default());
    let whole = ui.add(body, WholeView::default().grow(1.0));
    ui.on(list, |act| Some(Msg::Act(act)));
    ui.on(whole, |act| Some(Msg::Act(act)));
    ui.focus(find);
    ui.every(LATER, || Msg::Later);
    Copies {
        shelf: Shelf::default(),
        only: None,
        chosen: None,
        texts: HashMap::new(),
        small: HashMap::new(),
        large: None,
        asked: HashSet::new(),
        making_small: HashSet::new(),
        making: None,
        room: Size::default(),
        beside: true,
        courier: Box::new(nobody),
        alone: None,
        question: None,
        taking: None,
        editor: None,
        edits: None,
        is_closed: false,
        wall,
        wearer: Wearer::default(),
        parts: Parts { body, list, whole, find },
    }
}

/// Seconds by the clock on the wall.
fn wall() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// Runs it on this terminal. Without an `accent` it takes the desktop's, if that has one to tell.
/// Answers what goes on in its place: a picture that is to be drawn on, by what does that.
pub fn run(accent: Option<Color>) -> io::Result<Option<(PathBuf, u64)>> {
    let title = Title::new("copies")?;
    let mut ui = Ui::new(80, 24);
    ui.connect(PosixTerminal::new()?)?;
    let mut app = build(&mut ui, wall);
    let beside = std::env::current_exe().ok().map(|copies| copies.with_file_name("shots"));
    app.editor = beside.filter(|shots| shots.exists());
    let sender = ui.sender();
    match accent {
        Some(accent) => sender.post(Msg::Desk(News::Shade((accent, None)))),
        None => desk::follow(&ui, &title, Msg::Desk)?,
    }
    let socket = copies::socket(|name| std::env::var(name).ok());
    std::thread::Builder::new().name("copies-hear".into()).spawn(move || {
        hear(socket, |msg| sender.post(msg));
    })?;
    ui.run(&mut app);
    Ok(app.editor.zip(app.edits))
}

/// Hands on what the keeper says, and waits for the next one where it goes.
fn hear(socket: Option<PathBuf>, post: impl Fn(Msg)) {
    let Some(socket) = socket else { return post(Msg::Alone(Alone::NoDesktop)) };
    loop {
        if let Ok((mut asker, mut teller)) = copies::connect(&socket) {
            post(Msg::Met(Box::new(move |what| asker.ask(&what))));
            while let Ok(told) = teller.hear() {
                post(Msg::Told(told));
            }
        }
        post(Msg::Alone(Alone::NoKeeper));
        std::thread::sleep(AGAIN);
    }
}
