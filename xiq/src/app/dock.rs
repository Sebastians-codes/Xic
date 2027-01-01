//! The dock: pinned and running apps on any screen edge, in xiq's droplet
//! shape (it rolls out of its edge like the panels).
//!
//! Behaviours: **always** there; **autohide** (dives into the edge, touch
//! the edge to bring it back); **dodge** (there until a window on that
//! monitor would cover it). It also makes way for the rest of xiq: at the
//! bottom it dives before the launcher rises (which waits for it), at the
//! top before the bar unrolls, and at the bar's own edge before a panel does,
//! unless both always stay; on the right, notifications attach to it.
//!
//! How it looks is `look`'s; `more` is what an app's right-click menu has of
//! the app's own.

use std::path::PathBuf;

use super::*;
use crate::config::Look;
use crate::launcher::desktop::App;
use crate::ui::anim::Tween;
use crate::ui::scene::{Item, Style};

mod joined;
mod look;
pub(super) mod more;
mod size;

pub use joined::{Joined, Kept};
pub use look::{DockLook, Icons, Plan};
pub use size::{ICONS, Size};

/// An app's icon, in the size the looks were drawn up in.
pub const ICON: u32 = 44;
/// How far around an icon it is lit and takes the pointer, at most.
const BESIDE: u32 = 5;
/// How much smaller than an app's icon the launcher's mark is, on each side.
const MARK_IN: f32 = 6.0;
/// How far off what made way the windows are before it comes back.
const CLEAR: i32 = 8;
/// After the pointer leaves, a hiding dock waits this long.
const HOLD: Duration = Duration::from_millis(650);
/// A hiding dock whose look was just chosen shows it this long.
const SHOWN: Duration = Duration::from_millis(1800);
/// Edge strip that brings a hidden dock back.
const TRIGGER: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Edge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right];
    pub fn key(self) -> &'static str {
        match self {
            Edge::Bottom => "bottom",
            Edge::Top => "top",
            Edge::Left => "left",
            Edge::Right => "right",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Edge::Bottom => "Bottom",
            Edge::Top => "Top",
            Edge::Left => "Left",
            Edge::Right => "Right",
        }
    }
    pub(super) fn vertical(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
    /// What a surface there is anchored to, and what one as long as the edge is
    /// as well.
    pub(super) fn anchors(self) -> (Anchor, Anchor) {
        match self {
            Edge::Bottom => (Anchor::Bottom, Anchor::Left | Anchor::Right),
            Edge::Top => (Anchor::Top, Anchor::Left | Anchor::Right),
            Edge::Left => (Anchor::Left, Anchor::Top | Anchor::Bottom),
            Edge::Right => (Anchor::Right, Anchor::Top | Anchor::Bottom),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    Always,
    Autohide,
    #[default]
    Dodge,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Always, Mode::Autohide, Mode::Dodge];
    pub fn key(self) -> &'static str {
        match self {
            Mode::Always => "always",
            Mode::Autohide => "autohide",
            Mode::Dodge => "dodge",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Mode::Always => "Always visible",
            Mode::Autohide => "Autohide",
            Mode::Dodge => "Dodge windows",
        }
    }
}

/// One monitor's dock (behaviour / reserve / look: `None` = the shared
/// setting).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockMon {
    pub on: bool,
    pub edge: Edge,
    pub mode: Option<Mode>,
    pub reserve: Option<bool>,
    pub look: Option<DockLook>,
    pub size: Size,
}

/// Saved settings (`$XDG_STATE_HOME/xiq/dock.json`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DockSettings {
    /// Defaults for monitors without their own choice.
    pub enabled: bool,
    pub edge: Edge,
    /// Per monitor (by output name): shown, edge, behaviour, reserved.
    pub monitors: std::collections::BTreeMap<String, DockMon>,
    pub mode: Mode,
    pub look: DockLook,
    /// Reserve its space on its edge (windows stay clear of it).
    pub reserve: bool,
    /// Desktop ids, in order.
    pub pinned: Vec<String>,
    /// The launcher's icon is before them.
    pub launcher: bool,
}

fn state_file() -> Option<PathBuf> {
    crate::services::state::file("dock.json")
}

impl DockSettings {
    pub fn load() -> Self {
        Self::read(&state_file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    /// The dock where nothing was chosen: always there, with windows clear of it.
    fn usual() -> Self {
        Self { enabled: true, mode: Mode::Always, reserve: true, ..Default::default() }
    }

    /// (What a file says nothing of is as it was before that could be chosen. A
    /// look that is a number was kept before there were any: it was nothing's.)
    fn read(v: &serde_json::Value) -> Self {
        if v.is_null() {
            return Self::usual();
        }
        Self {
            enabled: v["enabled"].as_bool().unwrap_or(true),
            edge: Edge::ALL.into_iter().find(|e| v["edge"].as_str() == Some(e.key())).unwrap_or_default(),
            mode: Mode::ALL.into_iter().find(|m| v["mode"].as_str() == Some(m.key())).unwrap_or_default(),
            look: if v["look"].is_string() { DockLook::read(&v["look"]) } else { DockLook::Droplet },
            reserve: v["reserve"].as_bool().unwrap_or(false),
            launcher: v["launcher"].as_bool().unwrap_or(false),
            pinned: v["pinned"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect(),
            monitors: v["monitors"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, m)| {
                    let on = m["on"].as_bool().unwrap_or(true);
                    let edge = Edge::ALL.into_iter().find(|e| m["edge"].as_str() == Some(e.key())).unwrap_or_default();
                    let mode = Mode::ALL.into_iter().find(|x| m["mode"].as_str() == Some(x.key()));
                    let reserve = m["reserve"].as_bool();
                    let look = m["look"].is_string().then(|| DockLook::read(&m["look"]));
                    (k.clone(), DockMon { on, edge, mode, reserve, look, size: Size::read(&m["size"]) })
                })
                .collect(),
        }
    }

    fn kept(&self) -> serde_json::Value {
        serde_json::json!({
            "enabled": self.enabled, "edge": self.edge.key(), "mode": self.mode.key(),
            "look": self.look.name(), "pinned": self.pinned, "reserve": self.reserve, "launcher": self.launcher,
            "monitors": self.monitors.iter().map(|(k, m)| {
                let mut o = serde_json::json!({"on": m.on, "edge": m.edge.key(), "size": m.size.kept()});
                if let Some(x) = m.mode { o["mode"] = x.key().into(); }
                if let Some(r) = m.reserve { o["reserve"] = r.into(); }
                if let Some(l) = m.look { o["look"] = l.name().into(); }
                (k.clone(), o)
            }).collect::<serde_json::Map<_, _>>(),
        })
    }

    fn mon(&self, name: &str) -> DockMon {
        self.monitors.get(name).copied().unwrap_or(DockMon { on: self.enabled, edge: self.edge, mode: None, reserve: None, look: None, size: Size::default() })
    }

    pub fn on(&self, name: &str) -> bool {
        self.mon(name).on
    }

    pub fn edge_of(&self, name: &str) -> Edge {
        self.mon(name).edge
    }

    /// Behaviour on monitor `name` (its own, else the shared one).
    pub fn mode_of(&self, name: &str) -> Mode {
        self.mon(name).mode.unwrap_or(self.mode)
    }

    pub fn reserve_of(&self, name: &str) -> bool {
        self.mon(name).reserve.unwrap_or(self.reserve)
    }

    pub fn look_of(&self, name: &str) -> DockLook {
        self.mon(name).look.unwrap_or(self.look)
    }

    fn edit(&mut self, name: &str, f: impl FnOnce(&mut DockMon)) {
        let mut m = self.mon(name);
        f(&mut m);
        self.monitors.insert(name.to_string(), m);
    }

    pub fn set_on(&mut self, name: &str, on: bool) {
        self.edit(name, |m| m.on = on);
    }

    pub fn set_edge(&mut self, name: &str, edge: Edge) {
        self.edit(name, |m| m.edge = edge);
    }

    pub fn set_mode(&mut self, name: &str, mode: Mode) {
        self.edit(name, |m| m.mode = Some(mode));
    }

    pub fn set_reserve(&mut self, name: &str, r: bool) {
        self.edit(name, |m| m.reserve = Some(r));
    }

    pub fn size_of(&self, name: &str) -> Size {
        self.mon(name).size
    }

    pub fn set_size(&mut self, name: &str, f: impl FnOnce(&mut Size)) {
        self.edit(name, |m| f(&mut m.size));
    }

    pub fn set_look(&mut self, name: &str, look: DockLook) {
        self.edit(name, |m| m.look = Some(look));
    }

    pub fn save(&self) {
        let Some(path) = state_file() else { return };
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, self.kept().to_string()).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

/// One dock icon: a pinned app and/or the windows of a running one.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Desktop id when known, else `win:<app id>`.
    pub key: String,
    pub app: Option<usize>,
    pub icon: String,
    pub pinned: bool,
    /// Its windows, most recent first, and those minimized after the others.
    pub windows: Vec<String>,
    pub focused: bool,
}

/// What the launcher's icon has for a key.
const LAUNCHER: &str = "launcher:";

impl Entry {
    fn is_launcher(&self) -> bool {
        self.key == LAUNCHER
    }

    fn launcher() -> Self {
        Self { key: LAUNCHER.into(), app: None, icon: String::new(), pinned: true, windows: Vec::new(), focused: false }
    }
}

/// How many icons these are of.
pub(super) fn count(entries: &[Entry]) -> Icons {
    let pinned = entries.iter().filter(|e| e.pinned).count();
    Icons { pinned, open: entries.len() - pinned }
}

/// The oldest window of an icon, by the number that says so.
fn oldest(e: &Entry) -> Option<u64> {
    e.windows.iter().filter_map(|w| w.parse().ok()).min()
}

/// Whether the icon of this key is of an app that is known, which can be
/// pinned and started.
pub(super) fn of_app(key: &str) -> bool {
    !key.starts_with("win:") && key != LAUNCHER
}

/// An icon held down: where (along the dock) it was pressed and is now.
#[derive(Clone, Copy, Debug)]
pub struct DockDrag {
    pub out: usize,
    pub k: usize,
    pub start: f64,
    pub cur: f64,
    pub active: bool,
}

/// Room (layout px) around the dock for its drop shadow, on the three sides
/// away from its screen edge (Settings → Theme → Shadow).
pub const DOCK_ROOM: u32 = crate::ui::render::deco::SHADOW_MARGIN;

/// The room in force now.
pub fn dock_room() -> u32 {
    if N::shadows() { DOCK_ROOM } else { 0 }
}

/// What the compositor was told of a dock's surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Told {
    plan: Plan,
    reserve: bool,
    /// The bar has this of the screen, and reserves so much of it.
    kept: Kept,
    bar: u32,
}

/// Tells the compositor where a dock's surface goes and how large it is.
fn tell(layer: &wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, told: &Told, scale: f32) {
    let Told { plan, reserve, kept, bar } = told;
    layer.set_layer(Layer::Top);
    let (edge, ends) = plan.edge.anchors();
    let (w, h) = plan.surface();
    let (w, h) = (crate::app::up(w, scale), crate::app::up(h, scale));
    if plan.stretches() {
        // (0: as long as there is room for between the two ends.)
        layer.set_anchor(edge | ends);
        if plan.edge.vertical() { layer.set_size(w, 0) } else { layer.set_size(0, h) }
    } else {
        layer.set_anchor(edge);
        layer.set_size(w, h);
    }
    // (One that reserves is put beside what the bar does.)
    let off = |edge| crate::app::up(if *reserve { kept.at(edge).saturating_sub(*bar) } else { kept.at(edge) }, scale) as i32;
    layer.set_margin(off(Edge::Top), off(Edge::Right), off(Edge::Bottom), off(Edge::Left));
    // Reserved: windows keep clear of its edge, by as much as it is deep.
    layer.set_exclusive_zone(if *reserve { crate::app::up(plan.deep(), scale) as i32 } else { -1 });
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
}

/// Per-monitor dock state.
#[derive(Default)]
pub struct DockOut {
    pub ext: Option<Tween>,
    hover: bool,
    hold_until: Option<Instant>,
    /// Windows were on the dock at the last look (dodge).
    covered: bool,
    pub told: Option<Told>,
    /// The bar that it was drawn beside.
    beside: Option<joined::Beside>,
}

impl DockOut {
    pub fn ext(&self) -> f32 {
        self.ext.as_ref().map_or(0.0, |t| t.value())
    }
}

/// The app each app id was found to be, among the apps as last scanned. The
/// dock is asked for on every pass of the loop, and looking an app up
/// allocates for every app there is.
#[derive(Default)]
pub struct Found(Vec<(String, Option<usize>)>);

impl Found {
    fn app(&mut self, apps: &[App], app_id: &str) -> Option<usize> {
        if let Some((_, found)) = self.0.iter().find(|(id, _)| id == app_id) {
            return *found;
        }
        let found = crate::launcher::match_app(apps, app_id);
        self.0.push((app_id.to_string(), found));
        found
    }
}

impl AppState {
    /// Desktop apps for the dock (scanned at most every 30 s, on demand).
    pub(super) fn dock_apps(&mut self) -> &[App] {
        // Rescan only when needed: the first time, or a window belongs to
        // no known app (just installed?) — at most every 30 s.
        let (found, apps) = (&mut self.dock_found, &self.dock_apps);
        let stale = self.dock_scan.is_none_or(|t| t.elapsed() > Duration::from_secs(30))
            && self.model.comp.windows.iter().any(|w| found.app(apps, &w.app_id).is_none());
        if self.dock_scan.is_none() || stale {
            self.dock_apps = crate::launcher::desktop::scan();
            self.dock_found = Found::default();
            self.dock_scan = Some(Instant::now());
            let pulse = super::heart::installed(&self.dock_apps);
            if std::mem::replace(&mut self.model.has_pulse, pulse) != pulse {
                self.dirty();
            }
        }
        &self.dock_apps
    }

    /// How many icons there are.
    pub(super) fn dock_count(&mut self) -> Icons {
        count(&self.dock_entries())
    }

    /// The desktop apps (scanned on demand), for icon lookups elsewhere.
    pub(super) fn dock_apps_now(&mut self) -> Vec<App> {
        self.dock_apps().to_vec()
    }

    /// The icons: the launcher's if that was chosen, pinned apps in order, then the others that run. An app has
    /// the one, whichever of its windows are minimized.
    pub(super) fn dock_entries(&mut self) -> Vec<Entry> {
        // (Asked for on every pass of the loop: nothing is copied for it.)
        self.dock_apps();
        let (pinned, windows, apps) = (&self.dock.pinned, &self.model.comp.windows, &self.dock_apps);
        let found = &mut self.dock_found;
        let its = pinned.iter().filter_map(|id| {
            let i = apps.iter().position(|a| a.id == *id)?;
            Some(Entry { key: id.clone(), app: Some(i), icon: apps[i].icon.clone(), pinned: true, windows: Vec::new(), focused: false })
        });
        let mut out: Vec<Entry> = self.dock.launcher.then(Entry::launcher).into_iter().chain(its).collect();
        let pins = out.len();
        // (Those minimized come last among the windows of their app.)
        for w in windows.iter().filter(|w| !w.minimized).chain(windows.iter().filter(|w| w.minimized)) {
            let app = found.app(apps, &w.app_id);
            let key = app.map_or_else(|| format!("win:{}", w.app_id), |i| apps[i].id.clone());
            if let Some(e) = out.iter_mut().find(|e| e.key == key) {
                e.windows.push(w.id.clone());
                e.focused |= w.focused;
                continue;
            }
            let icon = app.map_or_else(|| w.app_id.clone(), |i| apps[i].icon.clone());
            out.push(Entry { key, app, icon, pinned: false, windows: vec![w.id.clone()], focused: w.focused });
        }
        // (In the order they came to be: they stay where they are, whichever
        // was used last.)
        out[pins..].sort_by_key(oldest);
        out
    }

    /// Something covers `rect`, where the dock or bar sits on output `i`
    /// (dodge). What is `away` already stays so until windows are `CLEAR`
    /// off it, so one shaking at its edge does not slide it to and fro.
    pub(super) fn dock_covered(&self, i: usize, rect: Rect, away: bool) -> bool {
        let Some(o) = self.outs.get(i) else { return false };
        // Window rects come in compositor pixels; the dock's is in layout
        // units (UI scale).
        let s = o.ui_scale();
        let near = if away { CLEAR } else { 0 };
        let (left, right) = (rect.x as i32 - near, rect.right() as i32 + near);
        let (top, bottom) = (rect.y as i32 - near, rect.bottom() as i32 + near);
        let active: Vec<i64> = self.model.comp.workspaces.iter().filter(|w| w.output == o.name && w.active).map(|w| w.id).collect();
        self.model.comp.windows.iter().filter(|w| w.ws_id.is_some_and(|id| active.contains(&id))).any(|w| {
            match (w.floating, w.rect) {
                // A tiled window spans the work area (niri's scrolling layout).
                (false, _) | (true, None) => true,
                (true, Some([x, y, ww, hh])) => {
                    let d = |v: i32| (v as f32 / s).round() as i32;
                    let (x, y, x1, y1) = (d(x), d(y), d(x + ww), d(y + hh));
                    x < right && left < x1 && y < bottom && top < y1
                }
            }
        })
    }

    /// The dock is switched on for monitor `i`.
    pub(super) fn dock_on(&self, i: usize) -> bool {
        self.outs.get(i).is_some_and(|o| !o.name.is_empty() && self.dock.on(&o.name))
    }

    /// Monitor `i`'s dock behaviour and reserved space.
    pub(super) fn dock_mode(&self, i: usize) -> Mode {
        self.outs.get(i).map_or(self.dock.mode, |o| self.dock.mode_of(&o.name))
    }

    /// (Only an always-visible dock reserves its space.)
    pub(super) fn dock_reserve(&self, i: usize) -> bool {
        self.outs.get(i).is_some_and(|o| self.dock.reserve_of(&o.name)) && self.dock_mode(i) == Mode::Always
    }

    /// Which edge monitor `i`'s dock is on.
    pub(super) fn dock_edge(&self, i: usize) -> Edge {
        self.outs.get(i).map_or(self.dock.edge, |o| self.dock.edge_of(&o.name))
    }

    /// How monitor `i`'s dock looks.
    pub(super) fn dock_look(&self, i: usize) -> DockLook {
        self.outs.get(i).map_or(self.dock.look, |o| self.dock.look_of(&o.name))
    }

    /// The dock's screen rect on output `i` (fully out), for `n` icons.
    pub(super) fn dock_screen_rect(&self, i: usize, n: impl Into<Icons>) -> Rect {
        self.dock_plan(i, n).on_screen(self.outs[i].screen(), self.dock_kept(i))
    }

    /// Does the dock on output `i` have to make way for xiq itself?
    fn dock_blocked(&self, i: usize) -> bool {
        // The bar's panels come out of it where the dock does. (Past one that
        // stays.)
        let panels = [&self.np_ext, &self.cal_ext, &self.sys_ext];
        let shared = self.bar_style(i) != STYLE_NOTCH && self.bar_edge(i) == self.dock_edge(i) && !self.dock_stays_at_bar(i);
        if shared && i == self.active_out && panels.iter().any(|t| t.target() > 0.0 || t.value() > 0.001) {
            return true;
        }
        match self.dock_edge(i) {
            Edge::Bottom => self.panel_at(i, stand::Place::Bottom),
            // The notch (and its panels) unroll from the top edge.
            Edge::Top => {
                i == self.active_out
                    && self.bar_style(i) == STYLE_NOTCH
                    && (self.bar_wants || self.reveal_of(i) > 0.001)
                    || self.panel_at(i, stand::Place::Top)
            }
            Edge::Left => self.panel_at(i, stand::Place::Left),
            Edge::Right => self.panel_at(i, stand::Place::Right),
        }
    }

    /// The bottom dock on output `i` is still out: the launcher waits.
    pub(super) fn dock_in_the_way(&self, i: usize, edge: Edge) -> bool {
        self.dock_edge(i) == edge && self.outs.get(i).is_some_and(|o| o.dock.ext() > 0.02)
    }

    /// Per frame: where each monitor's dock should be, and get it there.
    pub(super) fn step_dock(&mut self, dt: f32) -> bool {
        let entries = self.dock_count();
        let now = Instant::now();
        let mut moved = false;
        for i in 0..self.outs.len() {
            if self.outs[i].screen_w == 0 {
                continue;
            }
            let rect = self.dock_screen_rect(i, entries);
            let hovered = self.hover[Kind::Dock.code()] && self.pointer.is_some_and(|p| p.kind == Kind::Dock && p.out == i);
            // (Its windows show beside it, and the pointer may be on those.)
            let hovered = hovered || self.previews.hold(i);
            let o = &mut self.outs[i].dock;
            if hovered {
                o.hold_until = None;
            } else if o.hover {
                o.hold_until = Some(now + HOLD);
            }
            o.hover = hovered;
            // Its own right-click menu open: stay out (the pointer is on the
            // menu, not the dock).
            let menu = self.menu.is_some_and(|m| m.widget == Kind::Dock && m.out == i);
            let o = &mut self.outs[i].dock;
            if menu {
                o.hold_until = Some(now + HOLD);
            }
            let held = hovered || menu || o.hold_until.is_some_and(|t| now < t);
            let blocked = self.dock_blocked(i);
            let mode = self.dock_mode(i);
            // Kept whatever else holds the dock out or away, so that only
            // windows count towards keeping clear of it.
            let covered = mode == Mode::Dodge && self.dock_covered(i, rect, self.outs[i].dock.covered);
            self.outs[i].dock.covered = covered;
            let show = entries.all() > 0
                && self.dock_on(i)
                && !blocked
                && match mode {
                    Mode::Always => true,
                    Mode::Autohide => held,
                    Mode::Dodge => held || !covered,
                };
            let o = &mut self.outs[i].dock;
            let t = o.ext.get_or_insert_with(|| Tween::new(0.0, N::UNROLL_S));
            t.to(if show { 1.0 } else { 0.0 });
            if t.step(dt) {
                moved = true;
                self.outs[i].drop_mut(Kind::Dock).surf.change = Change::Full;
                if self.dock_edge(i) == Edge::Right {
                    // Notifications ride on it.
                    self.outs[i].drop_mut(Kind::Notifs).surf.change = Change::Full;
                }
            }
        }
        moved
    }

    pub(super) fn dock_active(&self) -> bool {
        let now = Instant::now();
        self.outs.iter().any(|o| o.dock.ext.as_ref().is_some_and(|t| t.is_active()) || o.dock.hold_until.is_some_and(|t| now < t))
    }

    pub(super) fn dirty_dock(&mut self) {
        for o in &mut self.outs {
            o.drop_mut(Kind::Dock).surf.change = Change::Full;
        }
    }

    /// The flat inner face of what is at the right of output `i`, a dock or a
    /// bar, for notifications to climb onto: (top, bottom) in screen y — the
    /// straight stretch between its rounded ends — and how far it stands out
    /// from the edge now. (None with a look that has no such face: they come
    /// over it.)
    pub(super) fn right_face(&mut self, i: usize) -> Option<(u32, u32, u32)> {
        self.dock_face(i).or_else(|| {
            let (o, bar) = (self.outs.get(i)?, self.bar_prefs.of(&self.outs[i].name));
            let ends = crate::bar::full::whole(bar.style).filter(|_| bar.at() == Edge::Right && bar.clock_mode == 0)?;
            Some((ends, o.screen().1.saturating_sub(ends), o.bar_h()))
        })
    }

    fn dock_face(&mut self, i: usize) -> Option<(u32, u32, u32)> {
        if self.dock_edge(i) != Edge::Right {
            return None;
        }
        let ext = self.outs.get(i)?.dock.ext();
        if ext < 0.01 {
            return None;
        }
        let n = self.dock_count();
        if n.all() == 0 {
            return None;
        }
        let round = self.dock_plan(i, n).flat()?;
        let r = self.dock_screen_rect(i, n);
        let plan = self.dock_plan(i, n);
        let out = self.dock_kept(i).at(Edge::Right) + plan.from().round() as u32 + plan.out(ext);
        Some((r.y + round, r.bottom().saturating_sub(round), out))
    }

    /// Click on dock icon `k` of output `out`.
    pub(super) fn dock_press(&mut self, out: usize, k: usize, left: bool) {
        let entries = self.dock_entries();
        let Some(e) = entries.get(k).cloned() else { return };
        self.previews_done();
        if !left {
            let at = self.pointer.map_or((0.0, 0.0), |p| (p.x, p.y));
            if e.is_launcher() {
                return self.open_dock_menu_at(out, None, at.0, at.1);
            }
            return self.ask_dock_menu(out, e, at);
        }
        self.dock_asked = None;
        // Left: a click (on release) or a drag to reorder.
        let along = self.dock_along(out);
        self.dock_drag = Some(DockDrag { out, k, start: along, cur: along, active: false });
    }

    /// The pointer's position along monitor `out`'s dock (surface units).
    fn dock_along(&self, out: usize) -> f64 {
        let vertical = self.dock_edge(out).vertical();
        self.pointer.map_or(0.0, |p| if vertical { p.y } else { p.x })
    }

    /// Pointer moved while an icon is held: past a few px it's a drag.
    pub(super) fn dock_drag_motion(&mut self) {
        let Some(mut d) = self.dock_drag else { return };
        d.cur = self.dock_along(d.out);
        if !d.active && (d.cur - d.start).abs() > 6.0 && self.dock_entries().get(d.k).is_some_and(|e| !e.is_launcher()) {
            d.active = true;
        }
        self.dock_drag = Some(d);
        if d.active {
            self.outs[d.out].drop_mut(Kind::Dock).surf.change = Change::Full;
        }
    }

    /// Where the dragged icon is, in px after where the first one begins.
    fn dock_dragged(&self, d: &DockDrag, entries: &[Entry]) -> f64 {
        self.dock_plan(d.out, count(entries)).start(d.k as u32) as f64 + d.cur - d.start
    }

    /// Which of the pinned the dragged icon would be, `along` px after where
    /// the first one begins: not before the launcher's, which stays first.
    fn dock_slot(&self, d: &DockDrag, entries: &[Entry], along: f64) -> Option<usize> {
        let first = usize::from(entries.first().is_some_and(Entry::is_launcher));
        let icons = count(entries);
        icons.slot(&self.dock_plan(d.out, icons), d.k, along).map(|to| to.max(first))
    }

    /// Let go: a drag drops the icon in its new place among the pinned (and
    /// pins it, if it was not); a click acts.
    pub(super) fn dock_release(&mut self) {
        let Some(d) = self.dock_drag.take() else { return };
        if !d.active {
            return self.dock_activate(d.out, d.k);
        }
        let entries = self.dock_entries();
        let along = self.dock_dragged(&d, &entries);
        let Some(moved) = entries.get(d.k).filter(|e| of_app(&e.key)) else { return self.dirty_dock() };
        if let Some(to) = self.dock_slot(&d, &entries, along) {
            self.dock.pinned.retain(|k| *k != moved.key);
            // (Of those shown: one pinned that is no longer installed is not.)
            let next = entries.iter().filter(|e| e.pinned && e.key != moved.key).nth(to);
            let at = next.and_then(|e| self.dock.pinned.iter().position(|k| *k == e.key));
            self.dock.pinned.insert(at.unwrap_or(self.dock.pinned.len()), moved.key.clone());
        }
        self.dock.save();
        self.outs[d.out].drop_mut(Kind::Dock).surf.change = Change::Full;
        self.dirty_dock();
    }

    /// Click on icon `k` of output `out`: focus its window (cycle) or launch it.
    fn dock_activate(&mut self, out: usize, k: usize) {
        let entries = self.dock_entries();
        let Some(e) = entries.get(k).cloned() else { return };
        if e.is_launcher() {
            return self.launcher_from(out);
        }
        if !e.windows.is_empty() {
            if let Some(b) = self.backend.as_ref() {
                b.go_to_window(self.dock_next(&e));
            }
            return;
        }
        if let Some(app) = e.app.and_then(|i| self.dock_apps.get(i).cloned()) {
            self.spawn_app(&app, app.argv.clone());
        }
    }

    /// The window a click on an app's icon goes to: the one used last, and
    /// from there one that is minimized, or else the next.
    fn dock_next<'a>(&self, e: &'a Entry) -> &'a str {
        let minimized = |id: &&String| self.model.comp.windows.iter().any(|w| w.minimized && w.id == **id);
        let from = e.windows.iter().skip(1);
        let next = from.clone().find(minimized).or(from.clone().next());
        next.filter(|_| e.focused).unwrap_or(&e.windows[0])
    }

    /// The desktop app behind dock key `key` (a desktop id).
    pub(super) fn dock_app(&mut self, key: &str) -> Option<App> {
        if !of_app(key) {
            return None;
        }
        self.dock_apps().iter().find(|a| a.id == key).cloned()
    }

    /// Start `argv` for `app` (in a terminal if it wants one; niri's launch
    /// prep first).
    pub(super) fn spawn_app(&mut self, app: &App, mut argv: Vec<String>) {
        {
            if app.terminal {
                argv = app.named(&crate::launcher::desktop::terminal(&self.dock_apps)).running(argv);
            }
            if self.backend.as_ref().is_some_and(|b| b.name() == "niri") {
                let mut v = vec!["sh".into(), "-c".into(), format!("{} >/dev/null 2>&1 & exec \"$@\"", N::NIRI_LAUNCH_PREP), "sh".into()];
                v.extend(argv);
                argv = v;
            }
            self.spawn_detached(&argv);
        }
    }

    /// Scroll over icon `k`: cycle its windows. (The pointer stays, for the next
    /// turn of the wheel.)
    pub(super) fn dock_scroll(&mut self, k: usize, steps: i32) {
        let entries = self.dock_entries();
        let Some(e) = entries.get(k) else { return };
        if e.windows.len() < 2 {
            return;
        }
        let n = e.windows.len() as i32;
        let i = (steps.rem_euclid(n)) as usize;
        if let Some(b) = self.backend.as_ref() {
            b.focus_window(&e.windows[i]);
        }
    }

    /// Change the dock's settings, save, and lay every dock out again.
    pub(super) fn dock_set(&mut self, f: impl FnOnce(&mut DockSettings)) {
        f(&mut self.dock);
        self.dock.save();
        for o in &mut self.outs {
            // Anchors and size go out again (a new edge); the surface stays
            // mapped — no blink.
            o.dock.told = None;
            let d = o.drop_mut(Kind::Dock);
            d.surf.input = None;
            d.surf.prev_items.clear();
        }
        self.dirty_dock();
        self.dirty_notes();
    }

    /// Another look for the dock on monitor `i`: it comes out anew with it, and
    /// shows for a moment where it hides.
    pub(super) fn set_dock_look(&mut self, i: usize, look: DockLook) {
        let Some(name) = self.outs.get(i).map(|o| o.name.clone()).filter(|n| !n.is_empty()) else { return };
        let another = self.dock.look_of(&name) != look;
        self.dock_set(|s| s.set_look(&name, look));
        if another {
            let o = &mut self.outs[i].dock;
            (o.ext, o.hold_until) = (None, Some(Instant::now() + SHOWN));
        }
    }

    /// Launcher / IPC: show or hide the dock on the focused monitor.
    pub(super) fn toggle_dock(&mut self) -> bool {
        let i = self.focused_out();
        let on = !self.dock_on(i);
        self.set_dock_on(i, on);
        on
    }

    /// Show / hide the dock on monitor `i` (it dives out first).
    pub(super) fn set_dock_on(&mut self, i: usize, on: bool) {
        let Some(name) = self.outs.get(i).map(|o| o.name.clone()).filter(|n| !n.is_empty()) else { return };
        self.dock.set_on(&name, on);
        self.dock.save();
        self.dirty_dock();
        self.dirty_notes();
    }

    /// `xiq dock pin APP`: by desktop id, name or program.
    pub(super) fn dock_pin_named(&mut self, q: &str) -> Result<String, String> {
        let apps = self.dock_apps().to_vec();
        let ql = q.to_lowercase();
        let i = apps
            .iter()
            .position(|a| a.id == q || a.id.trim_end_matches(".desktop") == q)
            .or_else(|| apps.iter().position(|a| a.name.to_lowercase() == ql))
            .or_else(|| crate::launcher::match_app(&apps, q))
            .ok_or_else(|| format!("no app called {q}"))?;
        let id = apps[i].id.clone();
        self.dock_pin_toggle(&id);
        let pinned = self.dock.pinned.contains(&id);
        Ok(format!("{} {}", apps[i].name, if pinned { "pinned" } else { "unpinned" }))
    }

    pub(super) fn dock_pin_toggle(&mut self, key: &str) {
        if let Some(i) = self.dock.pinned.iter().position(|p| p == key) {
            self.dock.pinned.remove(i);
        } else if of_app(key) {
            self.dock.pinned.push(key.to_string());
        }
        self.dock.save();
        self.dirty_dock();
    }

    pub(super) fn render_dock(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let sw = self.outs[i].screen_w;
        // (Switched off: shown until it has dived away.)
        let showing = self.dock_on(i) || self.outs[i].dock.ext() > 0.001;
        let entries = if showing { self.dock_entries() } else { Vec::new() };
        if entries.is_empty() || sw == 0 {
            let o = &mut self.outs[i];
            let d = o.drop_mut(Kind::Dock);
            if d.drawn_h.is_some() {
                d.surf.unmap();
                d.drawn_h = None;
            }
            o.dock.told = None;
            o.drop_mut(Kind::Dock).surf.change = Change::Nothing;
            return;
        }
        let icons = count(&entries);
        let plan = self.dock_plan(i, icons);
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        let told = Told { plan: plan.at_rest(), reserve: self.dock_reserve(i), kept: self.dock_kept(i), bar: self.outs[i].bar_zone.max(0) as u32 };
        {
            let o = &mut self.outs[i];
            let d = &mut o.drops[Kind::Dock.drop_idx()];
            if d.surf.surface.is_none() {
                let id = sid(i, Kind::Dock);
                let surface = comp.create_surface(qh, id);
                let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Top, "xiq-dock".into(), qh, id);
                surface.set_buffer_scale(1);
                d.surf.surface = Some(surface);
                d.surf.layer = Some(layer);
            }
            if o.dock.told != Some(told) {
                if let Some(layer) = &d.surf.layer {
                    tell(layer, &told, d.surf.sc());
                }
                o.dock.told = Some(told);
                d.surf.change = Change::Full;
            }
        }
        let ext = self.outs[i].dock.ext();
        // The shared background look (Settings → Background), like the bar,
        // launcher and notifications.
        let mut items = plan.shapes(ext, N::bar_bg());
        let shapes = items.len();
        // Icons at their final places (uncovered by the roll).
        let mut hits = Vec::new();
        // (Only the dock under the pointer: the target is shared by all.)
        let hover = self.drop_hover_target.filter(|_| self.pointer.is_some_and(|p| p.kind == Kind::Dock && p.out == i));
        let mut icon_px = Vec::new();
        for e in &entries {
            let px = crate::app::up(plan.side(), self.outs[i].ui_scale());
            icon_px.push(self.icons.as_mut().and_then(|ic| ic.get_px(&e.icon, px)));
        }
        // Dragging an icon here: it follows the pointer, the others make
        // room where it would land.
        let drag = self.dock_drag.filter(|d| d.active && d.out == i && d.k < entries.len());
        let dragged = drag.map(|d| (d.k, self.dock_dragged(&d, &entries)));
        let mut places: Vec<usize> = (0..entries.len()).collect();
        if let Some((k, along)) = dragged {
            let to = drag.and_then(|d| self.dock_slot(&d, &entries, along)).unwrap_or(k);
            let moved = places.remove(k);
            places.insert(to, moved);
        }
        let slot_of = |k: usize| places.iter().position(|&p| p == k).unwrap_or(k) as u32;
        items.extend(plan.line());
        let mut order: Vec<usize> = (0..entries.len()).collect();
        if let Some((k, _)) = dragged {
            // The dragged one last: drawn on top.
            order.retain(|&o| o != k);
            order.push(k);
        }
        for k in order {
            let e = &entries[k];
            let from = match dragged {
                Some((held, along)) if held == k => along.clamp(0.0, plan.start(entries.len() as u32 - 1) as f64).round() as u32,
                _ => plan.start(slot_of(k)),
            };
            let r = plan.icon(from);
            let t = Target::DockItem(k as u8);
            items.extend(plan.behind(r, e.focused, hover == Some(t), ext));
            match &icon_px[k] {
                _ if e.is_launcher() => {
                    let by = plan.by_icon(MARK_IN).round() as u32;
                    let at = Rect::new(r.x + by, r.y + by, r.w - 2 * by, r.h - 2 * by);
                    items.extend(crate::bar::status::mark(at, 1.0));
                }
                Some(px) => items.push(Item::Image { rect: r, radius: plan.by_icon(10.0), px: px.clone() }),
                None => {
                    items.push(Item::Panel { rect: r, style: Style::default().bg(N::sel_tint()).radius(plan.by_icon(10.0)), tag: None });
                }
            }
            // Running: marks between the icon and the screen edge.
            items.extend(plan.marks(r, e.windows.len(), e.focused));
            hits.push(Hit { area: plan.takes(slot_of(k) as usize), track: r, target: t });
        }
        // What's uncovered so far, and the input.
        let vis = plan.seen(ext);
        let input = vec![plan.input(ext)];
        let moving = self.outs[i].dock.ext.as_ref().is_some_and(|t| t.is_active());
        let (blur, across) = (self.blur(), self.frame_across(i, Kind::Dock));
        let frosted = AppState::frost_theme();
        let AppState { fonts, outs, shm, .. } = self;
        let (Some(fonts), Some(shm)) = (fonts.as_ref(), shm.as_ref()) else { return };
        let d = outs[i].drop_mut(Kind::Dock);
        if d.surf.request_map() {
            return;
        }
        d.hits = if ext > 0.95 { hits } else { Vec::new() };
        let changed = if moving {
            None
        } else {
            match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
                Some(r) => Some(r),
                None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() => {
                    d.surf.change = Change::Nothing;
                    return;
                }
                None => None,
            }
        };
        let frost = d.surf.frost(frosted && ext > 0.01, &items[..shapes], fonts);
        d.surf.set_blur(blur.as_ref(), &comp, qh, frost);
        // Outline / shadow (Settings → Theme); none along its screen edge.
        // (Round the background alone: under the icons, some of which stand
        // out of it.)
        let deco = N::chrome_deco();
        let (open, free) = (plan.sides(ext, d.surf.sc()), plan.free());
        let mut dc = d.surf.deco.take_out();
        dc.across(across);
        let committed = d.surf.present(shm, &comp, qh, sid(i, Kind::Dock), input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            let clip = Rect::intersect(clip, free);
            dc.under(&mut b.clipped(clip), &items[..shapes], deco, open, fonts);
            let r = crate::ui::scene::CpuRenderer::new(fonts);
            r.render(&items[..shapes], &mut b.clipped(clip));
            dc.over(&mut b.clipped(clip), deco);
            let v = Rect::intersect(clip, vis);
            if v.w > 0 && v.h > 0 {
                r.render(&items[shapes..], &mut b.clipped(v));
            }
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(plan.surface().1);
            d.surf.prev_items = items;
        }
    }
}

#[cfg(test)]
#[path = "dock/minimized_tests.rs"]
mod minimized_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_is_read_back() {
        let mut s = DockSettings { enabled: true, edge: Edge::Right, mode: Mode::Autohide, look: DockLook::Shelf, pinned: vec!["firefox.desktop".into()], monitors: Default::default(), reserve: false, launcher: false };
        s.set_look("OUT-A", DockLook::Islands);
        s.set_edge("OUT-B", Edge::Left);
        assert_eq!(DockSettings::read(&s.kept()), s);
        s.launcher = true;
        s.set_size("OUT-B", |z| *z = Size { height: 60, icons: 83, width: Some(60) });
        assert_eq!((s.size_of("OUT-B").height, s.size_of("OUT-A")), (60, Size::default()));
        assert_eq!(DockSettings::read(&s.kept()), s);
    }

    /// The number that was kept before there were looks to choose from.
    #[test]
    fn a_look_that_is_a_number_is_the_usual_one() {
        let s = DockSettings::read(&serde_json::json!({ "look": 3, "monitors": { "A": { "on": true, "edge": "left" } } }));
        assert_eq!((s.look, s.look_of("A")), (DockLook::Droplet, DockLook::Droplet));
    }

    #[test]
    fn where_nothing_was_chosen_it_is_curved_and_windows_stay_clear_of_it() {
        let s = DockSettings::read(&serde_json::Value::Null);
        assert_eq!((s.on("A"), s.edge_of("A"), s.look_of("A")), (true, Edge::Bottom, DockLook::Curved));
        assert_eq!((s.mode_of("A"), s.reserve_of("A")), (Mode::Always, true));
        // One that was there before stays as it was.
        let had = DockSettings::read(&serde_json::json!({ "pinned": ["foot.desktop"] }));
        assert_eq!((had.look_of("A"), had.mode_of("A"), had.reserve_of("A")), (DockLook::Droplet, Mode::Dodge, false));
    }

    #[test]
    fn per_monitor_overrides_the_defaults() {
        let mut s = DockSettings { enabled: true, edge: Edge::Bottom, ..Default::default() };
        s.set_edge("OUT-A", Edge::Right);
        s.set_on("OUT-B", false);
        s.set_look("OUT-B", DockLook::Full);
        assert_eq!((s.on("OUT-A"), s.edge_of("OUT-A"), s.look_of("OUT-A")), (true, Edge::Right, DockLook::Curved));
        assert_eq!((s.on("OUT-B"), s.edge_of("OUT-B"), s.look_of("OUT-B")), (false, Edge::Bottom, DockLook::Full));
        assert_eq!((s.on("OUT-C"), s.edge_of("OUT-C")), (true, Edge::Bottom));
    }

    /// Choosing a look has the dock come out with it, also where it hides.
    #[test]
    fn a_dock_that_hides_shows_the_look_that_is_chosen() {
        let mut app = crate::app::input::tests::two_monitors(STYLE_FULL, 0);
        app.dock.enabled = true;
        app.dock.mode = Mode::Autohide;
        app.dock_apps = vec![App { id: "foot.desktop".into(), ..Default::default() }];
        app.dock_scan = Some(Instant::now());
        app.dock.pinned = vec!["foot.desktop".into()];
        app.step_dock(0.0);
        let to = |app: &AppState| app.outs[0].dock.ext.as_ref().map(|t| t.target());
        assert_eq!(to(&app), Some(0.0), "it hides");
        app.set_dock_look(0, DockLook::Shelf);
        app.step_dock(0.0);
        assert_eq!((app.dock_look(0), to(&app)), (DockLook::Shelf, Some(1.0)));
        assert_eq!(app.dock_look(1), DockLook::Curved, "the other monitor's is its own");
    }

    /// Each frame is drawn at once, as where another monitor is slower.
    #[test]
    fn a_dock_that_hides_is_drawn_until_nothing_of_it_is_left() {
        let mut app = crate::app::input::tests::two_monitors(STYLE_FULL, 0);
        app.dock.enabled = true;
        app.dock.mode = Mode::Autohide;
        app.outs[0].dock.ext = Some(Tween::new(1.0, N::UNROLL_S));
        let mut drawn = 1.0;
        for _ in 0..200 {
            app.outs[0].drop_mut(Kind::Dock).surf.change = Change::Nothing;
            app.step_dock(1.0 / 60.0);
            if app.outs[0].drop(Kind::Dock).surf.change != Change::Nothing {
                drawn = app.outs[0].dock.ext();
            }
        }
        assert_eq!(drawn, 0.0);
    }

    #[test]
    fn a_dock_as_long_as_its_side_begins_under_a_bar_that_stays() {
        for (mode, above) in [(0, true), (1, false)] {
            let mut app = crate::app::input::tests::two_monitors(STYLE_FULL, mode);
            (app.outs[0].geom_w, app.outs[0].geom_h, app.outs[0].bar_style) = (1920, 1080, STYLE_FULL);
            app.dock.set_edge("A", Edge::Left);
            app.dock.set_look("A", DockLook::Full);
            let r = app.dock_screen_rect(0, 3);
            assert_eq!((r.x, r.y, r.bottom()), (0, if above { app.outs[0].bar_h() } else { 0 }, 1080));
            app.dock.set_look("A", DockLook::Floating);
            assert_eq!(app.dock_kept(0).by, 0, "the others are in the middle of it");
        }
    }
}
