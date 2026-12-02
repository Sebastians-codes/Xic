//! Settings: one panel for what's per monitor — UI scale and the dock —
//! plus the look (bar background, colours, wallpapers). Opens centred on
//! the focused monitor from the launcher ("Settings"), the bar's
//! right-click menu or `xiq settings`. It takes the keyboard while open:
//! Escape or Q closes it.
//!
//! Monitors are listed as the compositor names them; nothing is assumed.

use super::dock::{Edge, Mode};
use super::scale::STEPS;
use super::*;
use crate::ui::scene::{Align, HAlign, Item, Style};
use crate::widgets::mix;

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

/// The pages: per monitor (display, bar, dock), then for all of them.
const PAGES: [&str; 5] = ["Display", "Bar", "Dock", "Lock & idle", "Theme"];
const PAGE_DISPLAY: u8 = 0;
const PAGE_BAR: u8 = 1;
const PAGE_DOCK: u8 = 2;
const PAGE_LOCK: u8 = 3;
const PAGE_THEME: u8 = 4;
/// The most rows a page has (the bar's).
const PAGE_ROWS: u32 = 6;
const ROW_H: u32 = 40;
const SEG_H: u32 = 28;
/// Room around the panel for its drop shadow (shadows on).
const SHADOW_ROOM: u32 = 28;

/// What a press on the panel does (per-monitor ones act on the selected
/// monitor's tab).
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
            Act::Frost(k) => (22, k, 0),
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
            22 => Act::Frost(a),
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
    pub bar_look: u8,
    pub idle: super::idle::IdlePrefs,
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

/// The panel's height: the tallest page, or the sidebar if it's taller
/// (it grows with the monitors) — the same on every page, so switching
/// pages never resizes it.
pub fn height(v: &View) -> u32 {
    let page = PAD + TITLE_H + PAGE_ROWS * ROW_H + PAD;
    let mons = v.mons.len().max(1) as u32;
    let side = PAD + mons * (SIDE_HEAD + PAGE_LOCK as u32 * SIDE_ROW + SIDE_GAP) + SIDE_HEAD + 2 * SIDE_ROW + PAD;
    page.max(side)
}

/// Display list + pointer targets.
pub fn layout(v: &View, hover: Option<Target>, fonts: &FontSet, anim: &SetAnim) -> (Vec<Item>, Vec<Hit>) {
    let h = height(v);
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
    // (The page sits right of the sidebar.)
    let (x0, x1) = (SIDE_W + PAD, W - PAD);
    // Segmented control: labels in equal cells, the chosen one in accent.
    let seg = |items: &mut Vec<Item>, hits: &mut Vec<Hit>, x: u32, y: u32, cell: u32, labels: &[String], on: Option<usize>, act: &dyn Fn(usize) -> Act| {
        let total = cell * labels.len() as u32;
        items.push(Item::Panel { rect: Rect::new(x, y, total, SEG_H), style: Style::default().bg(N::track()).radius((SEG_H / 2) as f32), tag: None });
        // The highlight slides from the old choice to the new (keyed by the
        // row's action kind), the labels' colours cross-fading under it.
        let row_key = 2 << 24 | (act(0).code().0 as u32) << 16 | (y & 0xffff);
        let pos = on.map(|k| anim.get(row_key, k as f32));
        for k in 0..labels.len() {
            let r = Rect::new(x + k as u32 * cell, y, cell, SEG_H);
            let t = act(k).target();
            if hover == Some(t) && on != Some(k) {
                items.push(Item::Pill { x: r.x as f32 + 2.0, y: r.y as f32 + 2.0, w: r.w as f32 - 4.0, h: r.h as f32 - 4.0, color: N::hover_tint() });
            }
            hits.push(Hit { area: r, track: r, target: t });
        }
        if let Some(p) = pos {
            items.push(Item::Pill { x: x as f32 + p * cell as f32 + 2.0, y: y as f32 + 2.0, w: cell as f32 - 4.0, h: SEG_H as f32 - 4.0, color: N::accent() });
        }
        for (k, l) in labels.iter().enumerate() {
            let r = Rect::new(x + k as u32 * cell, y, cell, SEG_H);
            let t = act(k).target();
            let under = pos.map_or(0.0, |p| (1.0 - (p - k as f32).abs()).clamp(0.0, 1.0));
            let rest = if hover == Some(t) { N::fg() } else { N::dim() };
            items.push(text(r, l, mix(rest, N::on_accent(), under), 12.0, 0.0, HAlign::Center));
        }
    };
    let switch_if = |items: &mut Vec<Item>, hits: &mut Vec<Hit>, x: u32, y: u32, on: bool, t: Target, enabled: bool| {
        let r = Rect::new(x, y + (ROW_H - 24) / 2, 46, 24);
        if !enabled {
            // Greyed out: off, no target.
            items.push(Item::Pill { x: r.x as f32, y: r.y as f32, w: r.w as f32, h: r.h as f32, color: N::hover_tint() });
            items.push(Item::Pill { x: (r.x + 2) as f32, y: (r.y + 2) as f32, w: 20.0, h: 20.0, color: N::dot() });
            return;
        }
        // The knob slides across, the track fading to the accent.
        let f = anim.get(key_switch(t), on as u8 as f32);
        let off = if hover == Some(t) { N::dot() } else { N::track() };
        items.push(Item::Pill { x: r.x as f32, y: r.y as f32, w: r.w as f32, h: r.h as f32, color: mix(off, N::accent(), f) });
        let kx = r.x as f32 + 2.0 + f * (r.w as f32 - 24.0);
        items.push(Item::Pill { x: kx, y: (r.y + 2) as f32, w: 20.0, h: 20.0, color: mix(N::fg(), N::on_accent(), f) });
        hits.push(Hit { area: r, track: r, target: t });
    };
    let switch = |items: &mut Vec<Item>, hits: &mut Vec<Hit>, x: u32, y: u32, on: bool, t: Target| switch_if(items, hits, x, y, on, t, true);
    // A setting's name, with a quiet line under it when it needs one.
    let label = |items: &mut Vec<Item>, y: u32, name: &str, sub: &str| {
        if sub.is_empty() {
            items.push(text(Rect::new(x0, y, 220, ROW_H), name, N::fg(), 13.0, 0.0, HAlign::Left));
        } else {
            items.push(text(Rect::new(x0, y, 220, ROW_H / 2 + 4), name, N::fg(), 13.0, 0.0, HAlign::Left));
            items.push(text(Rect::new(x0, y + ROW_H / 2, 300, ROW_H / 2 - 4), sub, N::dim(), 11.0, 0.0, HAlign::Left));
        }
    };

    // ---- the sidebar: each monitor and its pages, then the shared ones.
    items.push(Item::Panel { rect: Rect::new(0, 0, SIDE_W, h), style: Style::default().bg(N::hover_tint()).radius(20.0), tag: None });
    let (sx, sw) = (SIDE_PAD, SIDE_W - 2 * SIDE_PAD);
    let side_head = |items: &mut Vec<Item>, y: u32, s: &str, right: &str| {
        items.push(text(Rect::new(sx + 10, y, sw - 10, SIDE_HEAD), &s.to_uppercase(), N::dim(), 11.0, 1.5, HAlign::Left));
        if !right.is_empty() {
            items.push(text(Rect::new(sx, y, sw - 8, SIDE_HEAD), right, N::dim(), 10.0, 0.0, HAlign::Right));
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
        items.push(text(Rect::new(r.x + 14, r.y, r.w - 18, r.h), s, mix(N::dim(), N::fg(), f.max((hover == Some(t)) as u8 as f32)), 13.0, 0.0, HAlign::Left));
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

    // ---- the page: its title, then its rows.
    let Some(m) = v.mons.get(v.sel) else { return (items, hits) };
    let title = if v.page < PAGE_LOCK { format!("{} \u{00b7} {}", PAGES[v.page as usize], m.name) } else { PAGES[v.page as usize].to_string() };
    items.push(text(Rect::new(x0, PAD, x1 - x0, TITLE_H - 12), &title, N::fg(), 17.0, 0.0, HAlign::Left));
    let mut y = PAD + TITLE_H;
    match v.page {
        PAGE_DISPLAY => {
        let scale_labels: Vec<String> = STEPS.iter().map(|s| format!("{}%", (s * 100.0).round())).collect();
        let cell = 52;
        label(&mut items, y, "Size", "xiq on this monitor");
        let on = STEPS.iter().position(|s| (s - m.scale).abs() < 0.01);
        seg(&mut items, &mut hits, x1 - cell * STEPS.len() as u32, y + (ROW_H - SEG_H) / 2, cell, &scale_labels, on, &|s| Act::Scale(s as u8));
        y += ROW_H;
        let looks: Vec<String> = super::widget::LOOKS.iter().map(|s| s.to_string()).collect();
        let lcell = 84;
        // (Everything of xiq's except the applets, which have their own looks.)
        label(&mut items, y, "Background", "bar, dock, launcher, notifications, menus");
        seg(&mut items, &mut hits, x1 - lcell * looks.len() as u32, y + (ROW_H - SEG_H) / 2, lcell, &looks, Some(m.look as usize), &|l| Act::BarLook(l as u8));
        y += ROW_H;
        }
        PAGE_BAR => {
        let styles: Vec<String> = BAR_STYLES.iter().map(|s| s.to_string()).collect();
        let notch = m.bar.style == STYLE_NOTCH;
        let sub = if notch { "hides away; the clock pill hangs from the top" } else { "always there: tray, volume, network, battery" };
        label(&mut items, y, "Style", sub);
        seg(&mut items, &mut hits, x1 - 96 * 3, y + (ROW_H - SEG_H) / 2, 96, &styles, Some(m.bar.style as usize), &|k| Act::BarStyle(k as u8));
        y += ROW_H;
        let sub = if notch { "the song droplet under the clock" } else { "the song beside the clock" };
        label(&mut items, y, "Now playing", sub);
        switch(&mut items, &mut hits, x1 - 46, y, m.bar.np, Act::BarNp.target());
        y += ROW_H;
        // (Same spot as the song droplet: they share it, the song cut shorter.)
        let shared = m.bar.np;
        let why = if !notch {
            "notch only"
        } else if shared {
            "workspace dots beside the song while the bar is in"
        } else {
            "workspace dots beside the clock while the bar is in"
        };
        label(&mut items, y, "Workspaces droplet", why);
        switch_if(&mut items, &mut hits, x1 - 46, y, m.bar.ws_drop && notch, Act::BarWs.target(), notch);
        y += ROW_H;
        label(&mut items, y, "Clock", "");
        switch(&mut items, &mut hits, x1 - 46, y, m.bar.clock, Act::BarClock.target());
        y += ROW_H;
        let clock_labels: Vec<String> = ["Always visible", "Autohide", "Dodge windows"].iter().map(|s| s.to_string()).collect();
        // (The notch's clock pill, or a classic bar itself: how it hides.)
        // (The clock off, the workspaces droplet in its place goes by it.)
        let what = if !notch { "Behaviour" } else if !m.bar.clock && m.bar.ws_drop { "Droplet" } else { "Clock pill" };
        label(&mut items, y, what, "");
        seg(&mut items, &mut hits, x1 - 120 * 3, y + (ROW_H - SEG_H) / 2, 120, &clock_labels, Some(m.bar.clock_mode as usize), &|k| Act::ClockMode(k as u8));
        y += ROW_H;
        // (Only for an always-visible pill: a hiding one reserves nothing. A
        // classic bar always reserves its space.)
        let can = m.bar.clock_mode == 0 && (!notch || m.bar.clock || m.bar.ws_drop);
        let why = match (notch, m.bar.clock, m.bar.clock_mode) {
            (false, _, 0) => "windows stay below the bar".to_string(),
            (false, _, 1) => "off while the bar is set to Autohide".to_string(),
            (false, _, _) => "off while the bar is set to Dodge windows".to_string(),
            (_, false, _) if !m.bar.ws_drop => "off while the clock and workspaces droplet are off".to_string(),
            (_, false, 0) => "windows stay below the workspaces droplet".to_string(),
            (_, _, 1) => "off while the clock pill is set to Autohide".to_string(),
            (_, _, 2) => "off while the clock pill is set to Dodge windows".to_string(),
            _ => "windows stay below the clock pill (the bar when pinned)".to_string(),
        };
        label(&mut items, y, "Reserve space", &why);
        switch_if(&mut items, &mut hits, x1 - 46, y, m.bar.reserve && can, Act::Reserve.target(), can);
        y += ROW_H;
        }
        PAGE_DOCK => {
        let edge_labels: Vec<String> = Edge::ALL.iter().map(|e| e.label().to_string()).collect();
        let ecell = 72;
        label(&mut items, y, "Show", "");
        let sx = x1 - ecell * 4;
        switch(&mut items, &mut hits, sx - 46 - 16, y, m.dock_on, Act::DockOn.target());
        let on = m.dock_on.then(|| Edge::ALL.iter().position(|e| *e == m.dock_edge)).flatten();
        seg(&mut items, &mut hits, sx, y + (ROW_H - SEG_H) / 2, ecell, &edge_labels, on, &|e| Act::DockEdge(e as u8));
        y += ROW_H;
        let mode_labels: Vec<String> = Mode::ALL.iter().map(|x| x.label().to_string()).collect();
        label(&mut items, y, "Behaviour", "");
        let on = Mode::ALL.iter().position(|x| *x == m.dock_mode);
        seg(&mut items, &mut hits, x1 - 120 * 3, y + (ROW_H - SEG_H) / 2, 120, &mode_labels, on, &|k| Act::DockMode(k as u8));
        y += ROW_H;
        let can = m.dock_on && m.dock_mode == Mode::Always;
        let why = if !m.dock_on {
            "off while the dock is hidden here".to_string()
        } else if m.dock_mode != Mode::Always {
            format!("off while the dock is set to {}", m.dock_mode.label())
        } else {
            "windows stay clear of the dock's edge".to_string()
        };
        label(&mut items, y, "Reserve space", &why);
        switch_if(&mut items, &mut hits, x1 - 46, y, m.dock_reserve && can, Act::DockReserve.target(), can);
        y += ROW_H;
        }
        PAGE_LOCK => {
        let mins = |m: &u32, never: &str| if *m == 0 { never.to_string() } else { format!("{m} min") };
        let lock_labels: Vec<String> = super::idle::LOCK_CHOICES.iter().map(|m| mins(m, "Never")).collect();
        let on = super::idle::LOCK_CHOICES.iter().position(|m| *m == v.idle.lock_min);
        label(&mut items, y, "Lock after", "idle this long (it also locks before suspend)");
        seg(&mut items, &mut hits, x1 - 62 * 6, y + (ROW_H - SEG_H) / 2, 62, &lock_labels, on, &|k| Act::LockAfter(k as u8));
        y += ROW_H;
        let off_labels: Vec<String> = super::idle::OFF_CHOICES.iter().map(|m| if *m == 0 { "Never".to_string() } else { format!("+{m} min") }).collect();
        let on = super::idle::OFF_CHOICES.iter().position(|m| *m == v.idle.off_min);
        let why = if v.idle.lock_min == 0 { "off while it never locks" } else { "screens off this long after the lock" };
        label(&mut items, y, "Screens off", why);
        seg(&mut items, &mut hits, x1 - 72 * 4, y + (ROW_H - SEG_H) / 2, 72, &off_labels, on, &|k| Act::ScreensOff(k as u8));
        y += ROW_H;
        }
        _ => {
        let button = |items: &mut Vec<Item>, hits: &mut Vec<Hit>, r: Rect, label: &str, act: Act| {
            let t = act.target();
            let bg = if hover == Some(t) { N::sel_tint() } else { N::hover_tint() };
            items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius((r.h / 2) as f32), tag: None });
            items.push(text(r, label, N::fg(), 13.0, 0.0, HAlign::Center));
            hits.push(Hit { area: r, track: r, target: t });
        };
        let bw = 150;
        button(&mut items, &mut hits, Rect::new(x1 - 2 * bw - 10, y + (ROW_H - SEG_H) / 2, bw, SEG_H), "Colours\u{2026}", Act::Colours);
        button(&mut items, &mut hits, Rect::new(x1 - bw, y + (ROW_H - SEG_H) / 2, bw, SEG_H), "Wallpapers\u{2026}", Act::Wallpapers);
        label(&mut items, y, "Colours & wallpapers", "");
        y += ROW_H;
        // Outline / shadow: the bar, launcher, dock, wallpapers and this panel
        // (applets have their own, in their right-click menu).
        let outline_labels: Vec<String> = N::OUTLINES.iter().map(|s| s.to_string()).collect();
        label(&mut items, y, "Outline", "bar, launcher, dock, wallpapers, settings");
        seg(&mut items, &mut hits, x1 - 90 * 3, y + (ROW_H - SEG_H) / 2, 90, &outline_labels, Some(N::outline_mode() as usize), &|k| Act::Outline(k as u8));
        y += ROW_H;
        label(&mut items, y, "Shadow", "a soft drop shadow under the same");
        switch(&mut items, &mut hits, x1 - 46, y, N::shadows(), Act::Shadow.target());
        y += ROW_H;
        // (Everything frosted includes the accents.)
        let frost_labels: Vec<String> = ["Off", "Accents", "Everything"].iter().map(|s| s.to_string()).collect();
        let on = if N::frost_contents() { 2 } else if N::frost_accents() { 1 } else { 0 };
        label(&mut items, y, "Frosted", "see-through accents, or all text too");
        seg(&mut items, &mut hits, x1 - 96 * 3, y + (ROW_H - SEG_H) / 2, 96, &frost_labels, Some(on), &|k| Act::Frost(k as u8));
        y += ROW_H;
        let fps_labels: Vec<String> = N::FPS_CHOICES.iter().map(|f| if *f == 0 { "Auto".to_string() } else { f.to_string() }).collect();
        let on = N::FPS_CHOICES.iter().position(|f| *f == N::fps_cap());
        label(&mut items, y, "Frame rate", "animations and redraws (Auto: the display's)");
        seg(&mut items, &mut hits, x1 - 64 * 5, y + (ROW_H - SEG_H) / 2, 64, &fps_labels, on, &|k| Act::Fps(k as u8));
        y += ROW_H;
        label(&mut items, y, "Snap applets", "one gap from edges, the bar and other applets");
        switch(&mut items, &mut hits, x1 - 46, y, N::snap_on(), Act::Snap.target());
        }
    }
    let _ = y;
    (items, hits)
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
            page: self.settings_page.min(PAGE_THEME),
            bar_look: N::bar_look(),
            idle: self.idle_prefs,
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
        self.outs[i].drop_mut(Kind::Settings).surf.change = Change::Full;
    }

    /// The fade-out finished: take the panel away (unmapped next frame).
    pub(super) fn finish_settings_close(&mut self) {
        self.settings_anim.closing = false;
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
            Act::Snap => {
                N::set_snap(!N::snap_on());
                crate::app::picker::save_theme();
            }
            Act::Nav(k, p) => {
                self.settings_tab = Some(k as usize);
                self.settings_page = p.min(PAGE_THEME);
            }
            Act::Scale(s) => {
                if let Some(&v) = STEPS.get(s as usize) {
                    self.set_ui_scale(i, v);
                }
            }
            Act::BarNp => {
                self.bar_prefs.edit(&name, |b| b.np = !b.np);
                self.redraw_all();
            }
            Act::BarWs => {
                self.bar_prefs.edit(&name, |b| b.ws_drop = !b.ws_drop);
                if self.bar_prefs.of(&name).ws_drop {
                    self.ws_drop.set(0.0); // drop in fresh
                    self.ws_drop.to(1.0);
                }
                self.redraw_all();
            }
            Act::BarClock => {
                self.bar_prefs.edit(&name, |b| b.clock = !b.clock);
                self.redraw_all();
            }
            Act::ClockMode(m) => {
                self.bar_prefs.edit(&name, |b| b.clock_mode = m.min(2));
                self.redraw_all();
            }
            Act::BarStyle(s) => {
                self.bar_prefs.edit(&name, |b| b.style = s.min(STYLE_FLOAT));
                self.redraw_all();
            }
            Act::Reserve => {
                self.bar_prefs.edit(&name, |b| b.reserve = !b.reserve);
                self.redraw_all();
            }
            Act::DockOn => {
                let on = !self.dock_on(i);
                self.set_dock_on(i, on);
            }
            Act::DockEdge(e) => {
                let edge = Edge::ALL[e as usize % 4];
                self.dock_set(|s| {
                    s.set_edge(&name, edge);
                    s.set_on(&name, true);
                });
            }
            Act::DockMode(m) => self.dock_set(|s| s.set_mode(&name, Mode::ALL[m as usize % 3])),
            Act::DockReserve => {
                let r = !self.dock.reserve_of(&name);
                self.dock_set(|s| s.set_reserve(&name, r));
            }
            Act::BarLook(l) => {
                self.bar_prefs.edit(&name, |b| b.look = Some(l));
                self.redraw_all();
            }
            Act::Outline(m) => {
                N::set_outline_mode(m);
                crate::app::picker::save_theme();
                self.forget_frames();
                self.dirty_dock();
            }
            Act::Shadow => {
                N::set_shadows(!N::shadows());
                crate::app::picker::save_theme();
                self.forget_frames();
                self.dirty_dock();
            }
            Act::FrostAccents => {
                N::set_frost_accents(!N::frost_accents());
                crate::app::picker::save_theme();
                self.forget_frames();
                self.dirty_dock();
            }
            Act::Frost(k) => {
                N::set_frost_accents(k >= 1);
                N::set_frost_contents(k >= 2);
                crate::app::picker::save_theme();
                self.forget_frames();
                self.dirty_dock();
            }
            Act::Fps(k) => {
                N::set_fps_cap(N::FPS_CHOICES.get(k as usize).copied().unwrap_or(0));
                crate::app::picker::save_theme();
            }
            Act::FrostContents => {
                N::set_frost_contents(!N::frost_contents());
                crate::app::picker::save_theme();
                self.forget_frames();
                self.dirty_dock();
            }
            Act::LockAfter(k) => {
                let m = super::idle::LOCK_CHOICES.get(k as usize).copied().unwrap_or(5);
                self.set_idle_prefs(super::idle::IdlePrefs { lock_min: m, ..self.idle_prefs });
            }
            Act::ScreensOff(k) => {
                let m = super::idle::OFF_CHOICES.get(k as usize).copied().unwrap_or(1);
                self.set_idle_prefs(super::idle::IdlePrefs { off_min: m, ..self.idle_prefs });
            }
            Act::Colours => {
                // The colour picker opens over the bar's menu spot.
                self.toggle_settings();
                self.open_bar_menu(here, 0.0, 0.0);
                return self.open_picker();
            }
            Act::Wallpapers => {
                self.toggle_settings();
                return self.toggle_carousel(here);
            }
        }
        self.dirty_settings();
    }

    pub(super) fn settings_key(&mut self, k: crate::launcher::Key) {
        use crate::launcher::Key;
        if matches!(&k, Key::Escape) || matches!(&k, Key::Text(t) if t.eq_ignore_ascii_case("q")) {
            self.toggle_settings();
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
        let m = if N::shadows() { SHADOW_ROOM } else { 0 };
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
        let (mut items, hits) = layout(&view, hover, fonts, settings_anim);
        // Opening: fades in, rising the last few px; closing: the reverse.
        let open = settings_anim.peek(KEY_OPEN).unwrap_or(1.0);
        if open < 1.0 {
            crate::ui::scene::map_colors(&mut items, |c| [c[0], c[1], c[2], (c[3] as f32 * open) as u8]);
            if let Some(Item::Panel { style, .. }) = items.first_mut() {
                style.bg = style.bg.map(|c| [c[0], c[1], c[2], (c[3] as f32 * open) as u8]);
            }
        }
        let rise = ((1.0 - open) * 10.0).round() as u32;
        crate::ui::scene::translate_items(&mut items, m, m + rise);
        let shift = |r: Rect| Rect::new(r.x + m, r.y + m, r.w, r.h);
        d.hits = hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target }).collect();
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
            crate::ui::scene::CpuRenderer::new(fonts).render(&items, &mut b.clipped(clip));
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

    fn fonts() -> FontSet {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
    }

    fn view(n: usize) -> View {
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
            bar_look: 0,
            idle: Default::default(),
        }
    }

    #[test]
    fn codes_round_trip() {
        for a in [Act::Tab(1), Act::Scale(3), Act::BarNp, Act::BarClock, Act::ClockMode(2), Act::Reserve, Act::DockOn, Act::DockEdge(3), Act::DockMode(2), Act::DockReserve, Act::BarLook(1), Act::Colours, Act::Wallpapers, Act::BarStyle(2), Act::Nav(1, 3)] {
            assert_eq!(Act::from_code(a.code()), Some(a));
        }
    }

    #[test]
    fn everything_fits_and_the_height_is_fixed() {
        let f = fonts();
        for n in 1..=4 {
            let h = height(&view(n));
            for page in 0..PAGES.len() as u8 {
                let v = View { page, ..view(n) };
                assert_eq!(height(&v), h, "{n} monitors: every page the same height");
                let (_, hits) = layout(&v, None, &f, &SetAnim::default());
                for hit in &hits {
                    let nav = matches!(hit.target, Target::Setting(24, ..));
                    let (l, r) = if nav { (SIDE_PAD, SIDE_W - SIDE_PAD) } else { (SIDE_W + PAD, W - PAD) };
                    assert!(hit.area.x >= l && hit.area.right() <= r, "page {page}: {:?} outside {l}..{r}", hit.area);
                    assert!(hit.area.bottom() <= h - PAD + 1, "page {page}: {:?} below {h}", hit.area);
                }
                let nav = hits.iter().filter(|h| matches!(h.target, Target::Setting(24, ..))).count();
                assert_eq!(nav, 3 * n + 2, "three pages per monitor, two shared");
            }
        }
    }

    /// `XIQ_PREVIEW=/tmp/s.ppm XIQ_SCALE=1.5 cargo test settings_preview -- --ignored`
    /// (also checks scaled drawing: the same layout, drawn larger).
    #[test]
    #[ignore]
    fn settings_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let sc = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
        let f = fonts();
        let v = view(2);
        let (items, _) = layout(&v, None, &f, &SetAnim::default());
        let (w, h) = (up(W, sc), up(height(&v), sc));
        let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
        fb.view().fill(0xFF_44_50_60);
        let mut b = fb.view().with_scale(sc);
        crate::ui::scene::CpuRenderer::new(&f).render(&items, &mut b.clipped(Rect::new(0, 0, W, height(&v))));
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
