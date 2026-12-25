//! Settings: one panel for what's per monitor — UI scale and the dock —
//! plus the look (bar background, colours, wallpapers) and, on niri, the
//! compositor's own settings. Opens centred on the focused monitor from the
//! launcher ("Settings"), the bar's right-click menu or `xiq settings`. It
//! takes the keyboard while open: Escape or Q closes it.
//!
//! Monitors are listed as the compositor names them; nothing is assumed.
//!
//! The shell (this file) owns the sidebar, the scroll, the animations and
//! the pointer/keyboard plumbing; each page is a module behind [`PageMod`]
//! with measure/layout/press/key/drag entry points. Pages may be taller
//! than the panel: their rows scroll (wheel) inside a fixed viewport while
//! the panel's height stays the same on every page.

use super::dock::{Edge, Mode};
use super::scale::STEPS;
use super::*;
use crate::ui::scene::{Align, HAlign, Item, Style};
use crate::widgets::mix;

mod display;
pub(super) mod arrange;
mod bar;
mod dock;
mod lock;
mod theme;
pub(super) mod tiles;
pub(super) mod monitors;
pub(super) mod keybinds;
pub(super) mod effects;
pub(super) mod layout;
pub(super) mod autostart;
pub(super) mod input;
mod xic;

/// The sidebar (monitors and their pages, then the shared pages) and the
/// page beside it.
const SIDE_W: u32 = 210;
const W: u32 = SIDE_W + 640;
const PAD: u32 = 24;
const SIDE_PAD: u32 = 12;
const SIDE_HEAD: u32 = 28;
const SIDE_ROW: u32 = 32;
const SIDE_GAP: u32 = 10;
/// The page's title row.
const TITLE_H: u32 = 48;

/// The pages: per monitor (display, bar, dock), for all of them (lock,
/// theme), then niri's own — shown only while the niri backend is active —
/// and xic's, while on xic.
const PAGES: [&str; 12] = ["Display", "Bar", "Dock", "Lock & idle", "Theme", "Monitors", "Keybinds", "Autostart", "Input", "Effects", "Layout", "Settings"];
const PAGE_DISPLAY: u8 = 0;
const PAGE_BAR: u8 = 1;
const PAGE_DOCK: u8 = 2;
const PAGE_LOCK: u8 = 3;
const PAGE_THEME: u8 = 4;
const PAGE_MONITORS: u8 = 5;
const PAGE_KEYBINDS: u8 = 6;
const PAGE_AUTOSTART: u8 = 7;
const PAGE_INPUT: u8 = 8;
const PAGE_EFFECTS: u8 = 9;
const PAGE_LAYOUT: u8 = 10;
const PAGE_XIC: u8 = 11;
/// So many rows of a page show without scrolling.
const PAGE_ROWS: u32 = 13;
const ROW_H: u32 = 40;
const SEG_H: u32 = 28;
/// Row arithmetic in the pages' signed (scrolled) coordinates.
const ROW_I: i32 = ROW_H as i32;

/// What a press on the panel does (per-monitor ones act on the selected
/// monitor's tab).
///
/// Kind-byte ranges reserved for the niri pages — each page's acts stay in
/// its range as `code`/`from_code` grow with them: Monitors 30–39, Keybinds
/// 40–49, Autostart 50–59, Input 60–69, Effects 70–79, Layout 80–89.
/// Existing kinds 0–25 are unchanged; Nav stays 24.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Show monitor k's settings.
    Tab(u8),
    Scale(u8),
    BarNp,
    BarWs,
    BarClock,
    /// The clock pill's behaviour (always / autohide / dodge).
    ClockMode(u8),
    /// Reserve the bar's space (windows tile below it).
    Reserve,
    DockOn,
    DockEdge(u8),
    DockMode(u8),
    /// Reserve the dock's space.
    DockReserve,
    BarLook(u8),
    Colours,
    Wallpapers,
    /// Outline around xiq's surfaces: off / subtle / accent.
    Outline(u8),
    /// Drop shadows under them.
    Shadow,
    /// Frosted (see-through) accents everywhere.
    FrostAccents,
    /// Frame-rate cap: index into `N::FPS_CHOICES`.
    Fps(u8),
    /// Frosted contents (text, marks, accents) everywhere.
    FrostContents,
    /// Frost the bar family where the compositor blurs.
    FrostOnBlur,
    /// Lock after idle: index into `idle::LOCK_CHOICES`.
    LockAfter(u8),
    /// Screens off after the lock: index into `idle::OFF_CHOICES`.
    ScreensOff(u8),
    /// The bar's style on this monitor (`BAR_STYLES`).
    BarStyle(u8),
    /// Show monitor k's page p (the sidebar).
    Nav(u8, u8),
    /// Dragged applets snap (edges, the bar, each other).
    Snap,
    /// Frosting everywhere: off / accents / everything (contents).
    Frost(u8),
    /// Monitors page (kinds 30–39): drag monitor k on the canvas.
    MonDrag(u8),
    /// Resolution/refresh: 0 = auto, else mode index + 1.
    MonMode(u8),
    /// niri output scale: index into the page's choices.
    MonScale(u8),
    /// Output transform: index into the page's choices.
    MonTransform(u8),
    /// Enable / disable the selected output.
    MonOn,
    /// Persist the arrangement to host.kdl.
    MonApply,
    /// Revert the live preview.
    MonCancel,
    /// Re-read niri's outputs.
    MonRefresh,
    // ---- Keybinds page (kind bytes 40–49) ----
    /// Add a new bind (opens the edit form).
    KbAdd,
    /// Select/bind row `a` in the filtered list (opens its edit form).
    KbSelect(u8),
    /// Delete the bind being edited.
    KbDelete,
    /// Record a key combo (starts key capture).
    KbRecord,
    /// Save the edit form to settings.kdl.
    KbSave,
    /// Cancel the edit form.
    KbCancel,
    /// Set the action to catalog index `a`.
    KbAction(u8),
    /// Focus text field `a` (0 search, 1 command, 2 argument, 3 cooldown).
    KbField(u8),
    /// Toggle the bind's `repeat` option.
    KbRepeat,
    /// Toggle the bind's `allow-when-locked` option.
    KbLocked,
    // ---- Effects page (kind bytes 70–79) ----
    /// Toggle blur on/off.
    EffBlur,
    /// Blur passes: index into the page's choices.
    EffPasses(u8),
    /// Blur offset: index into the page's choices.
    EffOffset(u8),
    /// Blur noise: index into the page's choices.
    EffNoise(u8),
    /// Blur saturation: index into the page's choices.
    EffSat(u8),
    /// Active-window opacity: index into the page's choices.
    EffOpActive(u8),
    /// Inactive-window opacity: index into the page's choices.
    EffOpInactive(u8),
    /// Corner radius: index into the page's choices.
    EffRadius(u8),
    /// Add the typed app-id exclusion.
    EffExclAdd,
    /// Remove exclusion `a`.
    EffExclRemove(u8),
    // ---- Layout page (kind bytes 80–89) ----
    /// Gaps: index into the page's choices.
    LayGaps(u8),
    /// Default column width: index into the page's choices (0 = auto).
    LayDefault(u8),
    /// Add the typed preset proportion.
    LayPresetAdd,
    /// Remove preset width `a`.
    LayPresetRemove(u8),
    // ---- The Display page's night light (kind bytes 26–29) ----
    Night,
    /// The warmth slider.
    NightWarmth,
    /// The schedule: `a` 0 on or off, 1 from, 2 until; `b` 0 earlier, 1 later.
    NightHours(u8, u8),
    /// This monitor has it.
    NightHere,
    // ---- xic page (kind bytes 90–92) ----
    /// Step setting `a` down (`b` 0) or up.
    XicStep(u8, u8),
    /// Give setting `a` its choice `b`.
    XicChoose(u8, u8),
    /// Put setting `a` back to its default.
    XicReset(u8),
    // ---- the Bar page's size and parts (kind bytes 93–100) ----
    BarDate,
    /// Its width, height and icons: index into `bar::size`'s choices.
    BarWidth(u8),
    BarHeight(u8),
    BarZoom(u8),
    /// Part `a` (of `Part::ALL`): shown, with its text, and dragged about.
    PartShown(u8),
    PartText(u8),
    PartMove(u8),
    /// All of them as they usually are.
    PartsUsual,
    // ---- Autostart page (kind bytes 50–59) ----
    /// Select entry `k` in the list.
    AsSelect(u8),
    /// Add a new managed entry.
    AsAdd,
    /// Edit the selected managed entry.
    AsEdit,
    /// Remove the selected managed entry.
    AsRemove,
    /// Enable / disable the selected managed entry.
    AsToggle,
    /// Commit the command editor.
    AsSave,
    /// Cancel the command editor.
    AsCancel,
    /// Re-read the sources.
    AsRefresh,
    // ---- Input page (kind byte 60; `a` = control, `b` = value) ----
    /// Input / cursor control `a` with value `b`.
    Input(u8, u8),
}

impl Act {
    fn code(self) -> (u8, u8, u8) {
        match self {
            Act::Tab(k) => (0, k, 0),
            Act::Scale(s) => (1, s, 0),
            Act::BarNp => (2, 0, 0),
            Act::BarClock => (3, 0, 0),
            Act::ClockMode(m) => (4, m, 0),
            Act::Reserve => (5, 0, 0),
            Act::DockOn => (6, 0, 0),
            Act::DockEdge(e) => (7, e, 0),
            Act::DockMode(m) => (8, m, 0),
            Act::DockReserve => (9, 0, 0),
            Act::BarLook(l) => (10, l, 0),
            Act::Colours => (11, 0, 0),
            Act::Wallpapers => (12, 0, 0),
            Act::BarWs => (13, 0, 0),
            Act::Outline(m) => (14, m, 0),
            Act::Shadow => (15, 0, 0),
            Act::FrostAccents => (16, 0, 0),
            Act::Fps(k) => (17, k, 0),
            Act::FrostContents => (18, 0, 0),
            Act::LockAfter(k) => (19, k, 0),
            Act::ScreensOff(k) => (20, k, 0),
            Act::BarStyle(s) => (21, s, 0),
            Act::Nav(k, p) => (24, k, p),
            Act::Snap => (25, 0, 0),
            Act::FrostOnBlur => (23, 0, 0),
            Act::Night => (26, 0, 0),
            Act::NightWarmth => (27, 0, 0),
            Act::NightHours(a, b) => (28, a, b),
            Act::NightHere => (29, 0, 0),
            Act::Frost(k) => (22, k, 0),
            Act::MonDrag(k) => (30, k, 0),
            Act::MonMode(c) => (32, c, 0),
            Act::MonScale(k) => (33, k, 0),
            Act::MonTransform(k) => (34, k, 0),
            Act::MonOn => (35, 0, 0),
            Act::MonApply => (36, 0, 0),
            Act::MonCancel => (37, 0, 0),
            Act::MonRefresh => (38, 0, 0),
            Act::KbAdd => (40, 0, 0),
            Act::KbSelect(i) => (41, i, 0),
            Act::KbDelete => (42, 0, 0),
            Act::KbRecord => (43, 0, 0),
            Act::KbSave => (44, 0, 0),
            Act::KbCancel => (45, 0, 0),
            Act::KbAction(a) => (46, a, 0),
            Act::KbField(f) => (47, f, 0),
            Act::KbRepeat => (48, 0, 0),
            Act::KbLocked => (49, 0, 0),
            Act::EffBlur => (70, 0, 0),
            Act::EffPasses(i) => (71, i, 0),
            Act::EffOffset(i) => (72, i, 0),
            Act::EffNoise(i) => (73, i, 0),
            Act::EffSat(i) => (74, i, 0),
            Act::EffOpActive(i) => (75, i, 0),
            Act::EffOpInactive(i) => (76, i, 0),
            Act::EffRadius(i) => (77, i, 0),
            Act::EffExclAdd => (78, 0, 0),
            Act::EffExclRemove(i) => (79, i, 0),
            Act::LayGaps(i) => (80, i, 0),
            Act::LayDefault(i) => (81, i, 0),
            Act::LayPresetAdd => (82, 0, 0),
            Act::LayPresetRemove(i) => (83, i, 0),
            Act::XicStep(i, up) => (90, i, up),
            Act::XicChoose(i, k) => (91, i, k),
            Act::XicReset(i) => (92, i, 0),
            Act::BarDate => (93, 0, 0),
            Act::BarWidth(k) => (94, k, 0),
            Act::BarHeight(k) => (95, k, 0),
            Act::BarZoom(k) => (96, k, 0),
            Act::PartShown(p) => (97, p, 0),
            Act::PartText(p) => (98, p, 0),
            Act::PartMove(p) => (99, p, 0),
            Act::PartsUsual => (100, 0, 0),
            Act::AsSelect(k) => (50, k, 0),
            Act::AsAdd => (51, 0, 0),
            Act::AsEdit => (52, 0, 0),
            Act::AsRemove => (53, 0, 0),
            Act::AsToggle => (54, 0, 0),
            Act::AsSave => (55, 0, 0),
            Act::AsCancel => (56, 0, 0),
            Act::AsRefresh => (57, 0, 0),
            Act::Input(a, b) => (60, a, b),
        }
    }
    fn from_code((k, a, b): (u8, u8, u8)) -> Option<Act> {
        Some(match k {
            0 => Act::Tab(a),
            1 => Act::Scale(a),
            2 => Act::BarNp,
            3 => Act::BarClock,
            4 => Act::ClockMode(a),
            5 => Act::Reserve,
            6 => Act::DockOn,
            7 => Act::DockEdge(a),
            8 => Act::DockMode(a),
            9 => Act::DockReserve,
            10 => Act::BarLook(a),
            11 => Act::Colours,
            12 => Act::Wallpapers,
            13 => Act::BarWs,
            14 => Act::Outline(a),
            15 => Act::Shadow,
            16 => Act::FrostAccents,
            17 => Act::Fps(a),
            18 => Act::FrostContents,
            19 => Act::LockAfter(a),
            20 => Act::ScreensOff(a),
            21 => Act::BarStyle(a),
            24 => Act::Nav(a, b),
            25 => Act::Snap,
            23 => Act::FrostOnBlur,
            26 => Act::Night,
            27 => Act::NightWarmth,
            28 => Act::NightHours(a, b),
            29 => Act::NightHere,
            22 => Act::Frost(a),
            30 => Act::MonDrag(a),
            32 => Act::MonMode(a),
            33 => Act::MonScale(a),
            34 => Act::MonTransform(a),
            35 => Act::MonOn,
            36 => Act::MonApply,
            37 => Act::MonCancel,
            38 => Act::MonRefresh,
            40 => Act::KbAdd,
            41 => Act::KbSelect(a),
            42 => Act::KbDelete,
            43 => Act::KbRecord,
            44 => Act::KbSave,
            45 => Act::KbCancel,
            46 => Act::KbAction(a),
            47 => Act::KbField(a),
            48 => Act::KbRepeat,
            49 => Act::KbLocked,
            50 => Act::AsSelect(a),
            51 => Act::AsAdd,
            52 => Act::AsEdit,
            53 => Act::AsRemove,
            54 => Act::AsToggle,
            55 => Act::AsSave,
            56 => Act::AsCancel,
            57 => Act::AsRefresh,
            60 => Act::Input(a, b),
            70 => Act::EffBlur,
            71 => Act::EffPasses(a),
            72 => Act::EffOffset(a),
            73 => Act::EffNoise(a),
            74 => Act::EffSat(a),
            75 => Act::EffOpActive(a),
            76 => Act::EffOpInactive(a),
            77 => Act::EffRadius(a),
            78 => Act::EffExclAdd,
            79 => Act::EffExclRemove(a),
            80 => Act::LayGaps(a),
            81 => Act::LayDefault(a),
            82 => Act::LayPresetAdd,
            83 => Act::LayPresetRemove(a),
            90 => Act::XicStep(a, b),
            91 => Act::XicChoose(a, b),
            92 => Act::XicReset(a),
            93 => Act::BarDate,
            94 => Act::BarWidth(a),
            95 => Act::BarHeight(a),
            96 => Act::BarZoom(a),
            97 => Act::PartShown(a),
            98 => Act::PartText(a),
            99 => Act::PartMove(a),
            100 => Act::PartsUsual,
            _ => return None,
        })
    }
    fn target(self) -> Target {
        let (k, a, b) = self.code();
        Target::Setting(k, a, b)
    }
}

/// One monitor's settings as the panel shows them.
#[derive(Clone, Debug, PartialEq)]
pub struct Mon {
    pub name: String,
    /// Its background look (its own, else the shared one).
    pub look: u8,
    pub size: (u32, u32),
    pub scale: f32,
    pub bar: super::scale::BarMon,
    pub dock_on: bool,
    pub dock_edge: Edge,
    pub dock_mode: Mode,
    pub dock_reserve: bool,
}

/// Everything the panel shows.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub mons: Vec<Mon>,
    /// The monitor the panel is on, and the tab shown.
    pub here: usize,
    pub sel: usize,
    /// The page shown (`PAGES`).
    pub page: u8,
    /// The part of its bar that is being dragged, and those that this machine
    /// has nothing to show for.
    pub carry: Option<arrange::Carry>,
    pub missing: Vec<crate::bar::parts::Part>,
    pub bar_look: u8,
    pub idle: super::idle::IdlePrefs,
    pub night: crate::services::nightlight::Kept,
    /// The niri backend is active: its section and pages show.
    pub niri: bool,
    /// xic's settings, while on xic: its section and page show.
    pub xic: Option<Vec<crate::services::compositor::Setting>>,
    /// The Monitors page's data (a snapshot; its layout stays pure).
    pub monitors: monitors::PageView,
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

/// The panel's motion: each switch's knob, each row's highlight, the panel
/// fading in as it opens. Layout asks for a control's value toward its
/// target; the main loop steps them.
#[derive(Default)]
pub struct SetAnim {
    tweens: std::cell::RefCell<std::collections::HashMap<u32, crate::ui::anim::Tween>>,
    /// Fading out: the panel goes once that's done.
    pub closing: bool,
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
            moved |= t.step(dt);
        }
        moved
    }

    /// Opening: forget the last time's controls (they start where they
    /// are) and fade the panel in.
    pub fn open(&mut self) {
        self.closing = false;
        let m = self.tweens.get_mut();
        m.clear();
        let mut t = crate::ui::anim::Tween::out_cubic(0.0, 0.18);
        t.to(1.0);
        m.insert(KEY_OPEN, t);
    }

    /// Closing: fade out (and sink a little) from wherever it is.
    pub fn close(&mut self) {
        self.closing = true;
        let m = self.tweens.get_mut();
        let from = m.get(&KEY_OPEN).map_or(1.0, |t| t.value());
        let mut t = crate::ui::anim::Tween::out_cubic(from, 0.14);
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
const KEY_OPEN: u32 = 3 << 24;
const KEY_PART: u32 = 4 << 24;

// ---- the page seam -------------------------------------------------------

/// A page module's entry points. The shell calls `measure` to clamp the
/// scroll, `layout` to draw the rows (through [`Ctx`], which scrolls and
/// clips them), `press` for a control's action (true when it handled the
/// act), `key` for a raw key while the page captures the keyboard, and
/// `drag` for a pointer drag on one of its targets.
pub(super) struct PageMod {
    pub measure: fn(&View, &Mon) -> u32,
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

/// Pages with nothing to say yet (the niri placeholders, the existing
/// pages' keyboard and drag).
pub(super) fn no_key(_: &mut AppState, _: crate::launcher::Key) -> bool {
    false
}
pub(super) fn no_drag(_: &mut AppState, _: Target, _: DragPhase) -> bool {
    false
}
pub(super) fn no_capture(_: &mut AppState, _: String) -> bool {
    false
}

/// The pages in `PAGES` order. A new page: its own module with a `PageMod`,
/// registered here (the niri placeholders share one until T3–T6 land).
const PAGE_MODS: [PageMod; 12] = [
    display::PAGE,
    bar::PAGE,
    dock::PAGE,
    lock::PAGE,
    theme::PAGE,
    monitors::PAGE, // Monitors (T3)
    keybinds::PAGE, // Keybinds (T4)
    autostart::PAGE, // Autostart (T5)
    input::PAGE, // Input (T5)
    effects::PAGE, // Effects (T6)
    layout::PAGE, // Layout (T6)
    xic::PAGE,
];
// (The registry is positional: pin its first entries to their indices.)
const _: () = assert!(PAGE_DISPLAY == 0 && PAGE_BAR == 1 && PAGE_DOCK == 2 && PAGE_LOCK == 3 && PAGE_THEME == 4);

/// What a page draws with: the shared row helpers, positioned in the
/// page's content box. `y` is the next row's top with the scroll applied
/// (it may sit above the viewport); the helpers clip every rect to the
/// viewport, so scrolled-away rows draw nothing and receive no presses.
pub(super) struct Ctx<'a> {
    pub items: &'a mut Vec<Item>,
    pub hits: &'a mut Vec<Hit>,
    pub hover: Option<Target>,
    pub anim: &'a SetAnim,
    pub fonts: &'a FontSet,
    /// The page's content box (fixed while the rows scroll inside it).
    pub vp: Rect,
    pub x0: u32,
    pub x1: u32,
    pub y: i32,
    pub scroll: u32,
}

impl Ctx<'_> {
    /// A row's rect, skipped when fully outside the viewport. Partially
    /// visible rows keep their natural geometry (the render clips them to
    /// the viewport); only the top clamps at 0, where a scrolled row's
    /// coordinates would go negative. (An item taller than the viewport's
    /// top offset, scrolled past the top, keeps its clamped rect's centre:
    /// a tall canvas — T3's monitors — should clip its own geometry.)
    pub fn vr(&self, x: u32, y: i32, w: u32, h: u32) -> Option<Rect> {
        let bottom = y + h as i32;
        if bottom <= self.vp.y as i32 || y >= self.vp.bottom() as i32 {
            return None;
        }
        let y = y.max(0) as u32;
        Some(Rect::new(x, y, w, (bottom - y as i32) as u32))
    }

    /// A pointer target: the visible part of its rect (presses can't land
    /// on a scrolled-away sliver).
    fn hr(&self, r: Rect) -> Rect {
        let y = r.y.max(self.vp.y);
        let bottom = r.bottom().min(self.vp.bottom());
        Rect::new(r.x, y, r.w, bottom.saturating_sub(y))
    }

    /// A control's vertical centre within its row.
    pub fn mid(&self, y: i32) -> i32 {
        y + (ROW_H as i32 - SEG_H as i32) / 2
    }

    pub fn text(&mut self, r: Rect, t: &str, col: [u8; 4], size: f32, tracking: f32, halign: HAlign) {
        self.items.push(Item::Text {
            rect: r,
            text: self.fonts.elide(Family::Sans, t, size, r.w),
            color: col,
            size,
            family: Family::Sans,
            tracking,
            halign,
            valign: Align::Center,
            clip: false,
            tag: None,
        });
    }

    /// Segmented control: labels in equal cells, the chosen one in accent.
    pub fn seg(&mut self, x: u32, y: i32, cell: u32, labels: &[String], on: Option<usize>, act: &dyn Fn(usize) -> Act) {
        let Some(r0) = self.vr(x, y, cell * labels.len() as u32, SEG_H) else { return };
        self.items.push(Item::Panel { rect: r0, style: Style::default().bg(N::track()).radius((SEG_H / 2) as f32), tag: None });
        // The highlight slides from the old choice to the new (keyed by the
        // row's action kind and its unscrolled place), the labels' colours
        // cross-fading under it.
        let row_key = 2 << 24 | (act(0).code().0 as u32) << 16 | ((y + self.scroll as i32) as u32 & 0xffff);
        let pos = on.map(|k| self.anim.get(row_key, k as f32));
        for k in 0..labels.len() {
            let Some(r) = self.vr(x + k as u32 * cell, y, cell, SEG_H) else { continue };
            let t = act(k).target();
            if self.hover == Some(t) && on != Some(k) {
                self.items.push(Item::Pill { x: r.x as f32 + 2.0, y: r.y as f32 + 2.0, w: r.w as f32 - 4.0, h: r.h as f32 - 4.0, color: N::hover_tint() });
            }
            let r = self.hr(r);
            self.hits.push(Hit { area: r, track: r, target: t });
        }
        if let Some(p) = pos {
            // (A pill's float coordinates survive the scroll; the render
            // clips it to the viewport.)
            let py = y as f32 + 2.0;
            if py + SEG_H as f32 - 4.0 > self.vp.y as f32 && py < self.vp.bottom() as f32 {
                self.items.push(Item::Pill { x: x as f32 + p * cell as f32 + 2.0, y: py, w: cell as f32 - 4.0, h: SEG_H as f32 - 4.0, color: N::accent() });
            }
        }
        for (k, l) in labels.iter().enumerate() {
            let Some(r) = self.vr(x + k as u32 * cell, y, cell, SEG_H) else { continue };
            let t = act(k).target();
            let under = pos.map_or(0.0, |p| (1.0 - (p - k as f32).abs()).clamp(0.0, 1.0));
            let rest = if self.hover == Some(t) { N::fg_on(&[N::track(), N::hover_tint()]) } else { N::dim_on(&[N::track()]) };
            self.text(r, l, mix(rest, N::on_accent(), under), 12.0, 0.0, HAlign::Center);
        }
    }

    pub fn switch_if(&mut self, x: u32, y: i32, on: bool, t: Target, enabled: bool) {
        let ry = y + (ROW_H as i32 - 24) / 2;
        if !enabled {
            // Greyed out: off, no target.
            if let Some(r) = self.vr(x, ry, 46, 24) {
                self.items.push(Item::Pill { x: r.x as f32, y: r.y as f32, w: r.w as f32, h: r.h as f32, color: N::hover_tint() });
                self.items.push(Item::Pill { x: (r.x + 2) as f32, y: (r.y + 2) as f32, w: 20.0, h: 20.0, color: N::dot() });
            }
            return;
        }
        // The knob slides across, the track fading to the accent.
        let f = self.anim.get(key_switch(t), on as u8 as f32);
        let off = if self.hover == Some(t) { N::dot() } else { N::track() };
        if ry + 24 > self.vp.y as i32 && ry < self.vp.bottom() as i32 {
            self.items.push(Item::Pill { x: x as f32, y: ry as f32, w: 46.0, h: 24.0, color: mix(off, N::accent(), f) });
            let kx = x as f32 + 2.0 + f * (46.0 - 24.0);
            self.items.push(Item::Pill { x: kx, y: (ry + 2) as f32, w: 20.0, h: 20.0, color: mix(N::fg(), N::on_accent(), f) });
        }
        if let Some(r) = self.vr(x, ry, 46, 24) {
            let r = self.hr(r);
            self.hits.push(Hit { area: r, track: r, target: t });
        }
    }

    pub fn switch(&mut self, x: u32, y: i32, on: bool, t: Target) {
        self.switch_if(x, y, on, t, true);
    }

    /// A setting's name, with a quiet line under it when it needs one.
    pub fn label(&mut self, y: i32, name: &str, sub: &str) {
        if sub.is_empty() {
            if let Some(r) = self.vr(self.x0, y, 220, ROW_H) {
                self.text(r, name, N::fg(), 13.0, 0.0, HAlign::Left);
            }
        } else {
            if let Some(r) = self.vr(self.x0, y, 220, ROW_H / 2 + 4) {
                self.text(r, name, N::fg(), 13.0, 0.0, HAlign::Left);
            }
            if let Some(r) = self.vr(self.x0, y + ROW_H as i32 / 2, 300, ROW_H / 2 - 4) {
                self.text(r, sub, N::dim(), 11.0, 0.0, HAlign::Left);
            }
        }
    }

    pub fn button(&mut self, x: u32, y: i32, w: u32, h: u32, label: &str, act: Act) {
        let Some(r) = self.vr(x, y, w, h) else { return };
        let t = act.target();
        let bg = if self.hover == Some(t) { N::sel_tint() } else { N::hover_tint() };
        self.items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius((r.h / 2) as f32), tag: None });
        self.text(r, label, N::fg(), 13.0, 0.0, HAlign::Center);
        let r = self.hr(r);
        self.hits.push(Hit { area: r, track: r, target: t });
    }

    /// A single-line text field: shows `text` (or a dim placeholder), tinted
    /// while focused; the whole field is a press target (to focus it).
    pub fn field(&mut self, x: u32, y: i32, w: u32, text: &str, placeholder: &str, focused: bool, act: Act) {
        let Some(r) = self.vr(x, y, w, SEG_H) else { return };
        let bg = if focused { N::sel_tint() } else { N::hover_tint() };
        self.items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius((SEG_H / 2) as f32), tag: None });
        let empty = text.is_empty();
        let shown = if empty { placeholder } else { text };
        self.text(r, shown, if empty { N::dim() } else { N::fg() }, 12.0, 0.0, HAlign::Left);
        let r = self.hr(r);
        let t = act.target();
        self.hits.push(Hit { area: r, track: r, target: t });
    }
}

/// A laid-out panel: the display list, its pointer targets, where the
/// page's items start (the fixed chrome ends — they draw clipped to the
/// viewport), the page content's full height, and the scroll applied.
pub struct Drawn {
    pub items: Vec<Item>,
    pub hits: Vec<Hit>,
    pub page_start: usize,
    pub content_h: u32,
    pub scroll: u32,
}

/// The panel's height: the tallest page, or the sidebar if it's taller
/// (it grows with the monitors and the niri section) — the same on every
/// page, so switching pages never resizes it.
pub fn height(v: &View) -> u32 {
    let page = PAD + TITLE_H + PAGE_ROWS * ROW_H + PAD;
    let mons = v.mons.len().max(1) as u32;
    let mut side = PAD + mons * (SIDE_HEAD + PAGE_LOCK as u32 * SIDE_ROW + SIDE_GAP) + SIDE_HEAD + 2 * SIDE_ROW;
    if v.niri {
        side += SIDE_GAP + SIDE_HEAD + (PAGE_LAYOUT - PAGE_MONITORS + 1) as u32 * SIDE_ROW;
    }
    if v.xic.is_some() {
        side += SIDE_GAP + SIDE_HEAD + SIDE_ROW;
    }
    side += PAD;
    page.max(side)
}

/// The page's content box: right of the sidebar, under the title, inside
/// the panel's padding. Rows scroll within it; it never moves.
fn viewport(v: &View) -> Rect {
    Rect::new(SIDE_W, PAD + TITLE_H, W - SIDE_W, height(v) - 2 * PAD - TITLE_H)
}

/// Display list + pointer targets, the page's rows scrolled by `scroll`
/// (clamped to the content).
pub fn layout(v: &View, hover: Option<Target>, fonts: &FontSet, anim: &SetAnim, scroll: u32) -> Drawn {
    let h = height(v);
    let vp = viewport(v);
    let mut items = vec![Item::Panel { rect: Rect::new(0, 0, W, h), style: Style::default().bg(N::menu_bg()).radius(20.0), tag: None }];
    let mut hits = Vec::new();
    let text = |r: Rect, t: &str, col, size, tracking, halign| Item::Text {
        rect: r,
        text: fonts.elide(Family::Sans, t, size, r.w),
        color: col,
        size,
        family: Family::Sans,
        tracking,
        halign,
        valign: Align::Center,
        clip: false,
        tag: None,
    };

    // ---- the sidebar: each monitor and its pages, the shared ones, niri's.
    items.push(Item::Panel { rect: Rect::new(0, 0, SIDE_W, h), style: Style::default().bg(N::hover_tint()).radius(20.0), tag: None });
    let (sx, sw) = (SIDE_PAD, SIDE_W - 2 * SIDE_PAD);
    let side = N::hover_tint();
    let side_head = |items: &mut Vec<Item>, y: u32, s: &str, right: &str| {
        items.push(text(Rect::new(sx + 10, y, sw - 10, SIDE_HEAD), &s.to_uppercase(), N::small_on(&[side]), 11.0, 1.5, HAlign::Left));
        if !right.is_empty() {
            items.push(text(Rect::new(sx, y, sw - 8, SIDE_HEAD), right, N::small_on(&[side]), 10.0, 0.0, HAlign::Right));
        }
    };
    let side_row = |items: &mut Vec<Item>, hits: &mut Vec<Hit>, y: u32, s: &str, act: Act, on: bool| {
        let r = Rect::new(sx, y, sw, SIDE_ROW - 2);
        let t = act.target();
        let f = anim.get(key_switch(t), on as u8 as f32);
        let bg = mix(if hover == Some(t) { N::hover_tint() } else { [0, 0, 0, 0] }, N::sel_tint(), f);
        if bg[3] > 0 {
            items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius(10.0), tag: None });
        }
        items.push(text(Rect::new(r.x + 14, r.y, r.w - 18, r.h), s, mix(N::small_on(&[side]), N::small_fg_on(&[side, bg]), f.max((hover == Some(t)) as u8 as f32)), 13.0, 0.0, HAlign::Left));
        hits.push(Hit { area: r, track: r, target: t });
    };
    let mut sy = PAD;
    for (k, m) in v.mons.iter().enumerate() {
        // (The monitor the panel is on marked with a dot.)
        let name = if k == v.here { format!("{} \u{2022}", m.name) } else { m.name.clone() };
        side_head(&mut items, sy, &name, &format!("{}\u{00d7}{}", m.size.0, m.size.1));
        sy += SIDE_HEAD;
        for (p, label) in PAGES.iter().enumerate().take(PAGE_LOCK as usize) {
            side_row(&mut items, &mut hits, sy, label, Act::Nav(k as u8, p as u8), v.sel == k && v.page == p as u8);
            sy += SIDE_ROW;
        }
        sy += SIDE_GAP;
    }
    side_head(&mut items, sy, "All monitors", "");
    sy += SIDE_HEAD;
    for p in [PAGE_LOCK, PAGE_THEME] {
        side_row(&mut items, &mut hits, sy, PAGES[p as usize], Act::Nav(v.sel as u8, p), v.page == p);
        sy += SIDE_ROW;
    }
    if v.niri {
        sy += SIDE_GAP;
        side_head(&mut items, sy, "niri", "");
        sy += SIDE_HEAD;
        for p in PAGE_MONITORS..=PAGE_LAYOUT {
            side_row(&mut items, &mut hits, sy, PAGES[p as usize], Act::Nav(v.sel as u8, p), v.page == p);
            sy += SIDE_ROW;
        }
    }

    if v.xic.is_some() {
        sy += SIDE_GAP;
        side_head(&mut items, sy, "xic", "");
        sy += SIDE_HEAD;
        side_row(&mut items, &mut hits, sy, PAGES[PAGE_XIC as usize], Act::Nav(v.sel as u8, PAGE_XIC), v.page == PAGE_XIC);
    }

    // ---- the page: its title (fixed), then its rows (scrolling).
    let Some(m) = v.mons.get(v.sel) else {
        let page_start = items.len();
        return Drawn { items, hits, page_start, content_h: 0, scroll: 0 };
    };
    let (x0, x1) = (SIDE_W + PAD, W - PAD);
    let title = if v.page < PAGE_LOCK { format!("{} \u{00b7} {}", PAGES[v.page as usize], m.name) } else { PAGES[v.page as usize].to_string() };
    items.push(text(Rect::new(x0, PAD, x1 - x0, TITLE_H - 12), &title, N::fg(), 17.0, 0.0, HAlign::Left));
    let page_start = items.len();
    let pm = &PAGE_MODS[v.page as usize];
    let content_h = (pm.measure)(v, m);
    let scroll = scroll.min(content_h.saturating_sub(vp.h));
    let mut c = Ctx { items: &mut items, hits: &mut hits, hover, anim, fonts, vp, x0, x1, y: vp.y as i32 - scroll as i32, scroll };
    (pm.layout)(&mut c, v, m);
    if content_h > vp.h {
        // How much there is, and which part of it shows.
        let (whole, seen) = (content_h as f32, vp.h as f32);
        let (y, h) = (vp.y + (scroll as f32 / whole * seen) as u32, (seen * seen / whole) as u32);
        items.push(Item::Panel { rect: Rect::new(W - 11, y, 4, h), style: Style::default().bg(N::track()).radius(2.0), tag: None });
    }
    Drawn { items, hits, page_start, content_h, scroll }
}

impl AppState {
    fn settings_view(&self, here: usize) -> View {
        let named: Vec<usize> = (0..self.outs.len()).filter(|&i| !self.outs[i].name.is_empty()).collect();
        let here_k = named.iter().position(|&i| i == here).unwrap_or(0);
        View {
            mons: named
                .iter()
                .map(|&i| {
                    let o = &self.outs[i];
                    Mon {
                        name: o.name.clone(),
                        look: self.bar_prefs.of(&o.name).look.unwrap_or(N::bar_look()),
                        size: (o.screen_px.max(o.geom_w), o.geom_h),
                        scale: o.ui_scale(),
                        bar: self.bar_prefs.of(&o.name),
                        dock_on: self.dock_on(i),
                        dock_edge: self.dock_edge(i),
                        dock_mode: self.dock_mode(i),
                        dock_reserve: self.dock_reserve(i),
                    }
                })
                .collect(),
            here: here_k,
            sel: self.settings_tab.unwrap_or(here_k).min(named.len().saturating_sub(1)),
            page: self.settings_page_now(),
            carry: self.settings_carry,
            missing: {
                use crate::bar::parts::Part;
                let none = [(Part::Battery, self.sys_stats.battery.is_none()), (Part::Brightness, !self.model.has_backlight)];
                none.into_iter().filter(|(_, none)| *none).map(|(part, _)| part).collect()
            },
            bar_look: N::bar_look(),
            idle: self.idle_prefs,
            night: self.night.as_ref().map(|n| (**n).clone()).unwrap_or_default(),
            niri: self.backend.as_ref().is_some_and(|b| b.name() == "niri"),
            xic: self.backend.as_ref().filter(|b| b.name() == "xic").map(|b| {
                let kept = |s: &crate::services::compositor::Setting| crate::services::compositor::Setting { kept: b.keeps(&s.name), ..s.clone() };
                b.settings().iter().map(kept).collect()
            }),
            monitors: self.settings_monitors.view(),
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

    /// Page `p`, or the nearest there is: niri's pages only while niri is
    /// active, xic's only on xic.
    fn settings_reachable(&self, p: u8) -> u8 {
        let name = self.backend.as_ref().map_or("", |b| b.name());
        match p {
            PAGE_XIC if name == "xic" => p,
            PAGE_MONITORS..=PAGE_LAYOUT if name == "niri" => p,
            _ => p.min(PAGE_THEME),
        }
    }

    fn settings_page_now(&self) -> u8 {
        self.settings_reachable(self.settings_page)
    }

    /// A page became the shown one: let it load its data (Monitors reads
    /// niri's outputs). Kept here so the page seam's entry points stay pure.
    fn settings_page_opened(&mut self, p: u8) {
        if p == PAGE_MONITORS {
            monitors::refresh(self);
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

    /// Index of the `k`th named monitor (the panel lists only named ones).
    fn settings_out(&self, k: u8) -> Option<usize> {
        self.outs.iter().enumerate().filter(|(_, o)| !o.name.is_empty()).nth(k as usize).map(|(i, _)| i)
    }

    /// Open (on the focused monitor) or close the panel.
    pub(super) fn toggle_settings(&mut self) {
        if self.settings.is_some() {
            // Fade out first (`finish_settings_close` takes it away).
            if !self.settings_anim.closing {
                self.settings_anim.close();
                self.settings_capture = None;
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
        self.settings_scroll = 0;
        self.settings_capture = None;
        (self.settings_drag, self.settings_carry) = (None, None);
        let p = self.settings_page_now();
        self.settings_page_opened(p);
        self.outs[i].drop_mut(Kind::Settings).surf.change = Change::Full;
    }

    /// The fade-out finished: take the panel away (unmapped next frame).
    pub(super) fn finish_settings_close(&mut self) {
        self.settings_anim.closing = false;
        self.settings_capture = None;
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
        let named: Vec<usize> = (0..self.outs.len()).filter(|&i| !self.outs[i].name.is_empty()).collect();
        let here_k = named.iter().position(|&i| i == here).unwrap_or(0);
        let sel = self.settings_tab.unwrap_or(here_k);
        let Some(i) = self.settings_out(sel as u8) else { return };
        let name = self.outs[i].name.clone();
        match act {
            Act::Tab(k) => self.settings_tab = Some(k as usize),
            Act::Nav(k, p) => {
                self.settings_tab = Some(k as usize);
                let p = self.settings_reachable(p);
                if p != self.settings_page_now() {
                    self.settings_scroll = 0;
                    self.settings_capture = None;
                    self.settings_page_opened(p);
                }
                self.settings_page = p;
            }
            _ => {
                let page = self.settings_page_now();
                if !(PAGE_MODS[page as usize].press)(self, act, i, &name) {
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
            if (PAGE_MODS[page as usize].drag)(self, hit.target, DragPhase::Start { x: x - m, y: y - m }) {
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
        (PAGE_MODS[page as usize].drag)(self, target, DragPhase::Move { dx, dy });
        self.dirty_settings();
    }

    /// The drag's button let go: the page hears whether it was a drag.
    pub(super) fn settings_drag_release(&mut self) {
        let Some(d) = self.settings_drag.take() else { return };
        let page = self.settings_page_now();
        (PAGE_MODS[page as usize].drag)(self, d.target, DragPhase::End { dragged: d.dragged });
        self.dirty_settings();
    }

    /// Wheel over the panel: scroll the page's rows (one row per step),
    /// clamped to the content. The panel itself never resizes.
    pub(super) fn settings_scroll_by(&mut self, steps: i32) {
        let Some(i) = self.settings else { return };
        let v = self.settings_view(i);
        let max = self.settings_page_h.saturating_sub(viewport(&v).h);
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
            (PAGE_MODS[(p as usize).min(PAGE_MODS.len() - 1)].capture)(self, combo);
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
                (PAGE_MODS[(p as usize).min(PAGE_MODS.len() - 1)].key)(self, k);
            }
            self.dirty_settings();
            return;
        }
        if matches!(&k, Key::Escape) || matches!(&k, Key::Text(t) if t.eq_ignore_ascii_case("q")) {
            self.toggle_settings();
            return;
        }
        let page = self.settings_page_now();
        if (PAGE_MODS[page as usize].key)(self, k) {
            self.dirty_settings();
        }
    }

    pub(super) fn render_settings(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        if self.settings != Some(i) {
            let d = self.outs[i].drop_mut(Kind::Settings);
            if d.drawn_h.is_some() {
                d.surf.unmap();
                d.drawn_h = None;
                d.geom = None;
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
        let g = crate::bar::nowplaying::Geom { margin_left: 0, w: W + 2 * m, h: h + 2 * m, body_w: W };
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        let (blur, frosted) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, shm, drop_hover_target, settings_anim, .. } = self;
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
                // No anchors: layer-shell centres it.
                layer.set_anchor(Anchor::empty());
                layer.set_exclusive_zone(-1); // ignore reserved space (bar / dock): stay on the screen edge
                // Focused as it opens: Escape / Q close it straight away.
                layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
                layer.set_size(up(W + 2 * m, d.surf.sc()), up(h + 2 * m, d.surf.sc()));
            }
            d.geom = Some(g);
            d.surf.change = Change::Full;
        }
        if d.surf.request_map() {
            return;
        }
        let hover = drop_hover_target.filter(|t| matches!(t, Target::Setting(..)));
        // Opening: fades in, rising the last few px; closing: the reverse.
        let open = settings_anim.peek(KEY_OPEN).unwrap_or(1.0);
        let rise = ((1.0 - open) * 10.0).round() as u32;
        let drawn = layout(&view, hover, fonts, settings_anim, self.settings_scroll);
        self.settings_scroll = drawn.scroll;
        self.settings_page_h = drawn.content_h;
        let mut items = drawn.items;
        let page_start = drawn.page_start;
        if open < 1.0 {
            crate::ui::scene::map_colors(&mut items, |c| [c[0], c[1], c[2], (c[3] as f32 * open) as u8]);
            if let Some(Item::Panel { style, .. }) = items.first_mut() {
                style.bg = style.bg.map(|c| [c[0], c[1], c[2], (c[3] as f32 * open) as u8]);
            }
        }
        crate::ui::scene::translate_items(&mut items, m, m + rise);
        let shift = |r: Rect| Rect::new(r.x + m, r.y + m, r.w, r.h);
        d.hits = drawn.hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target }).collect();
        // The page's rows draw clipped to their viewport (they scroll).
        let page_clip = Rect::new(SIDE_W + m, PAD + TITLE_H + m + rise, W - SIDE_W, h - 2 * PAD - TITLE_H);
        let input = vec![[m as i32, m as i32, W as i32, h as i32]];
        let changed = match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
            Some(r) => Some(r),
            None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() && d.surf.settled() => {
                d.surf.change = Change::Nothing;
                return;
            }
            None => None,
        };
        let frost = frosted.then(|| crate::app::rounded_rects(m as i32, m as i32, W as i32, h as i32, 20.0, 20.0));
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
mod tests {
    use super::*;
    use crate::launcher::Key;

    pub(super) fn fonts() -> FontSet {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
    }

    pub(super) fn view(n: usize) -> View {
        View {
            mons: (0..n)
                .map(|k| Mon {
                    name: format!("OUT-{k}"),
                    look: 0,
                    size: (1920, 1080),
                    scale: 1.0,
                    bar: super::super::scale::BarMon { clock: k == 0, ..Default::default() },
                    dock_on: k == 0,
                    dock_edge: Edge::Bottom,
                    dock_mode: Mode::Dodge,
                    dock_reserve: false,
                })
                .collect(),
            here: 0,
            sel: 0,
            page: std::env::var("XIQ_PAGE").ok().and_then(|p| p.parse().ok()).unwrap_or(PAGE_BAR),
            carry: None,
            missing: Vec::new(),
            bar_look: 0,
            xic: std::env::var_os("XIQ_XIC").map(|_| Vec::new()),
            idle: Default::default(),
            night: crate::services::nightlight::Kept { timed: true, ..Default::default() },
            niri: std::env::var_os("XIQ_NIRI").is_some(),
            monitors: Default::default(),
            kb: Default::default(),
            effects: Default::default(),
            layout: Default::default(),
            autostart: Default::default(),
            input: Default::default(),
        }
    }

    /// An app with one named monitor on an inert output object (a socket
    /// pair, no server) — enough for the panel's state machine.
    pub(super) fn one_monitor() -> AppState {
        let mut app = AppState { runner: None, ..Default::default() };
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        let wl = <WlOutput as wayland_client::Proxy>::inert(backend.downgrade());
        let mut o = Out::new(wl);
        o.name = "A".into();
        o.screen_w = 1920;
        app.outs.push(o);
        app
    }

    #[test]
    fn codes_round_trip() {
        for a in [Act::Tab(1), Act::Scale(3), Act::BarNp, Act::BarClock, Act::ClockMode(2), Act::Reserve, Act::BarDate, Act::BarWidth(1), Act::BarHeight(2), Act::BarZoom(3), Act::PartShown(4), Act::PartText(5), Act::PartMove(6), Act::PartsUsual, Act::DockOn, Act::DockEdge(3), Act::DockMode(2), Act::DockReserve, Act::BarLook(1), Act::Colours, Act::Wallpapers, Act::BarStyle(2), Act::Nav(1, 3), Act::Night, Act::NightWarmth, Act::NightHours(2, 1), Act::NightHere, Act::MonDrag(1), Act::MonMode(3), Act::MonScale(2), Act::MonTransform(5), Act::MonOn, Act::MonApply, Act::MonCancel, Act::MonRefresh, Act::AsSelect(2), Act::AsAdd, Act::AsEdit, Act::AsRemove, Act::AsToggle, Act::AsSave, Act::AsCancel, Act::AsRefresh, Act::Input(5, 2)] {
            assert_eq!(Act::from_code(a.code()), Some(a));
        }
        // Autostart stays in 50–59 and Input in 60–69.
        for a in [Act::AsSelect(2), Act::AsAdd, Act::AsEdit, Act::AsRemove, Act::AsToggle, Act::AsSave, Act::AsCancel, Act::AsRefresh] {
            assert!((50..=59).contains(&a.code().0));
        }
        assert!((60..=69).contains(&Act::Input(5, 2).code().0));
    }

    #[test]
    fn the_niri_ranges_are_reserved_and_empty() {
        // Monitors took kinds 30–38, Keybinds 40–49, Autostart 50–57, Input
        // 60, Effects 70–79 and Layout 80–83; the rest stay empty (39, 58–59,
        // 61–69, 84–89 spare).
        for k in 30..=89u8 {
            if (30..=38).contains(&k) || (40..=49).contains(&k) || (50..=57).contains(&k) || k == 60 || (70..=83).contains(&k) {
                continue;
            }
            for a in 0..=3u8 {
                assert_eq!(Act::from_code((k, a, 0)), None, "kind {k} is reserved");
            }
        }
        // The Keybinds range decodes and round-trips.
        for act in [Act::KbAdd, Act::KbSelect(3), Act::KbDelete, Act::KbRecord, Act::KbSave, Act::KbCancel, Act::KbAction(5), Act::KbField(2), Act::KbRepeat, Act::KbLocked] {
            assert_eq!(Act::from_code(act.code()), Some(act));
            assert!((40..=49).contains(&act.code().0));
        }
        // The Effects and Layout ranges decode and round-trip.
        for act in [Act::EffBlur, Act::EffPasses(2), Act::EffOffset(1), Act::EffNoise(3), Act::EffSat(4), Act::EffOpActive(2), Act::EffOpInactive(1), Act::EffRadius(5), Act::EffExclAdd, Act::EffExclRemove(2), Act::LayGaps(3), Act::LayDefault(2), Act::LayPresetAdd, Act::LayPresetRemove(1)] {
            assert_eq!(Act::from_code(act.code()), Some(act));
            assert!((70..=83).contains(&act.code().0));
        }
        // The existing kinds keep their codes.
        assert_eq!(Act::Tab(2).code(), (0, 2, 0));
        assert_eq!(Act::Nav(1, 4).code(), (24, 1, 4));
        assert_eq!(Act::Frost(2).code(), (22, 2, 0));
        assert_eq!(Act::Snap.code(), (25, 0, 0));
        assert_eq!(Act::from_code(Act::FrostOnBlur.code()), Some(Act::FrostOnBlur));
        assert_eq!(Act::MonDrag(1).code(), (30, 1, 0));
        assert_eq!(Act::MonRefresh.code(), (38, 0, 0));
    }

    #[test]
    fn everything_fits_and_the_height_is_fixed() {
        let f = fonts();
        for n in 1..=4 {
            for niri in [false, true] {
                let base = View { niri, ..view(n) };
                let h = height(&base);
                let pages = if niri { PAGES.len() as u8 } else { PAGE_THEME + 1 };
                for page in 0..pages {
                    let v = View { page, ..base.clone() };
                    assert_eq!(height(&v), h, "{n} monitors, niri={niri}: every page the same height");
                    let d = layout(&v, None, &f, &SetAnim::default(), 0);
                    for hit in &d.hits {
                        let nav = matches!(hit.target, Target::Setting(24, ..));
                        let (l, r) = if nav { (SIDE_PAD, SIDE_W - SIDE_PAD) } else { (SIDE_W + PAD, W - PAD) };
                        assert!(hit.area.x >= l && hit.area.right() <= r, "page {page}: {:?} outside {l}..{r}", hit.area);
                        assert!(hit.area.bottom() <= h - PAD + 1, "page {page}: {:?} below {h}", hit.area);
                    }
                    let nav = d.hits.iter().filter(|h| matches!(h.target, Target::Setting(24, ..))).count();
                    let want = 3 * n + 2 + if niri { 6 } else { 0 };
                    assert_eq!(nav, want, "three pages per monitor, two shared, six niri");
                }
            }
        }
    }

    #[test]
    fn on_xic_its_settings_have_a_section_a_page_and_controls_in_the_panel() {
        let f = fonts();
        let setting = |name: &str, value: &str, shape: &str| crate::services::compositor::Setting { name: name.into(), value: value.into(), takes: "t".into(), shape: shape.into(), default: Some("1".into()), kept: name == "n0" || name == "mode" };
        let settings: Vec<_> = (0..15).map(|i| setting(&format!("n{i}"), "4", "number 0 8 1")).chain([setting("mode", "snap", "choice snap center")]).collect();
        let plain = view(1);
        let v = View { page: PAGE_XIC, xic: Some(settings), ..plain.clone() };
        let many = view(4); // (so that the sidebar is the longer)
        assert!(height(&View { xic: v.xic.clone(), ..many.clone() }) > height(&many));
        let mut scroll = 0;
        let (mut steps, mut choices) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        let mut resets = std::collections::BTreeSet::new();
        loop {
            let d = layout(&v, None, &f, &SetAnim::default(), scroll);
            for hit in &d.hits {
                let Target::Setting(k, a, b) = hit.target else { continue };
                match k {
                    90 => assert!(steps.insert((a, b)) || scroll > 0),
                    91 => {
                        choices.insert((a, b));
                    }
                    24 => {}
                    // The changed rows' reset button, clear of the label.
                    92 => {
                        resets.insert(a);
                        assert!(hit.area.x > SIDE_W + PAD + 220, "{:?}", hit.area);
                    }
                    _ => panic!("{k}"),
                }
                if k != 24 {
                    assert!(hit.area.x >= SIDE_W + PAD && hit.area.right() <= W - PAD, "{:?}", hit.area);
                }
            }
            let next = d.scroll + ROW_H * 4;
            if layout(&v, None, &f, &SetAnim::default(), next).scroll == d.scroll {
                break;
            }
            scroll = next;
        }
        assert_eq!(steps.len(), 30, "down and up for every number");
        assert_eq!(choices.len(), 2);
        assert_eq!(resets.into_iter().collect::<Vec<_>>(), [0, 15], "only what was changed");
    }

    #[test]
    fn screens_off_is_not_offered_on_xic() {
        let f = fonts();
        let has = |v: &View| layout(v, None, &f, &SetAnim::default(), 0).items.iter().any(|it| matches!(it, Item::Text { text, .. } if text == "Screens off"));
        let v = View { page: PAGE_LOCK, ..view(1) };
        assert!(has(&v));
        assert!(!has(&View { xic: Some(Vec::new()), ..v }));
    }

    #[test]
    fn the_niri_section_only_shows_on_niri() {
        let f = fonts();
        let plain = view(2);
        let niri = View { niri: true, ..plain.clone() };
        assert!(height(&niri) > height(&plain), "the section grows the panel");
        let d = layout(&niri, None, &f, &SetAnim::default(), 0);
        assert!(d.items.iter().any(|it| matches!(it, Item::Text { text, .. } if text == "NIRI")), "its heading");
        // Each remaining niri page is a placeholder naming the task that brings
        // it (Monitors landed with T3, Keybinds with T4; each checked in its own
        // module).
        // Every niri page has landed (T3–T6); none is a placeholder now.
        for (page, task) in std::iter::empty::<(u8, &str)>() {
            let v = View { page, ..niri.clone() };
            let d = layout(&v, None, &f, &SetAnim::default(), 0);
            assert!(d.items.iter().any(|it| matches!(it, Item::Text { text, .. } if text.contains(&format!("Coming with {task}")))), "page {page}");
        }
    }

    #[test]
    fn rows_clip_to_the_viewport_as_they_scroll() {
        let f = fonts();
        let anim = SetAnim::default();
        let mut items = Vec::new();
        let mut hits = Vec::new();
        let vp = Rect::new(SIDE_W, 100, W - SIDE_W, 200);
        let mut c = Ctx { items: &mut items, hits: &mut hits, hover: None, anim: &anim, fonts: &f, vp, x0: SIDE_W + PAD, x1: W - PAD, y: 60, scroll: 40 };
        c.label(c.y, "above", ""); // 60..100: fully above the viewport
        c.y += ROW_I;
        c.switch(c.x1 - 46, c.y, true, Act::Shadow.target()); // 100..140: in
        c.y += ROW_I;
        c.label(c.y, "partial", ""); // 140..180: in
        c.y = 280;
        c.label(c.y, "edge", ""); // 280..320: cut at the viewport's bottom
        c.y = 300;
        c.label(c.y, "below", ""); // fully below
        assert!(!items.iter().any(|it| matches!(it, Item::Text { text, .. } if text == "above" || text == "below")));
        // A partially visible row keeps its natural rect (the render clips
        // it); its pointer target is the visible part only.
        assert!(items.iter().any(|it| matches!(it, Item::Text { text, rect, .. } if text == "edge" && rect.y == 280 && rect.h == ROW_H)));
        for h in &hits {
            assert!(h.area.y >= 100 && h.area.bottom() <= 300, "{:?} outside the viewport", h.area);
        }
    }

    #[test]
    fn the_scroll_clamps_to_the_content() {
        let f = fonts();
        let v = view(1);
        let d = layout(&v, None, &f, &SetAnim::default(), 9999);
        let max = (PAGE_MODS[v.page as usize].measure)(&v, &v.mons[0]) - viewport(&v).h;
        assert_eq!(d.scroll, max, "never past the last row");
        // Wheel steps clamp the same way (against the last laid-out height).
        let mut app = one_monitor();
        app.settings = Some(0);
        app.settings_page_h = 2000;
        let vp_h = viewport(&app.settings_view(0)).h;
        app.settings_scroll_by(3);
        assert_eq!(app.settings_scroll, 3 * ROW_H);
        app.settings_scroll_by(1000);
        assert_eq!(app.settings_scroll, 2000 - vp_h);
        app.settings_scroll_by(-10000);
        assert_eq!(app.settings_scroll, 0);
    }

    #[test]
    fn drag_motion_accumulates_and_flags_the_threshold() {
        let mut d = SettingsDrag { target: Target::Setting(30, 0, 0), scale: 1.0, margin: 0.0, last: (100.0, 100.0), acc: (0.0, 0.0), dragged: false };
        assert_eq!(d.motion(102.0, 101.0), (2.0, 1.0));
        assert!(!d.dragged, "jitter under the threshold is not a drag yet");
        assert_eq!(d.motion(106.0, 101.0), (4.0, 0.0));
        assert!(d.dragged);
        assert_eq!(d.acc, (6.0, 1.0));
    }

    #[test]
    fn a_drag_owns_the_pointer_until_release() {
        let mut app = one_monitor();
        app.settings = Some(0);
        app.settings_page = PAGE_BAR;
        app.settings_drag = Some(SettingsDrag { target: Target::Setting(30, 0, 0), scale: 1.0, margin: 0.0, last: (0.0, 0.0), acc: (0.0, 0.0), dragged: false });
        let r = Rect::new(0, 0, 10, 10);
        app.settings_pointer_press(Hit { area: r, track: r, target: Act::Nav(0, PAGE_LOCK).target() }, 5.0, 5.0, true);
        assert_eq!(app.settings_page, PAGE_BAR, "a press mid-drag changes nothing");
        assert!(app.settings_drag.is_some(), "the drag survives until release");
    }

    #[test]
    fn capture_routes_keys_and_escape_cancels_it_not_the_panel() {
        let mut app = one_monitor();
        app.settings = Some(0);
        app.settings_capture = Some(PAGE_KEYBINDS);
        app.settings_key(Key::Text("q".into()));
        assert!(app.settings.is_some(), "q is the page's while capturing");
        assert!(app.settings_capture.is_some());
        app.settings_key(Key::Escape);
        assert!(app.settings.is_some() && app.settings_capture.is_none(), "Escape ends the capture");
        app.settings_key(Key::Escape);
        assert!(app.settings_anim.closing, "the next Escape closes the panel");
    }

    #[test]
    fn changing_page_resets_the_scroll_and_capture() {
        let mut app = one_monitor();
        app.settings = Some(0);
        app.settings_page = PAGE_BAR;
        app.settings_scroll = 40;
        app.settings_capture = Some(PAGE_KEYBINDS);
        app.settings_press(Target::Setting(24, 0, PAGE_LOCK));
        assert_eq!(app.settings_page, PAGE_LOCK);
        assert_eq!(app.settings_scroll, 0);
        assert!(app.settings_capture.is_none());
        // Without the niri backend the niri pages are unreachable.
        app.settings_press(Target::Setting(24, 0, PAGE_MONITORS));
        assert_eq!(app.settings_page, PAGE_THEME);
    }

    /// `XIQ_PREVIEW=/tmp/s.ppm XIQ_SCALE=1.5 cargo test settings_preview -- --ignored`
    /// (also checks scaled drawing: the same layout, drawn larger).
    /// `XIQ_PAGE=n` picks a page, `XIQ_NIRI=1` shows the niri section,
    /// `XIQ_XIC=1` xic's,
    /// `XIQ_SCROLL=n` scrolls the page's rows.
    #[test]
    #[ignore]
    fn settings_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let sc = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
        let scroll = std::env::var("XIQ_SCROLL").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        let f = fonts();
        let v = view(2);
        let d = layout(&v, None, &f, &SetAnim::default(), scroll);
        let (w, h) = (up(W, sc), up(height(&v), sc));
        let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
        fb.view().fill(0xFF_44_50_60);
        let mut b = fb.view().with_scale(sc);
        let r = crate::ui::scene::CpuRenderer::new(&f);
        r.render(&d.items[..d.page_start], &mut b.clipped(Rect::new(0, 0, W, height(&v))));
        r.render(&d.items[d.page_start..], &mut b.clipped(Rect::new(0, 0, W, height(&v))).clipped(viewport(&v)));
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for y in 0..h {
            for x in 0..w {
                let p = fb.pixel(x, y);
                out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        std::fs::write(path, out).unwrap();
    }
}
