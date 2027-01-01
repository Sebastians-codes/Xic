//! The screen.

mod across;
mod curve;
mod deeds;
mod errand;
mod field;
mod find;
mod glide;
mod goto;
mod head;
mod ink;
mod list;
mod offer;
mod page;
mod pages;
mod past;
mod play;
mod ridges;
mod sight;
mod sketch;
mod strip;
#[cfg(test)]
mod tests;
mod then;
mod travel;
mod vitals;
mod vivid;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, mpsc};
use std::time::{Duration, Instant};

use qxtui::Color;
use qxtui::anim::{AnimId, Easing, Repeat, Transition};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{App, Cx, Flags, Id, OverlaySettings, Styled, Toast, Ui, View, Widget, WidgetId};
use qxtui::layout::{Direction, Style};
use qxtui::render::key_hints::KeyHintStyle;
use qxtui::terminal::{Key, KeyEvent, MouseEvent, PosixTerminal};
use qxtui::widgets::Container;

use crate::accent::{self, Accent, Eye};
use crate::body::{Body, LOOK, Load};
use crate::clock::Zone;
use crate::diagnosis::{Finding, Watch};
use crate::end::{How, Target, end};
use crate::heart::{Beat, Heart};
use crate::home::Home;
use crate::read::{Glance, Reader, Sample};
use crate::record::{self, Reading, Recorder, Shared};
use crate::session::Book;
use crate::tell::{self, Said};
use crate::xic;

use errand::{Errand, Runner, Told};
use field::{FieldEvent, FieldView};
use glide::Seen;
use goto::Entry;
use head::{HeadView, MemoryView};
use list::{ListEvent, ListView};
use offer::{Offers, On};
use page::{Act, Kind, PageView};
use pages::Pages;
use past::PastView;
use play::PlayView;
use sight::Known;
use strip::{StripEvent, StripView};
use then::{Rather, Then};

/// The key of the one animation every living view has.
const BEAT: u32 = 1;
/// Between two looks at the machine.
const EVERY: Duration = Duration::from_millis((LOOK * 1e3) as u64);
/// How many times as often it looks how much the CPU does: the line of the past has corners
/// with fewer points.
const GLANCES: u32 = 2;
/// Seconds that are shown behind what was read last: a look and what may make one late. So what
/// moves along with time never has to wait for the next one.
const BEHIND: f64 = LOOK + 0.15;
/// Columns from which the list stands beside the field, and those it has at least and at most.
/// Else it is below it.
const BESIDE: i32 = 118;
const LIST: [i32; 2] = [60, 88];
/// Rows from which there is room for the past, beside the field and below it, and for the field
/// above the list.
const FOR_PAST: i32 = 30;
const FOR_PAST_BELOW: i32 = 46;
/// And for one more row of the day.
const FOR_MORE: i32 = 52;
const FOR_FIELD: i32 = 26;
/// And for the game, if one is played. Without it the game is one of the vital signs.
const FOR_GAME: i32 = 38;
const FOR_GAME_BELOW: i32 = 54;

/// A frame after the other, for as long as somebody sees them.
fn endless() -> Transition {
    Transition { duration: Duration::from_secs(1), repeat: Repeat::Loop, ..Transition::default() }
}

/// Ends a process.
pub type Ender = Box<dyn Fn(Target, How) -> io::Result<()>>;

/// Takes what is to be done beside the screen.
pub type Courier = Box<dyn FnMut(Errand)>;

/// Hears of each beat as it begins.
pub type Listener = Box<dyn FnMut(&Beat)>;

pub enum Msg {
    Look(Box<Sample>),
    Glance(Glance),
    Found(Vec<Finding>),
    List(ListEvent),
    Field(FieldEvent),
    Strip(StripEvent),
    /// The record was read for the first time.
    Read,
    /// The accent is to become this one.
    Accent(Accent),
    /// It is this one now, on its way there.
    Shade(Color),
    End(Vec<Target>, Arc<str>, How),
    Hold(Arc<str>, Vec<Target>, Option<u32>),
    /// What is asked about a program is answered with this one of the answers.
    Answer(usize),
    /// Does what this key does to the chosen program.
    Deed(char),
    Nothing,
    Page(Act),
    /// A word of the last row was pressed.
    Press(KeyEvent),
    Told(Told),
    Say(Toast),
}

/// What became of a wish to go back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    /// The past is shown.
    Then,
    /// It was so near that this is now.
    Now,
    /// There is no past yet.
    Nothing,
}

pub struct Pulse {
    /// What is shown: the machine as it is, or as it was.
    pub body: Body,
    pub heart: Heart,
    /// The figures of it on their way.
    seen: Seen,
    then: Option<Then>,
    /// The window has no room for the field, which else says what time is shown.
    small: bool,
    /// The graph shows another time than now, and which one it shows.
    away: bool,
    sight: [f64; 2],
    /// The moment that is pointed at below it.
    over: Option<f64>,
    /// The time that is typed, to go there.
    entry: Option<Entry>,
    /// What was said of the time, and when.
    heard: Option<(&'static str, f64)>,
    /// The window has no room for the graph, which else says it.
    no_past: bool,
    /// What can be done with the chosen program, where that is wanted.
    offers: Offers,
    /// Rows there are for a game, for how many of them, and how many of those bands are open.
    for_game: i32,
    bands: usize,
    opened: f32,
    /// The clock of the screen, in seconds.
    pub now: f64,
    /// When the machine was last looked at, by that clock and by the one on the wall.
    looked: (f64, f64),
    /// How far the one on the wall is ahead.
    ahead: f64,
    /// The program that is chosen, in the list or on the field.
    chosen: Option<Arc<str>>,
    /// The one process of it that is meant, if it is not all of them.
    process: Option<i32>,
    /// The letters go into what is looked for, and are no commands.
    typing: bool,
    /// The change of the accent that is under way.
    fading: Option<AnimId>,
    ender: Ender,
    courier: Courier,
    listener: Listener,
    pages: Pages,
    /// This process and those it was started by: the screen it is on.
    line: Vec<u32>,
    /// The last day, and whether the last minute was taken from it.
    pub record: Shared,
    remembers: bool,
    /// When pulse looked first.
    began: Option<f64>,
    pub zone: Zone,
    /// What is wrong now.
    findings: Vec<Finding>,
    parts: Parts,
}

struct Parts {
    upper: Id<Container>,
    side: Id<Container>,
    field: Id<FieldView>,
    page: Id<PageView>,
    past: Id<PastView>,
    strip: Id<StripView>,
    head: Id<HeadView>,
    play: Id<PlayView>,
    memory: Id<MemoryView>,
    list: Id<ListView>,
}

impl Pulse {
    /// How much of the time to the next look has passed.
    fn since_live(&self) -> f32 {
        // it goes on evenly when a look comes a little late or early: below 0 that one is not
        // shown yet
        let since = (self.seen() - self.looked.1) / LOOK + 1.0;
        since.clamp(-1.0, 1.5) as f32
    }

    /// The time on the wall that is shown where things move along with it, a little before now.
    fn seen(&self) -> f64 {
        self.now + self.ahead - BEHIND
    }

    /// Hears what the clock on the wall said at a look. A look comes late by some milliseconds,
    /// each time by others: time goes on evenly and only follows them.
    fn set_clock(&mut self, now: f64, wall: f64) {
        let off = wall - now - self.ahead;
        // the first one, and one after the machine slept or the clock was set
        self.ahead += if off.abs() > 0.3 { off } else { off * 0.05 };
        self.looked = (now, wall);
    }

    /// A number that changes as often as something that moves by `pace` units a second is
    /// seen to: about four times for each pixel.
    fn steps(&self, pace: f32) -> u64 {
        (self.time() * f64::from(pace.max(0.05)) * 20.0) as u64
    }

    /// The first moment there is something of, and now.
    fn known(&self) -> Known {
        let record = self.record.read().unwrap_or_else(PoisonError::into_inner);
        let seen = self.live().0.history.front().map_or(f64::INFINITY, |first| first.at);
        let now = self.seen();
        [record.ends().map_or(f64::INFINITY, |[first, _]| first).min(seen).min(now), now]
    }

    fn load(&self, name: &str) -> Option<&Load> {
        self.body.loads.iter().find(|load| &*load.name == name)
    }
}

impl Pulse {
    /// Lets one type what to find in the list.
    fn find(&mut self, ui: &mut Ui<Self>) {
        // in a small window a page stands before it
        if self.small {
            self.shut();
        }
        if let Some(list) = ui.get_mut(self.parts.list) {
            list.find();
        }
        ui.focus(self.parts.list);
    }
}

impl App for Pulse {
    type Msg = Msg;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Look(sample) => {
                self.set_clock(ui.clock_mut().now().as_secs_f64(), sample.wall);
                self.live_body().take(*sample);
                self.remember();
                self.ask();
            }
            Msg::Found(findings) => self.findings = findings,
            Msg::Read => (self.courier)(Errand::Read),
            Msg::Strip(event) => self.travel(ui, event),
            Msg::Glance(glance) => self.live_body().glance(glance),
            Msg::List(ListEvent::End) => self.act(ui, 'x'),
            Msg::List(ListEvent::Offer) => self.unfold(ui, Some(On::Row)),
            Msg::List(ListEvent::Answer(nth)) => self.answer(ui, nth),
            Msg::List(ListEvent::About) => {
                if self.pages.shown() != Some(Kind::About) {
                    self.toggle(ui, Kind::About);
                }
            }
            Msg::Field(FieldEvent::Away) => self.toggle(ui, Kind::Away),
            Msg::Page(Act::Visit(at, name)) => self.visit(ui, at, name),
            Msg::Page(Act::Travel(event)) => self.travel(ui, event),
            Msg::Page(Act::Choose(name)) => self.choose(ui, &name),
            Msg::Page(Act::Process(name, pid)) => self.choose_process(ui, &name, pid),
            Msg::Page(Act::Answer(nth)) => self.answer(ui, nth),
            Msg::Page(Act::Press(ch)) => {
                let key = match ch {
                    '\n' => KeyEvent::of(Key::Enter),
                    ' ' => KeyEvent::of(Key::Space),
                    ch => KeyEvent::of_char(ch),
                };
                ui.dispatch_key(self, &key);
            }
            Msg::Press(key) => {
                ui.dispatch_key(self, &key);
            }
            Msg::Told(told) => self.hear(told),
            Msg::Say(toast) => self.say(toast),
            Msg::Field(FieldEvent::Choose(name)) => {
                self.choose(ui, &name);
                ui.focus(self.parts.list);
            }
            Msg::Field(FieldEvent::Offer(name)) => {
                self.choose(ui, &name);
                ui.focus(self.parts.list);
                self.unfold(ui, Some(On::Field));
            }
            Msg::Field(FieldEvent::Answer(nth)) => self.answer(ui, nth),
            Msg::Field(FieldEvent::About(name)) => {
                self.choose(ui, &name);
                if self.pages.wanted() != Some(Kind::About) {
                    self.toggle(ui, Kind::About);
                }
            }
            Msg::List(ListEvent::Sort(order)) => self.body.set_order(order),
            Msg::Accent(Accent { color, fade }) => {
                if let Some(earlier) = self.fading.take() {
                    ui.cancel(earlier);
                }
                if fade.is_zero() {
                    return self.update(ui, Msg::Shade(color));
                }
                // from what is seen now, which may be on its way to another one
                let from = ui.theme().accent;
                let slowly = Transition {
                    duration: fade,
                    easing: Easing::InOutQuad,
                    ..Transition::default()
                };
                let shade = move |part| Msg::Shade(from.mix(color, part));
                self.fading = Some(ui.animate(0.0, 1.0, slowly, shade));
            }
            Msg::Shade(accent) => {
                let theme = Theme { accent, ..ui.theme().clone() };
                ui.set_theme(theme);
            }
            Msg::End(targets, name, how) => self.signal(&targets, &name, how),
            Msg::Hold(name, targets, limit) => {
                (self.courier)(Errand::Hold { name, targets, limit });
            }
            Msg::Answer(nth) => self.answer(ui, nth),
            Msg::Deed(what) => self.deed(ui, what),
            Msg::Nothing => {}
        }
    }

    fn mouse_preview(&mut self, _ui: &mut Ui<Self>, _event: &MouseEvent) -> bool {
        self.is_here();
        false
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        self.is_here();
        if key.is_ctrl('c') {
            ui.quit();
            return true;
        }
        if self.answers(ui, key) || self.travels(ui, key) {
            return true;
        }
        if key.key == Key::Space && !self.typing {
            self.unfold(ui, None);
            return true;
        }
        if let Some(list) = ui.get_mut(self.parts.list)
            && key.key == Key::Escape
            && list.show_all()
        {
            return true;
        }
        if key.key == Key::Escape && self.shut() {
            return true;
        }
        let away = self.then.is_some() || self.away;
        if key.key != Key::Escape || !away {
            return false;
        }
        self.to_now();
        if let Some(past) = ui.get_mut(self.parts.past) {
            past.sight().show_now();
        }
        true
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        if key.is_ctrl('f') {
            return self.find(ui);
        }
        match key.ch {
            'q' => ui.quit(),
            '/' => self.find(ui),
            's' => self.body.set_order(self.body.order().next()),
            ',' => self.step(ui, -1.0),
            '.' => self.step(ui, 1.0),
            '[' => self.go_to_event(ui, false),
            ']' => self.go_to_event(ui, true),
            '+' | '=' => self.look_closer(ui, true),
            '-' => self.look_closer(ui, false),
            't' => self.entry = Some(Entry::default()),
            'i' => self.act(ui, 'i'),
            'a' => self.toggle(ui, Kind::Away),
            'b' => self.toggle(ui, Kind::Battery),
            'g' => self.toggle(ui, Kind::Games),
            '?' => self.toggle(ui, Kind::Keys),
            'x' | 'p' | 'l' | 'w' => self.act(ui, key.ch),
            _ => {}
        }
    }
}

/// What everything stands on.
struct Page;

impl Styled for Page {}

impl Widget<Pulse> for Page {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { fits_children: true, ..Flags::default() }
    }

    /// The field and the list beside each other, or below in a narrow window; and what a small
    /// one has no room for is left out.
    fn fit(&mut self, cx: &mut Cx<'_, Pulse, ()>) {
        let (w, h) = (cx.ui.rect().w, cx.ui.rect().h);
        let beside = w >= BESIDE;
        cx.app.small = !beside && h < FOR_FIELD;
        let least = if beside { FOR_GAME } else { FOR_GAME_BELOW };
        cx.app.for_game = if h < least { 0 } else { (h / 8).clamp(6, 8) };
        cx.app.bands = if h < least { 0 } else { 1 + ((h - least) / 8) as usize };
        cx.app.make_room(&mut cx.ui);
        cx.ui.set_collapsed(cx.app.parts.memory, h < FOR_FIELD);
        let no_past = h < if beside { FOR_PAST } else { FOR_PAST_BELOW };
        cx.app.no_past = no_past;
        let parts = &cx.app.parts;
        cx.ui.set_collapsed(parts.past, no_past);
        cx.ui.set_collapsed(parts.strip, no_past);
        let set = |ui: &mut Ui<Pulse>, id: WidgetId, to: &dyn Fn(&mut Style)| {
            let mut style = ui.style(id).copied().unwrap_or_default();
            let was = style;
            to(&mut style);
            if style != was
                && let Some(own) = ui.style_mut(id)
            {
                *own = style;
            }
        };
        let across = if beside { Direction::Row } else { Direction::Column };
        set(&mut cx.ui, parts.upper.into(), &|style| style.direction = across);
        // a high window has the day a little higher, and away from the graph
        let high = strip::ROWS + i32::from(h >= FOR_MORE);
        set(&mut cx.ui, parts.strip.into(), &|style| style.height = Some(high));
        set(&mut cx.ui, parts.side.into(), &|style| {
            // a wide window has it wider: names are long
            style.width = beside.then_some((w * 9 / 25).clamp(LIST[0], LIST[1]));
            style.grow = if beside { 0.0 } else { 1.0 };
        });
        let rows = (h / 5).clamp(4, 8);
        set(&mut cx.ui, parts.head.into(), &|style| style.height = Some(rows));
    }

    fn paint(&mut self, _cx: &View<'_, Pulse>, _canvas: &mut Canvas<'_>) {}
}

pub fn build(ui: &mut Ui<Pulse>, ender: Ender, courier: Courier) -> Pulse {
    let mut theme = Theme::very_vague();
    theme.key_hints = KeyHintStyle::Caps;
    ui.set_theme(theme);
    ui.set_overlay_settings(OverlaySettings {
        animate: true,
        shadows: true,
        ..OverlaySettings::default()
    });

    let page = ui.root(Page.styled(|style| style.direction = Direction::Column));
    let head = ui.add(page, HeadView::default().height(8));
    let play = ui.add(page, PlayView::default().height(0));
    ui.set_collapsed(play, true);
    let upper = ui.add(page, Container::row().grow(1.0));
    let field = ui.add(upper, FieldView::default().grow(1.0));
    ui.on(field, |event| Some(Msg::Field(event)));

    let page_view = ui.add(upper, PageView::default().grow(1.0));
    ui.set_collapsed(page_view, true);
    ui.on(page_view, |act| Some(Msg::Page(act)));

    let side = ui.add(upper, Container::column());
    let past = ui.add(side, PastView::default().height(11));
    let strip = ui.add(side, StripView::default().height(strip::ROWS));
    ui.on(strip, |event| Some(Msg::Strip(event)));
    let list = ui.add(side, ListView::default().grow(1.0));
    ui.on(list, |event| Some(Msg::List(event)));
    ui.focus(list);

    let memory = ui.add(page, MemoryView::default().height(2));
    ui.on(memory, |()| Some(Msg::Press(KeyEvent::of_char('?'))));

    Pulse {
        body: Body::default(),
        heart: Heart::default(),
        seen: Seen::default(),
        then: None,
        small: false,
        away: false,
        sight: [0.0, 1.0],
        over: None,
        entry: None,
        heard: None,
        no_past: false,
        offers: Offers::default(),
        for_game: 0,
        bands: 0,
        opened: 0.0,
        now: 0.0,
        looked: (0.0, 0.0),
        ahead: 0.0,
        chosen: None,
        process: None,
        typing: false,
        fading: None,
        ender,
        courier,
        listener: Box::new(|_| {}),
        pages: Pages::default(),
        line: Vec::new(),
        record: Shared::default(),
        remembers: false,
        began: None,
        zone: Zone::default(),
        findings: Vec::new(),
        parts: Parts { upper, side, field, page: page_view, past, strip, head, play, memory, list },
    }
}

/// Keeps up with the record of the last day, and writes it while nobody else does.
struct Keeper {
    folder: PathBuf,
    reading: Reading,
    recorder: Option<Recorder>,
    /// The games that were played, which outlive the record.
    book: Book,
    watch: Watch,
    /// Looks since it last read what is new.
    looks: u32,
}

impl Keeper {
    fn new(folder: PathBuf, record: Shared) -> Self {
        let reading = Reading::new(folder.clone(), record);
        let book = Book::open(&folder);
        Self { folder, reading, recorder: None, book, watch: Watch::default(), looks: 0 }
    }

    /// A record that can't be kept is no reason to show nothing: then the past is short. Answers
    /// what is wrong each time a minute of it is over.
    fn take(&mut self, sample: &Sample) -> Option<Vec<Finding>> {
        let mut over = false;
        if self.looks.is_multiple_of(10) {
            if self.recorder.is_none() {
                self.recorder = Recorder::open(&self.folder).ok().flatten();
            }
            let writes = self.recorder.is_some();
            let _ = self.reading.look(sample.wall, |frame| {
                over |= self.watch.take(frame);
                // whoever writes the record writes this down as well
                if writes {
                    let _ = self.book.write(frame);
                } else {
                    self.book.take(frame);
                }
            });
        }
        self.looks += 1;
        if let Some(recorder) = &mut self.recorder
            && recorder.take(sample).is_err()
        {
            self.recorder = None;
        }
        over.then(|| self.watch.findings())
    }
}

/// Runs it on this terminal, and this machine. Without an `accent` it takes the desktop's, if
/// that has one to tell.
pub fn run(accent: Option<Color>) -> io::Result<()> {
    let mut ui = Ui::new(80, 24);
    let terminal = PosixTerminal::new()?;
    say(NAMED)?;
    ui.connect(terminal)?;
    let variable = |name: &str| std::env::var(name).ok();
    let (courier, errands) = mpsc::channel::<Errand>();
    let mut app = build(
        &mut ui,
        Box::new(|(pid, started), how| end(Path::new("/proc"), pid, started, how)),
        Box::new(move |errand| {
            let _ = courier.send(errand);
        }),
    );
    app.zone = Zone::here();
    let home = Home::of(Path::new("/proc"), std::process::id(), variable);
    app.line.clone_from(&home.line);
    let folder = record::folder(variable);
    let sender = ui.sender();
    let post = move |msg| {
        sender.post(msg);
        true
    };
    let mut runner = Runner::new("/proc".into(), folder.clone(), app.record.clone(), post);
    (runner.xic, runner.xiq) = (xic::socket(variable), tell::socket(variable));
    runner.sys = Some("/sys".into());
    runner.home = variable("HOME").filter(|home| home.len() > 1);
    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    app.is_back(runner.last_here(), wall.unwrap_or_default().as_secs_f64());
    std::thread::Builder::new().name("pulse-errand".into()).spawn(move || runner.run(&errands))?;
    if let Some(socket) = tell::socket(variable) {
        let (to, beats) = mpsc::channel::<Beat>();
        app.listener = Box::new(move |beat| {
            let _ = to.send(*beat);
        });
        let own = std::process::id();
        std::thread::Builder::new().name("pulse-tell".into()).spawn(move || {
            for beat in beats {
                let said = Said { from: own, drive: beat.drive, gap: Some(beat.gap) };
                let _ = xic::ask(&socket, &said.to_string());
            }
        })?;
    }
    let sender = ui.sender();
    if let Some(accent) = accent {
        sender.post(Msg::Shade(accent));
    } else if let Some(socket) = xic::socket(variable) {
        let sender = ui.sender();
        std::thread::Builder::new().name("pulse-accent".into()).spawn(move || {
            accent::follow(&socket, Eye::new(home), |accent| {
                sender.post(Msg::Accent(accent));
                true
            });
        })?;
    }
    let record = app.record.clone();
    std::thread::Builder::new().name("pulse-read".into()).spawn(move || {
        let mut reader = Reader::here(Duration::from_secs(1)).with_flows();
        sender.post(Msg::Look(Box::new(reader.read())));
        // two looks make the first figures: they are there at once
        std::thread::sleep(EVERY / 4);
        let mut keeper = folder.map(|folder| Keeper::new(folder, record));
        let mut next = Instant::now();
        let mut first = true;
        loop {
            let sample = reader.read();
            sender.post(Msg::Look(Box::new(sample.clone())));
            if let Some(findings) = keeper.as_mut().and_then(|keeper| keeper.take(&sample)) {
                sender.post(Msg::Found(findings));
            }
            if std::mem::take(&mut first) {
                sender.post(Msg::Read);
            }
            for glance in 0..GLANCES {
                if glance > 0 {
                    sender.post(Msg::Glance(reader.glance()));
                }
                // as often as it says, however long a look takes; after a sleep not all at once
                next = (next + EVERY / GLANCES).max(Instant::now());
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        }
    })?;
    ui.run(&mut app);
    drop(ui);
    say(UNNAMED)
}

/// The window is called `pulse` while it is open, as the heart in xiq's bar goes to the window
/// of that name; then it has its own name again, where the terminal keeps one.
const NAMED: &str = "\x1b[22;2t\x1b]2;pulse\x1b\\";
const UNNAMED: &str = "\x1b[23;2t";

fn say(words: &str) -> io::Result<()> {
    let mut out = io::stdout();
    out.write_all(words.as_bytes())?;
    out.flush()
}
