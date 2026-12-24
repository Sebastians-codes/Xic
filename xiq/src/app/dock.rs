//! The dock: pinned and running apps on any screen edge, in xiq's droplet
//! shape (it rolls out of its edge like the panels).
//!
//! Behaviours: **always** there; **autohide** (dives into the edge, touch
//! the edge to bring it back); **dodge** (there until a window on that
//! monitor would cover it). It also makes way for the rest of xiq: at the
//! bottom it dives before the launcher rises (which waits for it), at the
//! top before the bar unrolls; on the right, notifications attach to it.

use std::path::PathBuf;

use super::*;
use crate::launcher::desktop::App;
use crate::ui::anim::Tween;
use crate::ui::scene::{Item, Style};

pub const ICON: u32 = 44;
const CELL: u32 = 56;
const PAD: u32 = 12;
const F: u32 = 12;
/// Thickness of the dock (across its edge).
pub const THICK: u32 = ICON + 2 * 12;
/// How far off what made way the windows are before it comes back.
const CLEAR: i32 = 8;
/// After the pointer leaves, a hiding dock waits this long.
const HOLD: Duration = Duration::from_millis(650);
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
    fn vertical(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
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

/// One monitor's dock (behaviour / reserve: `None` = the shared setting).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockMon {
    pub on: bool,
    pub edge: Edge,
    pub mode: Option<Mode>,
    pub reserve: Option<bool>,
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
    pub look: u8,
    /// Reserve its space on its edge (windows stay clear of it).
    pub reserve: bool,
    /// Desktop ids, in order.
    pub pinned: Vec<String>,
}

fn state_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("xiq/dock.json"))
}

impl DockSettings {
    pub fn load() -> Self {
        let v: serde_json::Value =
            state_file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self {
            enabled: v["enabled"].as_bool().unwrap_or(true),
            edge: Edge::ALL.into_iter().find(|e| v["edge"].as_str() == Some(e.key())).unwrap_or_default(),
            mode: Mode::ALL.into_iter().find(|m| v["mode"].as_str() == Some(m.key())).unwrap_or_default(),
            look: v["look"].as_u64().unwrap_or(0) as u8,
            reserve: v["reserve"].as_bool().unwrap_or(false),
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
                    (k.clone(), DockMon { on, edge, mode, reserve })
                })
                .collect(),
        }
    }

    fn mon(&self, name: &str) -> DockMon {
        self.monitors.get(name).copied().unwrap_or(DockMon { on: self.enabled, edge: self.edge, mode: None, reserve: None })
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

    pub fn save(&self) {
        let Some(path) = state_file() else { return };
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let v = serde_json::json!({
            "enabled": self.enabled, "edge": self.edge.key(), "mode": self.mode.key(),
            "look": self.look, "pinned": self.pinned, "reserve": self.reserve,
            "monitors": self.monitors.iter().map(|(k, m)| {
                let mut o = serde_json::json!({"on": m.on, "edge": m.edge.key()});
                if let Some(x) = m.mode { o["mode"] = x.key().into(); }
                if let Some(r) = m.reserve { o["reserve"] = r.into(); }
                (k.clone(), o)
            }).collect::<serde_json::Map<_, _>>(),
        });
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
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
    /// Its windows, most recent first.
    pub windows: Vec<String>,
    pub focused: bool,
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

/// Where a dragged icon would land among `n`.
/// Room (layout px) around the dock for its drop shadow, on the three sides
/// away from its screen edge (Settings → Theme → Shadow).
pub const DOCK_ROOM: u32 = crate::ui::render::deco::SHADOW_MARGIN;

/// The room in force now.
pub fn dock_room() -> u32 {
    if N::shadows() { DOCK_ROOM } else { 0 }
}

/// Where the dock takes the pointer: what's uncovered of it (`vis`), or
/// hidden, a thin strip at the screen edge to call it back. `w` x `h`: the
/// dock, `len`: its body along the edge.
fn dock_input(edge: Edge, ext: f32, vis: Rect, w: u32, h: u32, len: u32) -> [i32; 4] {
    if ext > 0.05 {
        return [vis.x as i32, vis.y as i32, vis.w as i32, vis.h as i32];
    }
    let t = TRIGGER as i32;
    match edge {
        Edge::Bottom => [F as i32, h as i32 - t, len as i32, t],
        Edge::Top => [F as i32, 0, len as i32, t],
        Edge::Left => [0, F as i32, t, len as i32],
        Edge::Right => [w as i32 - t, F as i32, t, len as i32],
    }
}

/// What shows of a dock `w` x `h` rolled out by `ext_px`.
fn dock_shown(edge: Edge, ext_px: u32, w: u32, h: u32) -> Rect {
    match edge {
        Edge::Bottom => Rect::new(0, h - ext_px, w, ext_px),
        Edge::Top => Rect::new(0, 0, w, ext_px),
        Edge::Left => Rect::new(0, 0, ext_px, h),
        Edge::Right => Rect::new(w - ext_px, 0, ext_px, h),
    }
}

fn drop_slot(d: &DockDrag, n: usize) -> usize {
    let centre = (F + PAD + d.k as u32 * CELL + ICON / 2) as f64 + (d.cur - d.start);
    let s = ((centre - (F + PAD) as f64 - ICON as f64 / 2.0) / CELL as f64).round();
    (s.max(0.0) as usize).min(n.saturating_sub(1))
}

/// Per-monitor dock state.
#[derive(Default)]
pub struct DockOut {
    pub ext: Option<Tween>,
    hover: bool,
    hold_until: Option<Instant>,
    /// Windows were on the dock at the last look (dodge).
    covered: bool,
    pub geom: Option<(u32, u32, Edge, bool)>,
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

/// Dock body length (along its edge) for `n` icons.
fn body_len(n: usize) -> u32 {
    n.max(1) as u32 * CELL - (CELL - ICON) + 2 * PAD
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
        }
        &self.dock_apps
    }

    /// The desktop apps (scanned on demand), for icon lookups elsewhere.
    pub(super) fn dock_apps_now(&mut self) -> Vec<App> {
        self.dock_apps().to_vec()
    }

    /// The icons: pinned apps in order, then running ones not pinned.
    pub(super) fn dock_entries(&mut self) -> Vec<Entry> {
        // (Asked for on every pass of the loop: nothing is copied for it.)
        self.dock_apps();
        let (pinned, windows, apps) = (&self.dock.pinned, &self.model.comp.windows, &self.dock_apps);
        let found = &mut self.dock_found;
        let mut out: Vec<Entry> = pinned
            .iter()
            .filter_map(|id| {
                let i = apps.iter().position(|a| a.id == *id)?;
                Some(Entry { key: id.clone(), app: Some(i), icon: apps[i].icon.clone(), pinned: true, windows: Vec::new(), focused: false })
            })
            .collect();
        for w in windows {
            let app = found.app(apps, &w.app_id);
            let key = app.map_or_else(|| format!("win:{}", w.app_id), |i| apps[i].id.clone());
            match out.iter_mut().find(|e| e.key == key) {
                Some(e) => {
                    e.windows.push(w.id.clone());
                    e.focused |= w.focused;
                }
                None => out.push(Entry {
                    key,
                    app,
                    icon: app.map_or_else(|| w.app_id.clone(), |i| apps[i].icon.clone()),
                    pinned: false,
                    windows: vec![w.id.clone()],
                    focused: w.focused,
                }),
            }
        }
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

    /// The dock's screen rect on output `i` (fully out), for `n` icons.
    fn dock_screen_rect(&self, i: usize, n: usize) -> Rect {
        let o = &self.outs[i];
        let sh = if o.geom_w > 0 { o.geom_h * o.screen_w / o.geom_w } else { o.geom_h };
        let len = body_len(n);
        match self.dock_edge(i) {
            Edge::Bottom => Rect::new((o.screen_w.saturating_sub(len)) / 2, sh.saturating_sub(THICK), len, THICK),
            Edge::Top => Rect::new((o.screen_w.saturating_sub(len)) / 2, 0, len, THICK),
            Edge::Left => Rect::new(0, sh.saturating_sub(len) / 2, THICK, len),
            Edge::Right => Rect::new(o.screen_w.saturating_sub(THICK), sh.saturating_sub(len) / 2, THICK, len),
        }
    }

    /// Does the dock on output `i` have to make way for xiq itself?
    fn dock_blocked(&self, i: usize) -> bool {
        match self.dock_edge(i) {
            // The launcher rises from the bottom edge.
            Edge::Bottom => {
                (self.l_out == Some(i) && (self.launcher.open || self.l_ext.value() > 0.001))
                    || self.carousel.as_ref().is_some_and(|c| c.out == i)
                    || self.xlip.on(i)
            }
            // The bar (and its panels) unroll from the top edge.
            Edge::Top => {
                i == self.active_out
                    && (self.bar_wants || self.reveal_of(i) > 0.001)
            }
            _ => false,
        }
    }

    /// The bottom dock on output `i` is still out: the launcher waits.
    pub(super) fn dock_in_the_way(&self, i: usize, edge: Edge) -> bool {
        self.dock_edge(i) == edge && self.outs.get(i).is_some_and(|o| o.dock.ext() > 0.02)
    }

    /// Per frame: where each monitor's dock should be, and get it there.
    pub(super) fn step_dock(&mut self, dt: f32) -> bool {
        let entries = self.dock_entries().len();
        let now = Instant::now();
        let mut moved = false;
        for i in 0..self.outs.len() {
            if self.outs[i].screen_w == 0 {
                continue;
            }
            let rect = self.dock_screen_rect(i, entries);
            let hovered = self.hover[Kind::Dock.code()] && self.pointer.is_some_and(|p| p.kind == Kind::Dock && p.out == i);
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
            let show = entries > 0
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

    /// A right dock's flat inner face on output `i`, for notifications to
    /// climb onto: (top, bottom) in screen y — the straight stretch between
    /// its rounded ends — and how far it stands out from the edge now.
    pub(super) fn dock_face(&mut self, i: usize) -> Option<(u32, u32, u32)> {
        if self.dock_edge(i) != Edge::Right {
            return None;
        }
        let ext = self.outs.get(i)?.dock.ext();
        if ext < 0.01 {
            return None;
        }
        let n = self.dock_entries().len();
        if n == 0 {
            return None;
        }
        let r = self.dock_screen_rect(i, n);
        let round = 18;
        Some((r.y + round, r.bottom().saturating_sub(round), (THICK as f32 * ext).round() as u32))
    }

    /// Click on dock icon `k` of output `out`.
    pub(super) fn dock_press(&mut self, out: usize, k: usize, left: bool) {
        let entries = self.dock_entries();
        let Some(e) = entries.get(k).cloned() else { return };
        if !left {
            let at = self.pointer.map_or((0.0, 0.0), |p| (p.x, p.y));
            return self.open_dock_menu_at(out, Some((e.key.clone(), e.pinned)), at.0, at.1);
        }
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
        if !d.active && (d.cur - d.start).abs() > 6.0 {
            d.active = true;
        }
        self.dock_drag = Some(d);
        if d.active {
            self.outs[d.out].drop_mut(Kind::Dock).surf.change = Change::Full;
        }
    }

    /// Let go: a drag drops the icon in its new place (and pins it — the
    /// order you chose is kept); a click acts.
    pub(super) fn dock_release(&mut self) {
        let Some(d) = self.dock_drag.take() else { return };
        if !d.active {
            return self.dock_activate(d.k);
        }
        let mut keys: Vec<(String, bool)> = self.dock_entries().into_iter().map(|e| (e.key, e.pinned)).collect();
        if d.k >= keys.len() {
            return;
        }
        let to = drop_slot(&d, keys.len());
        let mut moved = keys.remove(d.k);
        moved.1 = !moved.0.starts_with("win:");
        keys.insert(to, moved);
        self.dock.pinned = keys.into_iter().filter(|(k, p)| *p && !k.starts_with("win:")).map(|(k, _)| k).collect();
        self.dock.save();
        self.outs[d.out].drop_mut(Kind::Dock).surf.change = Change::Full;
        self.dirty_dock();
    }

    /// Click on icon `k`: focus its window (cycle) or launch it.
    fn dock_activate(&mut self, k: usize) {
        let entries = self.dock_entries();
        let Some(e) = entries.get(k).cloned() else { return };
        if !e.windows.is_empty() {
            // Focus it; already focused -> the next of its windows.
            let id = if e.focused && e.windows.len() > 1 { e.windows[1].clone() } else { e.windows[0].clone() };
            if let Some(b) = self.backend.as_ref() {
                b.focus_window(&id);
            }
            return;
        }
        if let Some(app) = e.app.and_then(|i| self.dock_apps.get(i).cloned()) {
            self.spawn_app(&app, app.argv.clone());
        }
    }

    /// The desktop app behind dock key `key` (a desktop id).
    pub(super) fn dock_app(&mut self, key: &str) -> Option<App> {
        if key.starts_with("win:") {
            return None;
        }
        self.dock_apps().iter().find(|a| a.id == key).cloned()
    }

    /// Start `argv` for `app` (in a terminal if it wants one; niri's launch
    /// prep first).
    pub(super) fn spawn_app(&mut self, app: &App, mut argv: Vec<String>) {
        {
            if app.terminal {
                let mut t = crate::launcher::desktop::terminal(&self.dock_apps);
                t.push("-e".into());
                t.extend(argv);
                argv = t;
            }
            if self.backend.as_ref().is_some_and(|b| b.name() == "niri") {
                let mut v = vec!["sh".into(), "-c".into(), format!("{} >/dev/null 2>&1 & exec \"$@\"", N::NIRI_LAUNCH_PREP), "sh".into()];
                v.extend(argv);
                argv = v;
            }
            self.spawn_detached(&argv);
        }
    }

    /// Scroll over icon `k`: cycle its windows.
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
            o.dock.geom = None;
            let d = o.drop_mut(Kind::Dock);
            d.surf.input = None;
            d.surf.prev_items.clear();
        }
        self.dirty_dock();
        self.dirty_notes();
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
        } else if !key.starts_with("win:") {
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
            o.dock.geom = None;
            o.drop_mut(Kind::Dock).surf.change = Change::Nothing;
            return;
        }
        let edge = self.dock_edge(i);
        let len = body_len(entries.len());
        let (w, h) = if edge.vertical() { (THICK, len + 2 * F) } else { (len + 2 * F, THICK) };
        // The surface: the dock plus its shadow room on the three sides away
        // from its edge; (sx, sy) where the dock sits in it.
        let room = dock_room();
        let (sx, sy, sw2, sh2) = match edge {
            Edge::Bottom => (room, room, w + 2 * room, h + room),
            Edge::Top => (room, 0, w + 2 * room, h + room),
            Edge::Left => (0, room, w + room, h + 2 * room),
            Edge::Right => (room, room, w + room, h + 2 * room),
        };
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        let reserve = self.dock_reserve(i);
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
            if o.dock.geom != Some((sw2, sh2, edge, reserve)) {
                if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                    layer.set_layer(Layer::Top);
                    layer.set_anchor(match edge {
                        Edge::Bottom => Anchor::Bottom,
                        Edge::Top => Anchor::Top,
                        Edge::Left => Anchor::Left,
                        Edge::Right => Anchor::Right,
                    });
                    // Reserved: windows keep clear of its edge (by its thickness).
                    layer.set_exclusive_zone(if reserve { crate::app::upi(THICK as i32, d.surf.sc()) } else { -1 });
                    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                    layer.set_size(crate::app::up(sw2, d.surf.sc()), crate::app::up(sh2, d.surf.sc()));
                    let _ = surface;
                }
                o.dock.geom = Some((sw2, sh2, edge, reserve));
                d.surf.change = Change::Full;
            }
        }
        let ext = self.outs[i].dock.ext();
        let ext_px = (THICK as f32 * ext).round();
        // The shared background look (Settings → Background), like the bar,
        // launcher and notifications.
        let bg = N::bar_bg();
        let shape = match edge {
            Edge::Bottom => Item::Rise { x: F as f32, bottom: h as f32, w: len as f32, ext: ext_px, fillet: F as f32, radius: 18.0, color: bg },
            Edge::Top => Item::Droplet { x: F as f32, y: 0.0, w: len as f32, ext: ext_px, fillet: F as f32, radius: 18.0, color: bg },
            Edge::Left => Item::SideDrop { edge: 0.0, top: F as f32, h: len as f32, ext: ext_px, fillet: F as f32, radius: 18.0, color: bg, left: true },
            Edge::Right => Item::SideDrop { edge: w as f32, top: F as f32, h: len as f32, ext: ext_px, fillet: F as f32, radius: 18.0, color: bg, left: false },
        };
        // Icons at their final places (uncovered by the roll).
        let mut items = vec![shape];
        let mut hits = Vec::new();
        // (Only the dock under the pointer: the target is shared by all.)
        let hover = self.drop_hover_target.filter(|_| self.pointer.is_some_and(|p| p.kind == Kind::Dock && p.out == i));
        let mut icon_px = Vec::new();
        for e in &entries {
            let px = crate::app::up(ICON, self.outs[i].ui_scale());
            icon_px.push(self.icons.as_mut().and_then(|ic| ic.get_px(&e.icon, px)));
        }
        let across = (THICK - ICON) / 2;
        // Dragging an icon here: it follows the pointer, the others make
        // room where it would land.
        let drag = self.dock_drag.filter(|d| d.active && d.out == i && d.k < entries.len());
        let slot_of = |k: usize| -> u32 {
            let Some(d) = drag else { return k as u32 };
            let to = drop_slot(&d, entries.len());
            let k = k as i64;
            let (from, to) = (d.k as i64, to as i64);
            (if from < to && k > from && k <= to {
                k - 1
            } else if to < from && k >= to && k < from {
                k + 1
            } else {
                k
            }) as u32
        };
        let mut order: Vec<usize> = (0..entries.len()).collect();
        if let Some(d) = drag {
            // The dragged one last: drawn on top.
            order.retain(|&k| k != d.k);
            order.push(d.k);
        }
        for k in order {
            let e = &entries[k];
            let along = match drag {
                Some(d) if d.k == k => {
                    let lo = (F + PAD) as f64;
                    let hi = (F + PAD + (entries.len() as u32 - 1) * CELL) as f64;
                    ((F + PAD + k as u32 * CELL) as f64 + d.cur - d.start).clamp(lo, hi).round() as u32
                }
                _ => F + PAD + slot_of(k) * CELL,
            };
            let r = if edge.vertical() { Rect::new(across, along, ICON, ICON) } else { Rect::new(along, across, ICON, ICON) };
            let t = Target::DockItem(k as u8);
            if hover == Some(t) {
                let hr = Rect::new(r.x - 5, r.y - 5, r.w + 10, r.h + 10);
                items.push(Item::Panel { rect: hr, style: Style::default().bg(N::hover_tint()).radius(12.0), tag: None });
            }
            match &icon_px[k] {
                Some(px) => items.push(Item::Image { rect: r, radius: 10.0, px: px.clone() }),
                None => {
                    items.push(Item::Panel { rect: r, style: Style::default().bg(N::sel_tint()).radius(10.0), tag: None });
                }
            }
            // Running: dots between the icon and the screen edge (one per
            // window, up to three), in the accent: full on the focused app,
            // softer on the rest.
            let n = e.windows.len().min(3) as u32;
            if n > 0 {
                let c = if e.focused { N::accent() } else { crate::widgets::with_alpha(N::accent(), 0.55) };
                for j in 0..n {
                    let off = (j as f32 - (n - 1) as f32 / 2.0) * 7.0;
                    let (cx, cy) = match edge {
                        Edge::Bottom => ((r.x + ICON / 2) as f32 + off, (h - 4) as f32),
                        Edge::Top => ((r.x + ICON / 2) as f32 + off, 4.0),
                        Edge::Left => (4.0, (r.y + ICON / 2) as f32 + off),
                        Edge::Right => ((w - 4) as f32, (r.y + ICON / 2) as f32 + off),
                    };
                    items.push(Item::Pill { x: cx - 2.0, y: cy - 2.0, w: 4.0, h: 4.0, color: c });
                }
            }
            hits.push(Hit { area: Rect::new(r.x.saturating_sub(5), r.y.saturating_sub(5), r.w + 10, r.h + 10), track: r, target: t });
        }
        // What's uncovered so far, and the input: the body, or (hidden) a
        // thin strip at the screen edge to call it back.
        let vis = dock_shown(edge, ext_px as u32, w, h);
        let input = vec![dock_input(edge, ext, vis, w, h, len)];
        // Everything into place in the surface (the shadow room around it).
        crate::ui::scene::translate_items(&mut items, sx, sy);
        let shift = |r: Rect| Rect::new(r.x + sx, r.y + sy, r.w, r.h);
        let hits: Vec<Hit> = hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target }).collect();
        let vis = shift(vis);
        let input: Vec<[i32; 4]> = input.into_iter().map(|[x, y, w, h]| [x + sx as i32, y + sy as i32, w, h]).collect();
        let moving = self.outs[i].dock.ext.as_ref().is_some_and(|t| t.is_active());
        let blur = self.blur();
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
                None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() && d.surf.settled() => {
                    d.surf.change = Change::Nothing;
                    return;
                }
                None => None,
            }
        };
        let frost = d.surf.frost(frosted && ext > 0.01, &items[..1], sw2, sh2, fonts);
        d.surf.set_blur(blur.as_ref(), &comp, qh, frost);
        // Outline / shadow (Settings → Theme); none along its screen edge.
        let deco = N::chrome_deco();
        let open = crate::ui::render::deco::Open {
            top: edge == Edge::Top,
            bottom: edge == Edge::Bottom,
            left: edge == Edge::Left,
            right: edge == Edge::Right,
            top_row: 0,
        };
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, &comp, qh, sid(i, Kind::Dock), input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            dc.under(&mut b.clipped(clip), &items[..1], deco, open, fonts);
            let r = crate::ui::scene::CpuRenderer::new(fonts);
            r.render(&items[..1], &mut b.clipped(clip));
            let v = Rect::intersect(clip, vis);
            if v.w > 0 && v.h > 0 {
                r.render(&items[1..], &mut b.clipped(v));
            }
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

    #[test]
    fn settings_round_trip() {
        let s = DockSettings { enabled: true, edge: Edge::Right, mode: Mode::Autohide, look: 3, pinned: vec!["firefox.desktop".into()], monitors: Default::default(), reserve: false };
        let v = serde_json::json!({ "enabled": s.enabled, "edge": s.edge.key(), "mode": s.mode.key(), "look": s.look, "pinned": s.pinned });
        let back_edge = Edge::ALL.into_iter().find(|e| v["edge"].as_str() == Some(e.key()));
        let back_mode = Mode::ALL.into_iter().find(|m| v["mode"].as_str() == Some(m.key()));
        assert_eq!((back_edge, back_mode), (Some(Edge::Right), Some(Mode::Autohide)));
    }

    #[test]
    fn per_monitor_overrides_the_defaults() {
        let mut s = DockSettings { enabled: true, edge: Edge::Bottom, ..Default::default() };
        s.set_edge("OUT-A", Edge::Right);
        s.set_on("OUT-B", false);
        assert_eq!((s.on("OUT-A"), s.edge_of("OUT-A")), (true, Edge::Right));
        assert_eq!((s.on("OUT-B"), s.edge_of("OUT-B")), (false, Edge::Bottom));
        assert_eq!((s.on("OUT-C"), s.edge_of("OUT-C")), (true, Edge::Bottom));
    }

    #[test]
    fn a_dragged_icon_lands_where_it_is_dropped() {
        let d = |k: usize, dx: f64| DockDrag { out: 0, k, start: 100.0, cur: 100.0 + dx, active: true };
        assert_eq!(drop_slot(&d(0, 0.0), 4), 0);
        assert_eq!(drop_slot(&d(0, CELL as f64), 4), 1);
        assert_eq!(drop_slot(&d(0, CELL as f64 * 0.4), 4), 0, "under half a cell: stays");
        assert_eq!(drop_slot(&d(3, -(CELL as f64) * 2.0), 4), 1);
        assert_eq!(drop_slot(&d(1, 9999.0), 4), 3, "past the end: last");
        assert_eq!(drop_slot(&d(2, -9999.0), 4), 0);
    }

    /// The strip that calls a hidden dock back stays its own while it rolls
    /// out: a pointer resting on it is not left behind.
    #[test]
    fn a_dock_coming_out_keeps_the_strip_that_called_it() {
        let len = body_len(3);
        for edge in Edge::ALL {
            let (w, h) = if edge.vertical() { (THICK, len + 2 * F) } else { (len + 2 * F, THICK) };
            let at = |ext: f32| dock_input(edge, ext, dock_shown(edge, (THICK as f32 * ext).round() as u32, w, h), w, h, len);
            let [sx, sy, sw, sh] = at(0.0);
            for k in 0..=1000 {
                let [x, y, rw, rh] = at(k as f32 / 1000.0);
                assert!(x <= sx && y <= sy && x + rw >= sx + sw && y + rh >= sy + sh, "{edge:?} at {k}");
            }
        }
    }

    #[test]
    fn length_grows_with_icons() {
        assert_eq!(body_len(1), ICON + 2 * PAD);
        assert_eq!(body_len(3) - body_len(2), CELL);
    }
}
