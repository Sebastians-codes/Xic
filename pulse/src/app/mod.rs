//! The screen.

mod field;
mod head;
mod ink;
mod list;
mod past;
mod play;
mod ridges;
mod sight;
mod sketch;
#[cfg(test)]
mod tests;
mod then;
mod vitals;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use qxtui::Color;
use qxtui::anim::{AnimId, Easing, Repeat, Transition};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{
    App, Cx, Flags, Id, OverlaySettings, Styled, Toast, ToastKind, Ui, View, Widget, WidgetId,
};
use qxtui::layout::{Direction, Style};
use qxtui::render::key_hints::{HintColors, KeyHintStyle};
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{Key, KeyEvent, PosixTerminal};
use qxtui::widgets::{Container, Modal, ModalEvent, TextEvent, TextField};

use crate::accent::{self, Accent, Eye};
use crate::body::{Body, KERNEL, LOOK, Load};
use crate::clock::Zone;
use crate::diagnosis::{Finding, Watch};
use crate::end::{How, end};
use crate::heart::Heart;
use crate::home::Home;
use crate::read::{Glance, Reader, Sample};
use crate::record::{self, Reading, Recorder, Shared};
use crate::xic;

use field::{FieldEvent, FieldView};
use head::{HeadView, MARGIN, MemoryView};
use ink::when;
use list::{ListEvent, ListView, Row};
use past::PastView;
use play::PlayView;
use sight::Known;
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
/// Columns from which the list stands beside the field; else it is below it.
const BESIDE: i32 = 118;
const LIST: i32 = 60;
/// Rows from which there is room for the past, beside the field and below it, and for the field
/// above the list.
const FOR_PAST: i32 = 30;
const FOR_PAST_BELOW: i32 = 46;
const FOR_FIELD: i32 = 26;
/// And for the game, if one is played. Without it the game is one of the vital signs.
const FOR_GAME: i32 = 38;
const FOR_GAME_BELOW: i32 = 54;

/// A frame after the other, for as long as somebody sees them.
fn endless() -> Transition {
    Transition { duration: Duration::from_secs(1), repeat: Repeat::Loop, ..Transition::default() }
}

/// One process, named so that no other can be taken for it: its pid and when it began.
pub type Target = (i32, u64);
/// Ends a process.
pub type Ender = Box<dyn Fn(Target, How) -> io::Result<()>>;

pub enum Msg {
    Look(Box<Sample>),
    Glance(Glance),
    Found(Vec<Finding>),
    List(ListEvent),
    Field(FieldEvent),
    Filter(String),
    ToList,
    /// The accent is to become this one.
    Accent(Accent),
    /// It is this one now, on its way there.
    Shade(Color),
    End(Id<Modal<Pulse>>, Vec<Target>, Arc<str>, How),
    Close(Id<Modal<Pulse>>),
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
    then: Option<Then>,
    /// The window has no room for the field, which else says what time is shown.
    small: bool,
    /// The graph shows another time than now.
    away: bool,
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
    /// The change of the accent that is under way.
    fading: Option<AnimId>,
    ender: Ender,
    /// The last day.
    pub record: Shared,
    pub zone: Zone,
    /// What is wrong now.
    findings: Vec<Finding>,
    parts: Parts,
}

struct Parts {
    upper: Id<Container>,
    side: Id<Container>,
    field: Id<FieldView>,
    past: Id<PastView>,
    head: Id<HeadView>,
    play: Id<PlayView>,
    memory: Id<MemoryView>,
    list: Id<ListView>,
    filter: Id<TextField>,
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

    /// Goes a sixtieth of what the graph shows back or on.
    fn step(&mut self, ui: &mut Ui<Self>, by: f64) {
        let far = ui.get(self.parts.past).map_or(300.0, PastView::span) / 60.0;
        let (at, rather) = match &self.then {
            Some(then) if by < 0.0 => (then.at - far, Rather::Before),
            Some(then) => (then.at + far, Rather::After),
            None if by < 0.0 => (self.seen() - far.max(20.0), Rather::Before),
            None => return,
        };
        let took = self.go_to(at, rather);
        let (known, at) = (self.known(), self.time());
        if let Some(past) = ui.get_mut(self.parts.past).filter(|_| took == Took::Then) {
            past.sight().reveal(at, known);
        }
        if took == Took::Nothing {
            ui.toast("There is no past yet: pulse has only just begun to record it".to_owned());
        }
    }

    fn load(&self, name: &str) -> Option<&Load> {
        self.body.loads.iter().find(|load| &*load.name == name)
    }

    /// Asks before anything is ended.
    fn ask_end(&self, ui: &mut Ui<Self>, row: Row) {
        if self.then.is_some() {
            return ui.toast("This is the past: only what runs now can be ended".to_owned());
        }
        let (name, pid) = match row {
            Row::Load(name) => (name, None),
            Row::Part(name, pid) => (name, Some(pid)),
        };
        let Some(load) = self.load(&name).filter(|load| load.is_program()) else {
            let what = if &*name == KERNEL { "The kernel's own threads" } else { "What is gone" };
            return ui.toast(format!("{what} can't be ended"));
        };
        let parts = load.parts.iter().filter(|part| pid.is_none_or(|pid| pid == part.pid));
        let (mine, others): (Vec<_>, Vec<_>) = parts.partition(|part| part.mine);
        if mine.is_empty() {
            let text = format!("{name} belongs to the system, not to you: pulse can't end it");
            return ui.toast(Toast { kind: ToastKind::Warning, text, ..Toast::default() });
        }
        let targets: Vec<Target> = mine.iter().map(|part| (part.pid, part.started)).collect();
        let what = match (pid, targets.len()) {
            (Some(pid), _) => format!("Process {pid} of {name}."),
            (None, 1) => format!("{name} is one process."),
            (None, n) => format!("{name} is {n} processes, and all of them end."),
        };
        let mut modal = Modal::new(format!("End {name}?")).line(what);
        if !others.is_empty() {
            modal = modal.line(format!("{} more belong to the system and stay.", others.len()));
        }
        modal = modal.line("What it has not saved may be lost.");
        let modal = ui.open(modal.chip("End it").chip("Force it").chip("Leave it"));
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(0) => Some(Msg::End(modal, targets.clone(), name.clone(), How::Ask)),
            ModalEvent::Chip(1) => Some(Msg::End(modal, targets.clone(), name.clone(), How::Force)),
            ModalEvent::Moved => None,
            _ => Some(Msg::Close(modal)),
        });
    }

    fn end(&self, ui: &mut Ui<Self>, targets: &[Target], name: &str, how: How) {
        let failed = targets.iter().filter_map(|&target| (self.ender)(target, how).err());
        let failed: Vec<io::Error> = failed.collect();
        let (kind, text) = match failed.first() {
            None if how == How::Ask => (ToastKind::Success, format!("{name} was asked to end")),
            None => (ToastKind::Success, format!("{name} was ended")),
            Some(why) => (ToastKind::Error, format!("{name} could not be ended: {why}")),
        };
        ui.toast(Toast { kind, text, ..Toast::default() });
    }
}

impl App for Pulse {
    type Msg = Msg;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Look(sample) => {
                self.set_clock(ui.clock_mut().now().as_secs_f64(), sample.wall);
                self.live_body().take(*sample);
            }
            Msg::Found(findings) => self.findings = findings,
            Msg::Glance(glance) => self.live_body().glance(glance),
            Msg::List(ListEvent::End(row)) => self.ask_end(ui, row),
            Msg::Field(FieldEvent::Choose(name)) => {
                let room = (ui.rect(self.parts.list).h - 1).max(1) as usize;
                if let Some(list) = ui.get_mut(self.parts.list) {
                    list.choose(self, &name, room);
                }
                ui.focus(self.parts.list);
            }
            Msg::List(ListEvent::Sort(order)) => self.body.set_order(order),
            Msg::Filter(text) => {
                if let Some(list) = ui.get_mut(self.parts.list) {
                    list.set_filter(&text);
                }
            }
            Msg::ToList => ui.focus(self.parts.list),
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
            Msg::End(modal, targets, name, how) => {
                ui.close(modal);
                self.end(ui, &targets, &name, how);
            }
            Msg::Close(modal) => ui.close(modal),
        }
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        if key.is_ctrl('c') {
            ui.quit();
            return true;
        }
        let typing = ui.focused() == Some(self.parts.filter.into());
        if typing && matches!(key.key, Key::Escape | Key::Down) {
            if key.key == Key::Escape {
                if let Some(filter) = ui.get_mut(self.parts.filter) {
                    filter.set_text("");
                }
                if let Some(list) = ui.get_mut(self.parts.list) {
                    list.set_filter("");
                }
                ui.set_collapsed(self.parts.filter, true);
            }
            ui.focus(self.parts.list);
            return true;
        }
        let away = self.then.is_some() || self.away;
        if key.key != Key::Escape || typing || !away {
            return false;
        }
        self.to_now();
        if let Some(past) = ui.get_mut(self.parts.past) {
            past.sight().show_now();
        }
        true
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        match key.ch {
            'q' => ui.quit(),
            '/' => {
                ui.set_collapsed(self.parts.filter, false);
                ui.focus(self.parts.filter);
            }
            's' => self.body.set_order(self.body.order().next()),
            ',' => self.step(ui, -1.0),
            '.' => self.step(ui, 1.0),
            'x' => {
                let row = ui.get(self.parts.list).and_then(|list| list.chosen().cloned());
                if let Some(row) = row {
                    self.ask_end(ui, row);
                }
            }
            _ => {}
        }
    }
}

/// What the keys do, along the last row.
struct Keys;

impl Styled for Keys {}

impl Widget<Pulse> for Keys {
    type Event = ();

    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        cx.app.then().map_or(u64::from(cx.app.away), |_| cx.app.look().to_bits())
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let theme = cx.theme();
        canvas.fill(theme.panel_bg);
        let colors = HintColors { fg: theme.text, bg: theme.panel_bg, cap_bg: theme.faint };
        let ink = TextStyle { fg: theme.dim, bg: theme.panel_bg, bold: false };
        let now = [
            ("up", ""),
            ("down", "choose"),
            ("enter", "processes"),
            ("x", "end it"),
            ("s", "sort"),
            ("/", "find"),
            (",", "go back"),
            ("q", "quit"),
        ];
        let then = [
            ("esc", "back to now"),
            (",", "earlier"),
            (".", "later"),
            ("up", ""),
            ("down", "choose"),
            ("s", "sort"),
            ("/", "find"),
            ("q", "quit"),
        ];
        let away = [("esc", "back to now")].into_iter().filter(|_| cx.app.away);
        let keys: Vec<_> = match cx.app.then {
            Some(_) => then.to_vec(),
            None => away.chain(now).collect(),
        };
        let mut x = MARGIN;
        let mut end = canvas.width();
        if let Some(then) = cx.app.then().filter(|_| cx.app.small) {
            let app = cx.app;
            let time = when(app.zone.show(then.at), app.zone.show(app.seen()));
            let accent = TextStyle { fg: theme.accent, ..ink };
            canvas.text_right(0, &time, accent, MARGIN);
            end -= MARGIN + width::of_text(&time);
        }
        for (key, what) in keys {
            if x + width::of_text(key) + width::of_text(what) + 4 > end {
                break;
            }
            x += canvas.key_hint(x, 0, key, colors) + 1;
            // two keys that belong together stand together
            x += canvas.text(x, 0, what, ink) + if what.is_empty() { 0 } else { 3 };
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
        let parts = &cx.app.parts;
        cx.ui.set_collapsed(parts.field, cx.app.small);
        cx.ui.set_collapsed(parts.memory, h < FOR_FIELD);
        cx.ui.set_collapsed(parts.past, h < if beside { FOR_PAST } else { FOR_PAST_BELOW });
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
        set(&mut cx.ui, parts.side.into(), &|style| {
            style.width = beside.then_some(LIST);
            style.grow = if beside { 0.0 } else { 1.0 };
        });
        let rows = (h / 5).clamp(4, 8);
        set(&mut cx.ui, parts.head.into(), &|style| style.height = Some(rows));
    }

    fn paint(&mut self, _cx: &View<'_, Pulse>, _canvas: &mut Canvas<'_>) {}
}

pub fn build(ui: &mut Ui<Pulse>, ender: Ender) -> Pulse {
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

    let side = ui.add(upper, Container::column());
    let past = ui.add(side, PastView::default().height(11));
    let filter = TextField::new().placeholder("find a program");
    let filter = ui.add(side, filter.height(1));
    ui.set_collapsed(filter, true);
    ui.on(filter, |event| match event {
        TextEvent::Changed(text) => Some(Msg::Filter(text)),
        TextEvent::Submitted(_) => Some(Msg::ToList),
    });
    let list = ui.add(side, ListView::default().grow(1.0));
    ui.on(list, |event| Some(Msg::List(event)));
    ui.focus(list);

    let memory = ui.add(page, MemoryView::default().height(2));
    ui.add(page, Keys.height(1));

    Pulse {
        body: Body::default(),
        heart: Heart::default(),
        then: None,
        small: false,
        away: false,
        for_game: 0,
        bands: 0,
        opened: 0.0,
        now: 0.0,
        looked: (0.0, 0.0),
        ahead: 0.0,
        chosen: None,
        fading: None,
        ender,
        record: Shared::default(),
        zone: Zone::default(),
        findings: Vec::new(),
        parts: Parts { upper, side, field, past, head, play, memory, list, filter },
    }
}

/// Keeps up with the record of the last day, and writes it while nobody else does.
struct Keeper {
    folder: PathBuf,
    reading: Reading,
    recorder: Option<Recorder>,
    watch: Watch,
    /// Looks since it last read what is new.
    looks: u32,
}

impl Keeper {
    fn new(folder: PathBuf, record: Shared) -> Self {
        let reading = Reading::new(folder.clone(), record);
        Self { folder, reading, recorder: None, watch: Watch::default(), looks: 0 }
    }

    /// A record that can't be kept is no reason to show nothing: then the past is short. Answers
    /// what is wrong each time a minute of it is over.
    fn take(&mut self, sample: &Sample) -> Option<Vec<Finding>> {
        let mut over = false;
        if self.looks.is_multiple_of(10) {
            if self.recorder.is_none() {
                self.recorder = Recorder::open(&self.folder).ok().flatten();
            }
            let _ = self.reading.look(sample.wall, |frame| over |= self.watch.take(frame));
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
    let mut app =
        build(&mut ui, Box::new(|(pid, started), how| end(Path::new("/proc"), pid, started, how)));
    app.zone = Zone::here();
    let sender = ui.sender();
    if let Some(accent) = accent {
        sender.post(Msg::Shade(accent));
    } else if let Some(socket) = xic::socket(|name| std::env::var(name).ok()) {
        let sender = ui.sender();
        let own = std::process::id();
        let home = Home::of(Path::new("/proc"), own, |name| std::env::var(name).ok());
        std::thread::Builder::new().name("pulse-accent".into()).spawn(move || {
            accent::follow(&socket, Eye::new(home), |accent| {
                sender.post(Msg::Accent(accent));
                true
            });
        })?;
    }
    let folder = record::folder(|name| std::env::var(name).ok());
    let record = app.record.clone();
    std::thread::Builder::new().name("pulse-read".into()).spawn(move || {
        let mut reader = Reader::here(Duration::from_secs(1));
        sender.post(Msg::Look(Box::new(reader.read())));
        // two looks make the first figures: they are there at once
        std::thread::sleep(EVERY / 4);
        let mut keeper = folder.map(|folder| Keeper::new(folder, record));
        let mut next = Instant::now();
        loop {
            let sample = reader.read();
            sender.post(Msg::Look(Box::new(sample.clone())));
            if let Some(findings) = keeper.as_mut().and_then(|keeper| keeper.take(&sample)) {
                sender.post(Msg::Found(findings));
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
