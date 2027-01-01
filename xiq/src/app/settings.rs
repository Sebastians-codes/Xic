//! Settings: one panel for everything that can be chosen — how xiq looks, the
//! bar, the dock and the other panels, the screens, and the compositor's own
//! settings, on xic and on niri. Opens centred on the focused monitor from the
//! launcher ("Settings"), the bar's right-click menu or `xiq settings`. It
//! takes the keyboard while open: typing looks for a setting, the arrows change
//! the page, Escape or Q closes it.
//!
//! This file has its state and what the pointer and the keyboard do to it.
//! [`shell`] draws what is around a page, [`rows`] is what a page draws with,
//! [`find`] the search, [`act`] what a press means; each page is a module
//! behind [`PageMod`]. Pages may be taller than the panel: their rows scroll
//! inside a fixed viewport while the panel's height stays the same.

use super::dock::{DockLook, Edge, Mode};
use super::scale::STEPS;
use super::*;
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};
use crate::widgets::mix;
use act::Act;
use find::Name;
use rows::Ctx;
use shell::{height, layout};

mod act;
pub(super) mod arrange;
pub(super) mod autostart;
mod bar;
pub(super) mod copies;
pub(super) mod defaults;
mod dock;
pub(super) mod effects;
pub(super) mod find;
pub(super) mod input;
pub(super) mod keybinds;
pub(super) mod keyboard;
mod known;
pub(super) mod layout;
mod lock;
pub(super) mod monitors;
mod night;
mod panels;
mod rows;
pub(super) mod screens;
mod shell;
pub(super) mod shortcuts;
mod theme;
pub(super) mod tiles;
pub(super) mod walls;
mod xic;

/// The sidebar and the page beside it.
const SIDE_W: u32 = 224;
const W: u32 = SIDE_W + 736;
const H: u32 = 720;
/// What it leaves of a low screen above and below it.
const SCREEN_GAP: u32 = 24;
const PAD: u32 = 24;
const SIDE_PAD: u32 = 12;
const SIDE_HEAD: u32 = 32;
const SIDE_ROW: u32 = 38;
/// The page's title row.
const TITLE_H: u32 = 48;

/// A page's rows from end to end, and how much wider the cards under them are
/// at either side.
const CARD_X: u32 = 16;
const X0: u32 = SIDE_W + PAD + CARD_X;
const X1: u32 = W - PAD - CARD_X;
const CARD_PAD: i32 = 4;
/// A card's heading, and what is between it and the card before.
const GROUP_H: u32 = 30;
const GROUP_GAP: i32 = 12;
const ROW_H: u32 = 48;
const SEG_H: u32 = 30;
const SWITCH_W: u32 = 46;
/// Row arithmetic in the pages' signed (scrolled) coordinates.
const ROW_I: i32 = ROW_H as i32;

/// A page as the sidebar lists it.
struct Sheet {
    /// What it is about: the heading it is under.
    topic: &'static str,
    icon: Icon,
    name: &'static str,
    /// More words it is found by.
    words: &'static str,
    /// The compositor it is for; none: any.
    on: Option<&'static str>,
    /// It is about one monitor, chosen beside its title.
    of_one: bool,
    mods: PageMod,
}

impl Sheet {
    /// Its icon's colour: that of what it is about.
    fn ink(&self) -> crate::config::Rgba {
        let [first, second, third] = N::accents::accents();
        match self.topic {
            "Look" => first,
            "Screens" => second,
            "Windows" => third,
            _ if N::accents::several() => N::fg(),
            _ => first,
        }
    }
}

const PAGE_THEME: u8 = 0;
const PAGE_BAR: u8 = 1;
const PAGE_DOCK: u8 = 2;
const PAGE_PANELS: u8 = 3;
const PAGE_MONITORS: u8 = 4;
const PAGE_NIGHT: u8 = 5;
const PAGE_LOCK: u8 = 6;
const PAGE_WINDOWS: u8 = 7;
const PAGE_LOOKS: u8 = 8;
const PAGE_GAMES: u8 = 9;
const PAGE_XIC: u8 = 10;
const PAGE_LAYOUT: u8 = 11;
const PAGE_EFFECTS: u8 = 12;
const PAGE_KEYBINDS: u8 = 13;
const PAGE_INPUT: u8 = 14;
const PAGE_AUTOSTART: u8 = 15;
const PAGE_SCREENS: u8 = 16;
const PAGE_KEYBOARD: u8 = 17;
const PAGE_SHORTCUTS: u8 = 18;
const PAGE_DEFAULTS: u8 = 19;
const PAGE_COPIES: u8 = 20;
/// What is found, in a page's place.
const PAGE_FOUND: u8 = u8::MAX;

/// The sidebar's order.
const ORDER: [u8; 21] = [
    PAGE_THEME,
    PAGE_BAR,
    PAGE_DOCK,
    PAGE_PANELS,
    PAGE_SCREENS,
    PAGE_MONITORS,
    PAGE_NIGHT,
    PAGE_LOCK,
    PAGE_DEFAULTS,
    PAGE_COPIES,
    PAGE_WINDOWS,
    PAGE_LOOKS,
    PAGE_GAMES,
    PAGE_KEYBOARD,
    PAGE_SHORTCUTS,
    PAGE_XIC,
    PAGE_LAYOUT,
    PAGE_EFFECTS,
    PAGE_KEYBINDS,
    PAGE_INPUT,
    PAGE_AUTOSTART,
];

/// The pages by the numbers above.
const PAGES: [Sheet; ORDER.len()] = {
    const fn sheet(topic: &'static str, icon: Icon, name: &'static str, mods: PageMod, words: &'static str) -> Sheet {
        Sheet { topic, icon, name, words, on: None, of_one: false, mods }
    }
    const fn xic(icon: Icon, name: &'static str, words: &'static str) -> Sheet {
        Sheet { on: Some("xic"), ..sheet("Windows", icon, name, xic::PAGE, words) }
    }
    const fn niri(icon: Icon, name: &'static str, mods: PageMod, words: &'static str) -> Sheet {
        Sheet { on: Some("niri"), ..sheet("Windows", icon, name, mods, words) }
    }
    [
        sheet("Look", Icon::Drop, "Theme", theme::PAGE, "look appearance style colours"),
        Sheet { of_one: true, ..sheet("Look", Icon::Bar, "Bar", bar::PAGE, "panel top taskbar") },
        Sheet { of_one: true, ..sheet("Look", Icon::Dock, "Dock", dock::PAGE, "taskbar apps") },
        sheet("Look", Icon::Grid, "Launcher & pickers", panels::PAGE, "xlip xsboard clips sounds wallpaper menu search apps"),
        Sheet { on: Some("niri"), ..sheet("Screens", Icon::Screen, "Screens", monitors::PAGE, "monitors display arrange resolution") },
        sheet("Screens", Icon::Moon, "Night light", night::PAGE, "warm blue light temperature"),
        sheet("Screens", Icon::Lock, "Lock & sleep", lock::PAGE, "idle password suspend"),
        xic(Icon::Columns, "Windows", "tiling layout columns"),
        xic(Icon::Star, "Effects", "animations blur shadow"),
        xic(Icon::Pad, "Games & clips", "fullscreen recording"),
        xic(Icon::Gear, "Advanced", "xic settings"),
        niri(Icon::Columns, "Layout", layout::PAGE, "gaps widths columns"),
        niri(Icon::Star, "Effects", effects::PAGE, "blur opacity corners"),
        niri(Icon::Keys, "Shortcuts", keybinds::PAGE, "keybinds keys keyboard"),
        niri(Icon::Mouse, "Mouse & keyboard", input::PAGE, "input touchpad cursor pointer"),
        niri(Icon::Play, "Autostart", autostart::PAGE, "startup programs"),
        Sheet { on: Some("xic"), ..sheet("Screens", Icon::Screen, "Screens", screens::PAGE, "monitors display arrange primary resolution") },
        Sheet { mods: keyboard::PAGE, ..xic(Icon::Keys, "Keyboard", "language layout input keys") },
        Sheet { mods: shortcuts::PAGE, ..xic(Icon::Bolt, "Shortcuts", "keybinds keybindings keys help hotkeys") },
        sheet("Apps", Icon::Check, "Default apps", defaults::PAGE, "applications programs open with handler"),
        Sheet { on: Some("xic"), ..sheet("Apps", Icon::Clipboard, "Clipboard", copies::PAGE, "copies copied history paste") },
    ]
};

/// The pages there are on that compositor.
fn pages(compositor: &str) -> impl Iterator<Item = u8> + '_ {
    ORDER.into_iter().filter(move |p| PAGES[*p as usize].on.is_none_or(|on| on == compositor))
}

/// The page of its shortcuts, where that has one.
fn keys_page(compositor: &str) -> Option<u8> {
    pages(compositor).find(|p| matches!(*p, PAGE_SHORTCUTS | PAGE_KEYBINDS))
}

/// One monitor's settings as the panel shows them.
#[derive(Clone, Debug, PartialEq)]
pub struct Mon {
    pub name: String,
    /// What a person calls it (`called`).
    pub called: String,
    /// Its background look (its own, else the shared one).
    pub look: u8,
    pub size: (u32, u32),
    pub scale: f32,
    pub bar: super::scale::BarMon,
    pub dock_on: bool,
    pub dock_look: DockLook,
    pub dock_edge: Edge,
    pub dock_mode: Mode,
    pub dock_reserve: bool,
    pub dock_size: crate::app::dock::Size,
    /// (On all of them, as the apps are.)
    pub dock_launcher: bool,
}

/// Everything the panel shows.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub mons: Vec<Mon>,
    /// The monitor that is chosen.
    pub sel: usize,
    /// How high the screen is that the panel is on; 0: not known.
    pub room: u32,
    pub find: find::Find,
    /// The page shown (`PAGES`).
    pub page: u8,
    /// The part of its bar that is being dragged, and those that this machine
    /// has nothing to show for.
    pub carry: Option<arrange::Carry>,
    pub missing: Vec<crate::bar::parts::Part>,
    pub panels: super::stand::Panels,
    /// Where the wallpapers come from.
    pub walls: walls::State,
    /// The Keyboard page's.
    pub keyboard: keyboard::State,
    /// The Default apps page's.
    pub defaults: defaults::State,
    /// The Clipboard page's.
    pub copies: copies::State,
    /// The soundboard's keys, each with what it plays.
    pub sounds: Vec<shortcuts::Sound>,
    /// What the user has keys start, and what is being changed on the
    /// Shortcuts page.
    pub commands: Vec<crate::services::commands::Command>,
    pub shortcuts: shortcuts::State,
    /// xic's setting whose key is being recorded.
    pub recording: Option<String>,
    pub idle: super::idle::IdlePrefs,
    pub night: crate::services::nightlight::Kept,
    /// The niri backend is active: its pages show.
    pub niri: bool,
    /// xic's settings, while on xic: its pages show.
    pub xic: Option<Vec<crate::services::compositor::Setting>>,
    /// The Monitors page's data (a snapshot; its layout stays pure).
    pub monitors: monitors::PageView,
    /// The Screens page's.
    pub screens: screens::PageView,
    /// The Keybinds page's display snapshot (T4). Layout reads this; presses
    /// mutate `AppState::keybinds` and the next render rebuilds it.
    pub kb: keybinds::State,
    /// The Effects page's display snapshot (T6).
    pub effects: effects::State,
    /// The Layout page's display snapshot (T6).
    pub layout: layout::State,
    /// The Autostart page's display snapshot (T5).
    pub autostart: autostart::State,
    /// The Input page's display snapshot (T5).
    pub input: input::State,
}

impl View {
    fn compositor(&self) -> &'static str {
        if self.niri { "niri" } else if self.xic.is_some() { "xic" } else { "" }
    }
}

/// The panel's motion: each switch's knob, each row's highlight, the panel
/// fading in as it opens. Layout asks for a control's value toward its
/// target; the main loop steps them.
#[derive(Default)]
pub struct SetAnim {
    tweens: std::cell::RefCell<std::collections::HashMap<u32, crate::ui::anim::Tween>>,
    /// Fading out: the panel goes once that's done.
    pub closing: bool,
}

/// How far from the top of a screen `screen_h` high the panel, `h` high, hangs
/// at UI scale `s`: in the middle, or a little lower until it is all `open`.
fn hang(screen_h: u32, h: u32, open: f32, s: f32) -> i32 {
    let middle = (up(screen_h, s) as i32 - up(h, s) as i32) / 2;
    middle + ((1.0 - open) * RISE * s).round() as i32
}

impl SetAnim {
    /// The animated value of control `key` heading for `target` (a new
    /// control starts there: nothing slides in from nowhere).
    pub fn get(&self, key: u32, target: f32) -> f32 {
        let mut m = self.tweens.borrow_mut();
        let t = m.entry(key).or_insert_with(|| crate::ui::anim::Tween::out_cubic(target, 0.2));
        t.to(target);
        t.value()
    }

    /// Advance; true while anything moves.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moved = false;
        for t in self.tweens.get_mut().values_mut() {
            // (Its last step too is to be seen.)
            moved |= t.is_active();
            t.step(dt);
        }
        moved
    }

    /// Opening: forget the last time's controls (they start where they
    /// are) and fade the panel in.
    pub fn open(&mut self) {
        self.closing = false;
        let m = self.tweens.get_mut();
        m.clear();
        let mut t = crate::ui::anim::Tween::out_cubic(0.0, OPENS_S);
        t.to(1.0);
        m.insert(KEY_OPEN, t);
    }

    /// From 0 to 1 over `s`, then so again and again for as long as it is asked
    /// for, waiting a little at the end.
    pub fn run(&self, key: u32, s: f32) -> f32 {
        const WAITS: f32 = 1.25;
        let mut m = self.tweens.borrow_mut();
        let t = m.entry(key).or_insert_with(|| crate::ui::anim::Tween::new(0.0, s * WAITS));
        if !t.is_active() {
            t.set(0.0);
            t.to(WAITS);
        }
        t.value().min(1.0)
    }

    /// It is at `at` this moment, to go on from there.
    pub fn hold(&self, key: u32, at: f32) -> f32 {
        let mut m = self.tweens.borrow_mut();
        m.entry(key).or_insert_with(|| crate::ui::anim::Tween::out_cubic(at, 0.2)).set(at);
        at
    }

    /// Nothing moves there any more; what it is then.
    pub fn forget(&self, key: u32, at: f32) -> f32 {
        self.tweens.borrow_mut().remove(&key);
        at
    }

    /// Lights the row up that was gone to.
    pub fn flash(&mut self) {
        self.start(KEY_FLASH, 1.0, 0.0, 1.8);
    }

    /// Another page comes in.
    pub fn turn(&mut self) {
        self.start(KEY_PAGE, 0.0, 1.0, 0.22);
    }

    fn start(&mut self, key: u32, from: f32, to: f32, s: f32) {
        let mut t = crate::ui::anim::Tween::out_cubic(from, s);
        t.to(to);
        self.tweens.get_mut().insert(key, t);
    }

    /// Closing: fade out (and sink a little) from wherever it is.
    pub fn close(&mut self) {
        self.closing = true;
        let m = self.tweens.get_mut();
        let from = m.get(&KEY_OPEN).map_or(1.0, |t| t.value());
        let mut t = crate::ui::anim::Tween::out_cubic(from, CLOSES_S);
        t.to(0.0);
        m.insert(KEY_OPEN, t);
    }

    /// The fade-out has finished: time to take the panel away.
    pub fn closed(&self) -> bool {
        self.closing && self.tweens.borrow().get(&KEY_OPEN).is_none_or(|t| !t.is_active())
    }

    /// A control's current value, without retargeting it.
    pub fn peek(&self, key: u32) -> Option<f32> {
        self.tweens.borrow().get(&key).map(|t| t.value())
    }

    /// Anything still moving.
    pub fn active(&self) -> bool {
        self.tweens.borrow().values().any(|t| t.is_active())
    }
}

/// Animation keys: a switch (by its target), a row (by its action kind),
/// the panel opening.
fn key_switch(t: Target) -> u32 {
    match t {
        Target::Setting(k, a, b) => 1 << 24 | (k as u32) << 16 | (a as u32) << 8 | b as u32,
        _ => 0,
    }
}
/// How long it takes to open and to close, as a menu does.
const OPENS_S: f32 = 0.24;
const CLOSES_S: f32 = 0.2;
/// How far it rises as it opens.
const RISE: f32 = 10.0;
const KEY_OPEN: u32 = 3 << 24;
const KEY_PART: u32 = 4 << 24;
const KEY_FLASH: u32 = 5 << 24;
const KEY_PAGE: u32 = 6 << 24;
const KEY_ARRIVES: u32 = 7 << 24;

// ---- the page seam -------------------------------------------------------

/// A page module's entry points. The shell calls `layout` to draw the rows
/// (through [`Ctx`], which scrolls and clips them), `press` for a control's
/// action (true when it handled the act), `key` for a key that nothing before
/// it has taken, and `drag` for a pointer drag on one of its targets.
pub(super) struct PageMod {
    pub layout: fn(&mut Ctx, &View, &Mon),
    pub press: fn(&mut AppState, Act, usize, &str) -> bool,
    pub key: fn(&mut AppState, crate::launcher::Key) -> bool,
    pub drag: fn(&mut AppState, Target, DragPhase) -> bool,
    /// A recorded key combo while the page captures the keyboard (T4). The
    /// shell ends the capture after one combo; Escape cancels it.
    pub capture: fn(&mut AppState, String) -> bool,
}

/// One drag's phases, delivered to the page that owns the target. `Start`
/// returns whether the drag begins (else the press is a click); its x/y
/// are panel-local layout units (the shadow margin already subtracted).
/// `Move` carries the delta since the last motion; `End` lets go, carrying
/// whether the travel passed the drag threshold (a click or a drag).
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // the coordinates are the dragging page's (T3's canvas)
pub(super) enum DragPhase {
    Start { x: f64, y: f64 },
    Move { dx: f64, dy: f64 },
    End { dragged: bool },
}

/// A pointer drag in progress on the settings surface. Coordinates are
/// panel-local layout units (the shadow margin subtracted); `scale` and
/// `margin` stay the ones it began at (the pointer may leave the surface
/// mid-drag, and the shadow setting may change).
#[derive(Clone, Copy, Debug)]
pub(super) struct SettingsDrag {
    pub target: Target,
    pub scale: f64,
    pub margin: f64,
    pub last: (f64, f64),
    pub acc: (f64, f64),
    /// Travel past the threshold: a drag, not a click (End carries it).
    pub dragged: bool,
}

impl SettingsDrag {
    /// The pointer moved to (x, y): the delta since the last motion, the
    /// accumulated travel, and whether it passed the drag threshold.
    fn motion(&mut self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = (x - self.last.0, y - self.last.1);
        self.last = (x, y);
        self.acc.0 += dx;
        self.acc.1 += dy;
        if self.acc.0.hypot(self.acc.1) >= crate::config::DRAG_THRESHOLD {
            self.dragged = true;
        }
        (dx, dy)
    }
}

/// For pages without any.
pub(super) fn no_key(_: &mut AppState, _: crate::launcher::Key) -> bool {
    false
}
pub(super) fn no_drag(_: &mut AppState, _: Target, _: DragPhase) -> bool {
    false
}
pub(super) fn no_capture(_: &mut AppState, _: String) -> bool {
    false
}

/// Shows so much of them, 0 to 1.
fn fade(items: &mut [Item], much: f32) {
    let at = |c: [u8; 4]| [c[0], c[1], c[2], (c[3] as f32 * much) as u8];
    crate::ui::scene::map_colors(items, at);
    for it in items {
        match it {
            Item::Card { color, .. } => *color = at(*color),
            Item::Cover { there, .. } => *there *= much,
            _ => {}
        }
    }
}

/// What a person calls each of the monitors, which are given by connector and
/// model.
fn called(screens: &[(&str, &str)]) -> Vec<String> {
    let name = |(connector, model): &(&str, &str)| {
        let built_in = ["eDP", "LVDS", "DSI"].iter().any(|kind| connector.starts_with(kind));
        // (Some have only a number for a model.)
        let says_nothing = model.is_empty() || model.starts_with("0x") || model.eq_ignore_ascii_case("unknown");
        match (built_in, says_nothing) {
            (true, _) => "Laptop screen".to_string(),
            (_, true) => connector.to_string(),
            _ => model.to_string(),
        }
    };
    let names: Vec<String> = screens.iter().map(name).collect();
    let twice = |n: &String| names.iter().filter(|other| *other == n).count() > 1;
    names.iter().zip(screens).map(|(n, (connector, _))| if twice(n) && n != connector { format!("{n} ({connector})") } else { n.clone() }).collect()
}

impl AppState {
    fn settings_view(&self, here: usize) -> View {
        let named = self.settings_outs();
        let here_k = named.iter().position(|&i| i == here).unwrap_or(0);
        let screens: Vec<(&str, &str)> = named.iter().map(|&i| (self.outs[i].name.as_str(), self.outs[i].model.as_str())).collect();
        View {
            mons: named
                .iter()
                .zip(called(&screens))
                .map(|(&i, called)| {
                    let o = &self.outs[i];
                    Mon {
                        name: o.name.clone(),
                        called,
                        look: self.bar_prefs.of(&o.name).look.unwrap_or(N::bar_look()),
                        size: (o.screen_px.max(o.geom_w), o.geom_h),
                        scale: o.ui_scale(),
                        bar: self.bar_prefs.of(&o.name),
                        dock_on: self.dock_on(i),
                        dock_look: self.dock_look(i),
                        dock_edge: self.dock_edge(i),
                        dock_mode: self.dock_mode(i),
                        dock_reserve: self.dock_reserve(i),
                        dock_launcher: self.dock.launcher,
                        dock_size: self.dock.size_of(&self.outs[i].name),
                    }
                })
                .collect(),
            sel: self.settings_tab.unwrap_or(here_k).min(named.len().saturating_sub(1)),
            room: self.outs.get(here).map_or(0, |o| o.screen().1),
            find: self.settings_find.clone(),
            page: self.settings_page_now(),
            carry: self.settings_carry,
            missing: {
                use crate::bar::parts::Part;
                let none = [(Part::NewWindows, self.model.comp.opens.is_none()), (Part::Battery, self.sys_stats.battery.is_none()), (Part::Brightness, !self.model.has_backlight), (Part::Pulse, !self.model.has_pulse)];
                none.into_iter().filter(|(_, none)| *none).map(|(part, _)| part).collect()
            },
            panels: self.panels,
            walls: self.settings_walls.clone(),
            keyboard: self.settings_keyboard.clone(),
            defaults: self.settings_defaults.clone(),
            copies: self.settings_copies.clone(),
            sounds: self.xsboard.keyed(),
            commands: self.commands.all.clone(),
            shortcuts: self.settings_shortcuts.clone(),
            recording: self.settings_capture.and_then(|_| self.settings_key_for.clone()),
            idle: self.idle_prefs,
            night: self.night.as_ref().map(|n| (**n).clone()).unwrap_or_default(),
            niri: self.backend.as_ref().is_some_and(|b| b.name() == "niri"),
            xic: self.backend.as_ref().filter(|b| b.name() == "xic").map(|b| {
                let kept = |s: &crate::services::compositor::Setting| crate::services::compositor::Setting { kept: b.keeps(&s.name), ..s.clone() };
                b.settings().iter().map(kept).collect()
            }),
            monitors: self.settings_monitors.view(),
            screens: screens::view(self, &named),
            kb: {
                let mut kb = self.keybinds.clone();
                // Derive capturing from the shell so every cancel path (Escape,
                // page change, panel close) stays in sync with the form.
                kb.capturing = self.settings_capture == Some(PAGE_KEYBINDS);
                kb
            },
            effects: self.effects.clone(),
            layout: self.layout.clone(),
            autostart: self.settings_autostart.clone(),
            input: self.settings_input.clone(),
        }
    }

    /// Page `p`, or the first where the compositor has none such.
    fn settings_reachable(&self, p: u8) -> u8 {
        let name = self.backend.as_ref().map_or("", |b| b.name());
        if pages(name).any(|there| there == p) { p } else { PAGE_THEME }
    }

    /// Shows page `p` from its top.
    fn settings_show(&mut self, p: u8) {
        let p = self.settings_reachable(p);
        if p != self.settings_page_now() || self.settings_find.on {
            self.settings_scroll = 0;
            self.settings_capture = None;
            self.shortcuts_rest();
            self.settings_anim.turn();
            self.settings_page_opened(p);
        }
        self.settings_page = p;
        self.settings_find = Default::default();
    }

    /// The page after this one or before it, as the sidebar has them.
    fn settings_step(&mut self, on: bool) {
        let there: Vec<u8> = pages(self.backend.as_ref().map_or("", |b| b.name())).collect();
        let at = there.iter().position(|p| *p == self.settings_page_now()).unwrap_or(0);
        let next = if on { (at + 1).min(there.len() - 1) } else { at.saturating_sub(1) };
        self.settings_show(there[next]);
    }

    /// Shows the shortcuts, or again what was there before them; false where
    /// there are none to show.
    fn settings_ask_keys(&mut self) -> bool {
        let Some(keys) = keys_page(self.backend.as_ref().map_or("", |b| b.name())) else { return false };
        let now = self.settings_page_now();
        let to = if now == keys { self.settings_before_keys } else { keys };
        self.settings_before_keys = if now == keys { PAGE_THEME } else { now };
        self.settings_show(to);
        true
    }

    fn settings_page_now(&self) -> u8 {
        self.settings_reachable(self.settings_page)
    }

    /// A page became the shown one: let it load its data (Monitors reads
    /// niri's outputs). Kept here so the page seam's entry points stay pure.
    fn settings_page_opened(&mut self, p: u8) {
        if p == PAGE_MONITORS {
            monitors::refresh(self);
        } else if p == PAGE_SCREENS {
            screens::opened(self);
        } else if p == PAGE_PANELS {
            walls::refresh(self);
        } else if p == PAGE_DEFAULTS {
            defaults::refresh(self);
        } else if p == PAGE_COPIES {
            copies::refresh(self);
        } else if p == PAGE_AUTOSTART {
            autostart::refresh(self);
        } else if p == PAGE_INPUT {
            input::refresh(self);
        }
        if p == PAGE_KEYBINDS {
            self.keybinds.ensure_loaded();
        }
        if p == PAGE_EFFECTS {
            self.effects.ensure_loaded();
        }
        if p == PAGE_LAYOUT {
            self.layout.ensure_loaded();
        }
    }

    /// The monitors that the panel lists: those that are there and have a name.
    fn settings_outs(&self) -> Vec<usize> {
        (0..self.outs.len()).filter(|&i| !self.outs[i].gone && !self.outs[i].name.is_empty()).collect()
    }

    /// Index of the `k`th of them.
    fn settings_out(&self, k: u8) -> Option<usize> {
        self.settings_outs().get(k as usize).copied()
    }

    /// Open (on the focused monitor) or close the panel.
    pub(super) fn toggle_settings(&mut self) {
        if self.settings.is_some() {
            // Fade out first (`finish_settings_close` takes it away).
            if !self.settings_anim.closing {
                self.settings_anim.close();
                self.settings_capture = None;
                self.shortcuts_rest();
                (self.settings_drag, self.settings_carry) = (None, None);
                self.dirty_settings();
            }
            return;
        }
        let i = self.focused_out();
        if self.outs.get(i).is_none() {
            return;
        }
        self.close_menu();
        if self.launcher.open {
            self.launcher_close();
        }
        self.settings = Some(i);
        self.settings_anim.open();
        self.settings_tab = None; // opens on its own monitor's tab
        self.settings_find = Default::default();
        self.settings_scroll = 0;
        self.settings_capture = None;
        (self.settings_drag, self.settings_carry) = (None, None);
        keyboard::opened(self);
        let p = self.settings_page_now();
        self.settings_page_opened(p);
        self.outs[i].drop_mut(Kind::Settings).surf.change = Change::Full;
    }

    /// The fade-out finished: take the panel away (unmapped next frame).
    pub(super) fn finish_settings_close(&mut self) {
        self.settings_anim.closing = false;
        self.settings_capture = None;
        self.shortcuts_rest();
        self.settings_shortcuts = Default::default();
        self.settings_screens = Default::default();
        self.settings_walls = Default::default();
        self.settings_keyboard = Default::default();
        self.settings_copies = Default::default();
        self.settings_defaults = Default::default();
        (self.settings_drag, self.settings_carry) = (None, None);
        if let Some(i) = self.settings.take() {
            if let Some(o) = self.outs.get_mut(i) {
                o.drop_mut(Kind::Settings).surf.change = Change::Full;
            }
        }
    }

    pub(super) fn dirty_settings(&mut self) {
        if let Some(o) = self.settings.and_then(|i| self.outs.get_mut(i)) {
            o.drop_mut(Kind::Settings).surf.change = Change::Full;
        }
    }

    /// A press on the panel: the shell takes the navigation, the page's
    /// module takes its controls'.
    pub(super) fn settings_press(&mut self, t: Target) {
        if self.settings_anim.closing {
            return; // (fading out: no more presses)
        }
        let Target::Setting(k, a, b) = t else { return };
        let Some(act) = Act::from_code((k, a, b)) else { return };
        // Per-monitor settings act on the selected tab's monitor.
        let here = self.settings.unwrap_or(0);
        let named = self.settings_outs();
        let here_k = named.iter().position(|&i| i == here).unwrap_or(0);
        let sel = self.settings_tab.unwrap_or(here_k).min(named.len().saturating_sub(1));
        let Some(i) = self.settings_out(sel as u8) else { return };
        let name = self.outs[i].name.clone();
        match act {
            Act::Tab(k) => self.settings_tab = Some(k as usize),
            Act::Find => {
                self.shortcuts_rest();
                self.settings_find.on = true;
            }
            Act::Found(k) => self.settings_go(k as usize),
            Act::Close => return self.toggle_settings(),
            Act::Nav(k, p) => {
                self.settings_tab = Some(k as usize);
                self.settings_show(p);
            }
            Act::Page(p) => self.settings_show(p),
            Act::Keys => drop(self.settings_ask_keys()),
            _ => {
                let page = self.settings_page_now();
                if !(PAGES[page as usize].mods.press)(self, act, i, &name) {
                    return;
                }
            }
        }
        self.dirty_settings();
    }

    /// A pointer press on the panel: the page may claim it as a drag
    /// (press → motion → release); else it is a click on a control.
    /// A drag in progress owns the pointer: further presses do nothing
    /// until it lets go.
    pub(super) fn settings_pointer_press(&mut self, hit: Hit, x: f64, y: f64, left: bool) {
        if self.settings_anim.closing || self.settings_drag.is_some() {
            return;
        }
        if left {
            let page = self.settings_page_now();
            // (The surface carries the shadow margin; the page's layout
            // doesn't — hand the page panel-local coordinates.)
            let m = if N::shadows() { crate::ui::render::deco::SHADOW_MARGIN } else { 0 } as f64;
            if (PAGES[page as usize].mods.drag)(self, hit.target, DragPhase::Start { x: x - m, y: y - m }) {
                let scale = self.pointer.map_or(1.0, |p| self.outs.get(p.out).map_or(1.0, |o| o.ui_scale() as f64));
                self.settings_drag = Some(SettingsDrag { target: hit.target, scale, margin: m, last: (x - m, y - m), acc: (0.0, 0.0), dragged: false });
                return;
            }
        }
        self.settings_press(hit.target);
    }

    /// Pointer motion during a settings drag (raw surface coordinates;
    /// the drag keeps the scale and margin it began at, even off the
    /// surface). The page sees panel-local deltas.
    pub(super) fn settings_drag_motion(&mut self, x: f64, y: f64) {
        let Some(d) = self.settings_drag.as_mut() else { return };
        let (sx, sy) = (x / d.scale, y / d.scale);
        let (dx, dy) = d.motion(sx - d.margin, sy - d.margin);
        let target = d.target;
        if let Some(p) = self.pointer.as_mut() {
            p.x = sx;
            p.y = sy;
        }
        let page = self.settings_page_now();
        (PAGES[page as usize].mods.drag)(self, target, DragPhase::Move { dx, dy });
        self.dirty_settings();
    }

    /// The drag's button let go: the page hears whether it was a drag.
    pub(super) fn settings_drag_release(&mut self) {
        let Some(d) = self.settings_drag.take() else { return };
        let page = self.settings_page_now();
        (PAGES[page as usize].mods.drag)(self, d.target, DragPhase::End { dragged: d.dragged });
        self.dirty_settings();
    }

    /// Wheel over the panel: scroll the page's rows (one row per step),
    /// clamped to the content. The panel itself never resizes.
    pub(super) fn settings_scroll_by(&mut self, steps: i32) {
        let Some(i) = self.settings else { return };
        let v = self.settings_view(i);
        let max = self.settings_page_h.saturating_sub(shell::viewport(&v).h);
        let s = (self.settings_scroll as i32 + steps * ROW_H as i32).clamp(0, max as i32) as u32;
        if s != self.settings_scroll {
            self.settings_scroll = s;
            self.dirty_settings();
        }
    }

    /// Key-capture mode: raw keys route to the capturing page (a keybind
    /// being recorded) until Escape cancels it. Pages start it here.
    #[allow(dead_code)] // T4 (Keybinds) records combos through this.
    pub(super) fn settings_capture_keys(&mut self, on: bool) {
        self.settings_capture = on.then(|| self.settings_page_now());
        self.dirty_settings();
    }

    /// A raw key combo recorded while a page captures the keyboard (from the
    /// keyboard layer, which sees modifiers and media keys the launcher's
    /// `Key` abstraction drops). Escape cancels the capture; any other combo
    /// goes to the capturing page and ends the capture.
    pub(super) fn settings_capture_combo(&mut self, combo: String) {
        let Some(p) = self.settings_capture else { return };
        if combo == "Escape" {
            self.settings_capture = None;
        } else {
            (PAGES[(p as usize).min(PAGES.len() - 1)].mods.capture)(self, combo);
            self.settings_capture = None;
        }
        self.dirty_settings();
    }

    /// While a page captures the keyboard, a raw key press becomes a recorded
    /// combo (modifiers and media keys included). Returns true when the key
    /// was consumed by the capture, so the dispatcher skips the launcher path.
    /// Called from the `wl_keyboard` dispatch.
    pub(crate) fn settings_key_raw(&mut self, key: u32) -> bool {
        if self.settings_capture.is_none() {
            return false;
        }
        if let Some(combo) = self.keyboard.bind_combo(key) {
            self.settings_capture_combo(combo);
        }
        true
    }

    pub(super) fn settings_key(&mut self, k: crate::launcher::Key) {
        use crate::launcher::Key;
        if self.settings_anim.closing {
            return;
        }
        if let Some(p) = self.settings_capture {
            // Capturing: keys are the page's; Escape ends the capture,
            // not the panel.
            if matches!(k, Key::Escape) {
                self.settings_capture = None;
            } else {
                (PAGES[(p as usize).min(PAGES.len() - 1)].mods.key)(self, k);
            }
            self.dirty_settings();
            return;
        }
        let looking = self.settings_find.on;
        match k {
            Key::Escape if looking => {
                self.settings_find = Default::default();
                self.settings_scroll = 0;
            }
            Key::Escape if self.shortcuts_rest() => {}
            Key::Escape => return self.toggle_settings(),
            k if looking => self.settings_find_key(k),
            // (A page that has a field to type in comes first.)
            k if (PAGES[self.settings_page_now() as usize].mods.key)(self, k.clone()) => {}
            Key::Text(t) if t.eq_ignore_ascii_case("q") => return self.toggle_settings(),
            Key::Text(t) if t == "?" && self.settings_ask_keys() => {}
            Key::Text(t) if !t.trim().is_empty() => {
                self.settings_find = find::Find { on: true, ..Default::default() };
                self.settings_find_key(Key::Text(t));
            }
            Key::Up => self.settings_step(false),
            Key::Down => self.settings_step(true),
            Key::PageUp => return self.settings_scroll_by(-6),
            Key::PageDown => return self.settings_scroll_by(6),
            _ => return,
        }
        self.dirty_settings();
    }

    pub(super) fn render_settings(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        if self.settings != Some(i) {
            let d = self.outs[i].drop_mut(Kind::Settings);
            if d.drawn_h.is_some() {
                d.surf.unmap();
                d.drawn_h = None;
                (d.geom, d.pos) = (None, None);
                self.trim_due = true;
            }
            self.outs[i].drop_mut(Kind::Settings).surf.change = Change::Nothing;
            return;
        }
        let view = self.settings_view(i);
        let h = height(&view);
        // Shadows on: room around the panel for its shadow (it's centred,
        // so the margin just grows the surface evenly).
        let m = if N::shadows() { crate::ui::render::deco::SHADOW_MARGIN } else { 0 };
        let g = crate::bar::nowplaying::Geom { margin_left: 0, top: 0, past: 0, w: W + 2 * m, h: h + 2 * m, body_w: W };
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        let screen_h = self.outs[i].screen().1;
        let (blur, frosted) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, shm, drop_hover_target, settings_anim, fade_mgr, .. } = self;
        let (Some(fonts), Some(shm)) = (fonts.as_ref(), shm.as_ref()) else { return };
        let d = outs[i].drop_mut(Kind::Settings);
        if d.surf.surface.is_none() {
            let id = sid(i, Kind::Settings);
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Overlay, "xiq-settings".into(), qh, id);
            surface.set_buffer_scale(1);
            d.surf.surface = Some(surface);
            d.surf.layer = Some(layer);
        }
        if d.geom != Some(g) {
            if let Some(layer) = &d.surf.layer {
                // An unmap resets a layer surface to its just-created state,
                // and niri drops the layer with it: without this a reopened
                // panel can land under windows.
                layer.set_layer(Layer::Overlay);
                // Hung from the top edge alone it is centred across, and how
                // far down it hangs is a margin: it rises without a new picture.
                layer.set_anchor(Anchor::Top);
                layer.set_exclusive_zone(-1); // ignore reserved space (bar / dock): stay on the screen edge
                // Focused as it opens: Escape / Q close it straight away.
                layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
                layer.set_size(up(W + 2 * m, d.surf.sc()), up(h + 2 * m, d.surf.sc()));
            }
            (d.geom, d.pos) = (Some(g), None);
            d.surf.change = Change::Full;
        }
        // Opening: fades in, rising the last few px; closing: the reverse.
        let open = settings_anim.peek(KEY_OPEN).unwrap_or(1.0);
        let pos = (0, hang(screen_h, h + 2 * m, open, d.surf.sc()));
        let moved = d.pos != Some(pos);
        if let Some(layer) = d.surf.layer.as_ref().filter(|_| moved) {
            layer.set_margin(pos.1, 0, 0, 0);
            d.pos = Some(pos);
        }
        if d.surf.request_map() {
            return;
        }
        let hover = drop_hover_target.filter(|t| matches!(t, Target::Setting(..)));
        let drawn = layout(&view, hover, fonts, settings_anim, self.settings_scroll);
        self.settings_scroll = drawn.scroll;
        self.settings_page_h = drawn.content_h;
        let mut items = drawn.items;
        let page_start = drawn.page_start;
        // Another page rises into its place, fading in.
        let turned = settings_anim.peek(KEY_PAGE).unwrap_or(1.0);
        if turned < 1.0 {
            fade(&mut items[page_start..], turned);
            crate::ui::scene::translate_items(&mut items[page_start..], 0, ((1.0 - turned) * 14.0) as u32);
        }
        // (By the compositor, blur and all; else as it is drawn.)
        let veiled = d.surf.veil(fade_mgr.as_ref(), qh, open);
        if open < 1.0 && fade_mgr.is_none() {
            fade(&mut items, open);
        }
        crate::ui::scene::translate_items(&mut items, m, m);
        let shift = |r: Rect| Rect::new(r.x + m, r.y + m, r.w, r.h);
        d.hits = drawn.hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target }).collect();
        // The page's rows draw clipped to their viewport (they scroll).
        let page_clip = Rect::new(SIDE_W + m, PAD + TITLE_H + m, W - SIDE_W, h - 2 * PAD - TITLE_H);
        let input = vec![[m as i32, m as i32, W as i32, h as i32]];
        let changed = match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
            Some(r) => Some(r),
            None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() => {
                match veiled || moved {
                    true => d.surf.recommit(qh, sid(i, Kind::Settings)),
                    false => d.surf.change = Change::Nothing,
                }
                return;
            }
            None => None,
        };
        let frost = d.surf.frost(frosted, &items[..1], fonts);
        d.surf.set_blur(blur.as_ref(), &comp, qh, frost);
        let deco = N::chrome_deco();
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, &comp, qh, sid(i, Kind::Settings), input, changed, |b, clip| {
            // Shadow under, the panel, the outline over it.
            b.clipped(clip).fill(0);
            dc.under(&mut b.clipped(clip), &items[..1.min(items.len())], deco, crate::ui::render::deco::Open::NONE, fonts);
            let r = crate::ui::scene::CpuRenderer::new(fonts);
            r.render(&items[..page_start], &mut b.clipped(clip));
            r.render(&items[page_start..], &mut b.clipped(clip).clipped(page_clip));
            dc.over(&mut b.clipped(clip), deco);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(h);
            d.surf.prev_items = items;
        }
    }
}

#[cfg(test)]
mod tests;
