//! The bar's popups: Wi-Fi and VPN, Bluetooth, sound, battery, and the machine
//! ([`Popup`]): geometry and display list (pure; `app` presents them and
//! performs the actions).
//!
//! There is one panel, which shows one of them at a time: it hangs under the
//! icon that opened it, unrolls like the other panels, and goes over to
//! another icon's as the pointer does. Unlike them its height follows its
//! content (the network, Bluetooth and audio lists vary).

use crate::app::Hit;
use crate::bar::nowplaying::{Geom, F};
use crate::bar::parts::Popup;
use crate::config as N;
use crate::model::Target;
use crate::services::nightlight::NightLight;
use crate::services::sys::battery::{More, State};
use crate::services::sys::{Net, Snapshot, Stats, NETS_SHOWN};
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};
use crate::widgets::{stats, W};

pub mod equalizer;

const PAD_V: u32 = 14;
const PAD_X: u32 = 16;
const GAP: u32 = 12;
const ROW: u32 = 24;
const LABEL_H: u32 = 18;
const TEXT: f32 = 13.0;
const SMALL: f32 = 11.0;
const BAR_X: u32 = 54;
const VALUE_W: u32 = 50;
const TOGGLE_W: u32 = 22;

/// Power profiles: (powerprofilesctl name, pill label).
pub const PROFILES: [(&str, &str); 3] = [("balanced", "bal"), ("performance", "perf"), ("power-saver", "save")];

/// Panel height for a content height (padding included).
pub fn panel_h(content_h: u32) -> u32 {
    content_h + 2 * PAD_V
}

/// As wide as a popup's body gets.
pub const BODY_W: i32 = 380;

/// Where on the screen a popup under an icon at `middle` starts: centred on
/// that, within `room` (a bar's end, or what else hangs there, ends it).
pub fn left_of(middle: i32, room: (i32, i32)) -> i32 {
    let w = BODY_W.min(room.1 - room.0);
    (middle - w / 2).clamp(room.0, (room.1 - w).max(room.0))
}

/// A popup that starts at `left`. `surf_h` is the surface height, at least the
/// panel's (`app` rounds it up so small content changes don't resize).
pub fn geom(left: i32, room: (i32, i32), surf_h: u32) -> Option<Geom> {
    geom_span(left, left + BODY_W.min(room.1 - room.0), surf_h)
}

/// The panel with its body from screen x `left` to `right`.
pub fn geom_span(left: i32, right: i32, surf_h: u32) -> Option<Geom> {
    let body_w = right - left;
    if body_w < 200 {
        return None;
    }
    Some(Geom { margin_left: left - F as i32, top: 0, past: 0, w: body_w as u32 + 2 * F, h: surf_h, body_w: body_w as u32 })
}

/// Everything the panel shows.
pub struct View<'a> {
    pub popup: Popup,
    pub vol: f32,
    pub muted: bool,
    pub stats: &'a Stats,
    /// The battery at a closer look, while its popup shows.
    pub battery: Option<More>,
    /// The battery has a popup of its own: the machine's leaves it out.
    pub battery_apart: bool,
    pub snap: &'a Snapshot,
    pub night: &'a NightLight,
    pub hover: Option<Target>,
    /// Tray icons (running apps), left to right.
    pub tray: &'a [TrayIcon],
    /// Which few of the networks are shown ([`pages`]).
    pub page: usize,
    /// The network among them whose password is asked for.
    pub asking: Option<Asking<'a>>,
    /// New Bluetooth devices, while they are searched for.
    pub adding: Option<Adding<'a>>,
    /// The power icon that was clicked once, and is to be again.
    pub sure: Option<u8>,
    /// The equalizer of the output, if there is one.
    pub eq: Option<equalizer::Shown<'a>>,
}

/// A network's password as it is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asking<'a> {
    pub ssid: &'a str,
    /// Its row among those shown, which it keeps.
    pub row: usize,
    /// How many characters are typed.
    pub typed: usize,
    /// What the field says while nothing is.
    pub says: &'a str,
    /// What is wrong with what is typed, if it cannot be the password.
    pub wrong: Option<&'a str>,
    /// It takes keys.
    pub open: bool,
}

/// The Bluetooth devices that are found, and the one of them that is paired.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adding<'a> {
    /// Which few of them are shown ([`pages`]).
    pub page: usize,
    pub pairing: Option<Pairing<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pairing<'a> {
    pub mac: &'a str,
    pub name: &'a str,
    /// Its row among those shown, which it keeps.
    pub row: usize,
    pub field: Field<'a>,
}

/// What is below the device that is being paired.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field<'a> {
    Says(&'a str),
    /// A code that the device is to show too.
    Compare(&'a str),
    /// A code to be typed on the device, and how much of it is.
    Type { code: &'a str, typed: usize },
    /// A code that is typed here; what the field says while it is empty, and
    /// whether it can be all of it.
    Enter { typed: &'a str, says: &'a str, ready: bool },
}

/// How many times [`NETS_SHOWN`] networks, or devices, there are.
pub fn pages(count: usize) -> usize {
    count.div_ceil(NETS_SHOWN).max(1)
}

/// The first of `count` on a page. The last page is as full as the others: a
/// lower panel would have what turns the pages move from under the pointer.
pub fn first(count: usize, page: usize) -> usize {
    (page * NETS_SHOWN).min(count.saturating_sub(NETS_SHOWN))
}

/// A tray item as the panel shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct TrayIcon {
    /// `services::tray::ICON`² pixels (None: a dot).
    pub px: Option<std::sync::Arc<Vec<u32>>>,
    pub title: String,
}

const TRAY_GAP: u32 = 10;
/// From one power icon to the next, and the room each has.
const POWER_STEP: u32 = 30;
const POWER_W: u32 = 26;
pub const POWER_H: u32 = 26;
/// So many tray icons fit beside the power icons and what those say; more have
/// a row of their own. (Not by the width: see `sys_panel_h`.)
const TRAY_BESIDE: usize = 2;

/// The laid-out panel: items, pointer targets, content height.
pub struct Layout {
    pub items: Vec<Item>,
    pub hits: Vec<Hit>,
    pub content_h: u32,
}

struct B<'a> {
    out: Vec<Item>,
    hits: Vec<Hit>,
    x: u32,
    w: u32,
    y: u32,
    first: bool,
    fonts: &'a FontSet,
    hover: Option<Target>,
}

impl B<'_> {
    /// Start a child of the column (spacing between children).
    fn next(&mut self, h: u32) -> u32 {
        if !self.first {
            self.y += GAP;
        }
        self.first = false;
        let y = self.y;
        self.y += h;
        y
    }

    /// Where the next child will start (for section areas).
    fn mark(&self) -> u32 {
        if self.first { self.y } else { self.y + GAP }
    }

    fn text(&mut self, r: Rect, s: &str, color: [u8; 4], size: f32, family: Family, tracking: f32, halign: HAlign) {
        let s = self.fonts.elide(family, s, size, r.w);
        self.out.push(Item::Text { rect: r, text: s, color, size, family, tracking, halign, valign: Align::Center, clip: false, tag: None });
    }

    fn label(&mut self, x: u32, y: u32, h: u32, s: &str) {
        self.text(Rect::new(x, y, 200, h), &s.to_uppercase(), N::dim(), TEXT, Family::Sans, 1.5, HAlign::Left);
    }

    /// A slider: its track and what of it is filled, with a knob on its end.
    fn slider(&mut self, track: Rect, frac: f32, (track_c, fill_c): ([u8; 4], [u8; 4]), row: u32, target: Target) {
        self.rect(track, track_c, 3.0);
        let fill = (track.w as f32 * frac.clamp(0.0, 1.0)).round() as u32;
        self.rect(Rect::new(track.x, track.y, fill.max(1), 6), fill_c, 3.0);
        self.rect(Rect::new((track.x + fill).saturating_sub(6), track.y - 3, 12, 12), fill_c, 6.0);
        self.hit(Rect::new(track.x.saturating_sub(6), row, track.w + 12, ROW), track, target);
    }

    fn rect(&mut self, r: Rect, color: [u8; 4], radius: f32) {
        self.out.push(Item::Panel { rect: r, style: Style::default().bg(color).radius(radius), tag: None });
    }

    fn hit(&mut self, area: Rect, track: Rect, target: Target) {
        self.hits.push(Hit { area, track, target });
    }

    fn separator(&mut self) {
        let y = self.next(1);
        let (x, w) = (self.x, self.w);
        self.rect(Rect::new(x, y, w, 1), N::hover_tint(), 0.0);
    }

    /// A stat row: LABEL ▬▬▬▬▬▬ value.
    fn stat(&mut self, label: &str, frac: f32, value: &str, (fill_c, value_c): ([u8; 4], [u8; 4])) {
        let y = self.next(ROW);
        let (x, w) = (self.x, self.w);
        self.label(x, y, ROW, label);
        let tw = w.saturating_sub(BAR_X + 8 + VALUE_W);
        self.rect(Rect::new(x + BAR_X, y + 9, tw, 6), N::track(), 3.0);
        let fill = (tw as f32 * frac.clamp(0.0, 1.0)).round() as u32;
        if fill > 0 {
            self.rect(Rect::new(x + BAR_X, y + 9, fill, 6), fill_c, 3.0);
        }
        self.text(Rect::new(x + w - VALUE_W, y, VALUE_W, ROW), value, value_c, TEXT, Family::Mono, 0.0, HAlign::Right);
    }

    /// LABEL .......... what there is to tell of it.
    fn told(&mut self, label: &str, value: &str) {
        let y = self.next(LABEL_H);
        let (x, w) = (self.x, self.w);
        self.label(x, y, LABEL_H, label);
        self.text(Rect::new(x + w / 2, y, w - w / 2, LABEL_H), value, N::fg(), TEXT, Family::Mono, 0.0, HAlign::Right);
    }

    /// The 22×6 on/off pill (the active-workspace pill's shape).
    fn toggle(&mut self, x: u32, y: u32, h: u32, on: bool, target: Target) {
        let hov = self.hover == Some(target);
        let c = match (on, hov) {
            (true, _) => N::accent(),
            (false, true) => N::dot(),
            (false, false) => N::track(),
        };
        let pill = Rect::new(x, y + (h - 6) / 2, TOGGLE_W, 6);
        self.rect(pill, c, 3.0);
        self.hit(Rect::new(x.saturating_sub(4), y, TOGGLE_W + 8, h), pill, target);
    }

    /// LABEL (toggle) value — a section header.
    fn header(&mut self, label: &str, toggle: Option<(bool, Target)>, value: &str) {
        let y = self.next(ROW);
        let x = self.x;
        self.label(x, y, ROW, label);
        let mut vx = x + self.fonts.measure(Family::Sans, &label.to_uppercase(), TEXT, 1.5) + 10;
        if let Some((on, t)) = toggle {
            self.toggle(vx, y, ROW, on, t);
            vx += TOGGLE_W + 10;
        }
        if !value.is_empty() {
            self.text(Rect::new(vx, y, 160, ROW), value, N::fg(), TEXT, Family::Mono, 0.0, HAlign::Left);
        }
    }

    /// A selectable list row: ● name ............ value.
    fn item(&mut self, name: &str, value: &str, active: bool, target: Target) {
        let y = self.next(ROW);
        let (x, w) = (self.x, self.w);
        let r = Rect::new(x, y, w, ROW);
        if self.hover == Some(target) {
            self.rect(r, N::hover_tint(), 6.0);
        } else if active {
            self.rect(r, N::sel_tint(), 6.0);
        }
        self.rect(Rect::new(x + 8, y + (ROW - 5) / 2, 5, 5), if active { N::accent() } else { N::dot() }, 2.5);
        let vw = if value.is_empty() { 0 } else { 70 };
        let nc = if active { N::fg() } else { N::dim() };
        self.text(Rect::new(x + 22, y, w.saturating_sub(22 + 8 + vw), ROW), name, nc, TEXT, Family::Sans, 0.0, HAlign::Left);
        if vw > 0 {
            self.text(Rect::new(x + w - 8 - vw, y, vw, ROW), value, N::dim(), TEXT, Family::Mono, 0.0, HAlign::Right);
        }
        self.hit(r, r, target);
    }

    /// The field a network's password is typed into: a dot for each
    /// character, and what connects once there are enough.
    fn password(&mut self, a: &Asking) {
        const DOT: u32 = 6;
        const STEP: u32 = 10;
        const DONE_W: u32 = 64;
        let inner = self.field();
        let y = inner.y;
        let mut end = inner.x;
        if a.typed == 0 {
            let c = N::dim_on(&[N::track()]);
            self.text(inner, a.says, c, TEXT, Family::Sans, 0.0, HAlign::Left);
        } else {
            // (Of a long one the dots that fit.)
            let room = (inner.w - DONE_W) / STEP;
            for i in 0..(a.typed as u32).min(room) {
                self.rect(Rect::new(inner.x + i * STEP, y + (ROW - DOT) / 2, DOT, DOT), N::fg_on(&[N::track()]), DOT as f32 / 2.0);
                end = inner.x + (i + 1) * STEP;
            }
        }
        if a.open {
            self.caret(end, y, a.typed == 0);
        }
        if let Some(wrong) = a.wrong.filter(|_| a.typed > 0) {
            let done = Rect::new(self.x + self.w - DONE_W, y, DONE_W, ROW);
            self.text(done, wrong, N::dim_on(&[N::track()]), SMALL, Family::Sans, 0.0, HAlign::Center);
        } else if a.typed > 0 {
            self.button(0, DONE_W, y, "connect", true, Target::SysNetJoin);
        }
    }

    /// The box below a network or a device in which something is asked; where
    /// its text goes.
    fn field(&mut self) -> Rect {
        let y = self.next(ROW);
        let (x, w) = (self.x, self.w);
        self.rect(Rect::new(x, y, w, ROW), N::track(), 6.0);
        Rect::new(x + 22, y, w - 22 - 8, ROW)
    }

    /// Where typing goes on: behind what ends at `end`, before the text of an
    /// empty field.
    fn caret(&mut self, end: u32, y: u32, empty: bool) {
        self.rect(Rect::new(if empty { end.saturating_sub(4) } else { end }, y + 5, 2, ROW - 10), N::accent(), 0.0);
    }

    /// A button in a field, `right` from its end.
    fn button(&mut self, right: u32, w: u32, y: u32, label: &str, main: bool, target: Target) {
        let r = Rect::new(self.x + self.w - right - w, y, w, ROW);
        let (bg, fg) = match (self.hover == Some(target), main) {
            (true, _) => (N::hover_tint(), N::fg()),
            (false, true) => (N::accent(), N::on_accent()),
            (false, false) => (N::sel_tint(), N::fg()),
        };
        self.rect(r, bg, 6.0);
        self.text(r, label, fg, 12.0, Family::Sans, 0.0, HAlign::Center);
        self.hit(r, r, target);
    }

    /// `text` in the field from `r` on; where it ends.
    fn code(&mut self, r: Rect, text: &str, color: [u8; 4]) -> u32 {
        self.text(r, text, color, TEXT, Family::Mono, 0.0, HAlign::Left);
        r.x + self.fonts.measure(Family::Mono, text, TEXT, 0.0)
    }

    /// The field of a device that is being paired.
    fn pairing(&mut self, field: &Field) {
        const YES_W: u32 = 44;
        const PAIR_W: u32 = 52;
        let r = self.field();
        let after = |x: u32, right: u32| Rect::new(x + 10, r.y, (r.x + r.w).saturating_sub(x + 10 + right), ROW);
        let (fg, dim) = (N::fg_on(&[N::track()]), N::dim_on(&[N::track()]));
        match *field {
            Field::Says(says) => self.text(r, says, dim, TEXT, Family::Sans, 0.0, HAlign::Left),
            Field::Compare(code) => {
                let end = self.code(r, code, fg);
                self.text(after(end, 2 * YES_W), "the same there?", dim, TEXT, Family::Sans, 0.0, HAlign::Left);
                self.button(YES_W + 4, YES_W, r.y, "no", false, Target::SysBtNo);
                self.button(0, YES_W, r.y, "yes", true, Target::SysBtYes);
            }
            Field::Type { code, typed } => {
                // (What is typed already steps back for what is left.)
                let typed = code.char_indices().nth(typed).map_or(code.len(), |(i, _)| i);
                let left = self.code(r, &code[..typed], dim);
                let end = self.code(Rect::new(left, r.y, r.w, ROW), &code[typed..], fg);
                self.text(after(end, 0), "type it there, then Enter", dim, TEXT, Family::Sans, 0.0, HAlign::Left);
            }
            Field::Enter { typed: "", says, .. } => {
                self.text(r, says, dim, TEXT, Family::Sans, 0.0, HAlign::Left);
                self.caret(r.x, r.y, true);
            }
            Field::Enter { typed, ready, .. } => {
                let end = self.code(r, typed, fg);
                self.caret(end + 1, r.y, false);
                if ready {
                    self.button(0, PAIR_W, r.y, "pair", true, Target::SysBtYes);
                }
            }
        }
    }

    /// The search for new Bluetooth devices: what begins it, or what is found,
    /// as the networks are shown. It is as high whatever is found: else the
    /// panel could shrink from under the pointer, and close.
    fn new_devices(&mut self, snap: &Snapshot, adding: Option<&Adding>) {
        let Some(a) = adding else { return self.item("add a device", "", false, Target::SysBtSearch) };
        self.item("new devices", if snap.searching { "searching" } else { "" }, true, Target::SysBtSearch);
        let (found, pages) = (&snap.found, pages(snap.found.len()));
        let page = a.page.min(pages - 1);
        let shown = found.iter().enumerate().skip(first(found.len(), page)).take(NETS_SHOWN);
        let mut rows = 0;
        let mut row = |b: &mut Self, (i, name): (usize, &str)| {
            b.item(name, "", false, Target::SysBtFound(i as u8));
            rows += 1;
        };
        if let Some(p) = &a.pairing {
            let others: Vec<_> = shown.filter(|(_, f)| f.mac != p.mac).map(|(i, f)| (i, f.name.as_str())).take(NETS_SHOWN - 1).collect();
            let (above, below) = others.split_at(p.row.min(others.len()));
            above.iter().for_each(|o| row(self, *o));
            self.item(p.name, "", false, Target::SysBtBack);
            self.pairing(&p.field);
            below.iter().for_each(|o| row(self, *o));
            rows += 2;
        } else if found.is_empty() {
            let y = self.next(ROW);
            self.text(Rect::new(self.x + 22, y, self.w - 22, ROW), "put it in pairing mode", N::dim(), TEXT, Family::Sans, 0.0, HAlign::Left);
            rows += 1;
        } else {
            shown.for_each(|(i, f)| row(self, (i, &f.name)));
            if pages > 1 {
                self.item("other devices", &format!("{}/{pages}", page + 1), false, Target::SysBtMore);
                rows += 1;
            }
        }
        for _ in rows..=NETS_SHOWN {
            self.next(ROW);
        }
    }

    /// The few networks of that page and the way to the others, or among them
    /// the one whose password is asked for, with its field below. Neither
    /// changes how high the panel is where there are more than a few.
    fn networks(&mut self, nets: &[Net], page: usize, asking: Option<&Asking>) {
        let pages = pages(nets.len());
        let page = page.min(pages - 1);
        let shown = nets.iter().enumerate().skip(first(nets.len(), page)).take(NETS_SHOWN);
        let Some(a) = asking else {
            shown.for_each(|(i, n)| self.network(i, n));
            if pages > 1 {
                self.item("other networks", &format!("{}/{pages}", page + 1), false, Target::SysMoreNets);
            }
            return;
        };
        let others: Vec<_> = shown.filter(|(_, n)| n.ssid != a.ssid).take(NETS_SHOWN - 1).collect();
        let (above, below) = others.split_at(a.row.min(others.len()));
        above.iter().for_each(|(i, n)| self.network(*i, n));
        let signal = nets.iter().find(|n| n.ssid == a.ssid).map(|n| format!("{}%", n.signal));
        self.item(a.ssid, &signal.unwrap_or_default(), false, Target::SysNetBack);
        self.password(a);
        below.iter().for_each(|(i, n)| self.network(*i, n));
    }

    fn network(&mut self, i: usize, n: &Net) {
        self.item(&n.ssid, &format!("{}%", n.signal), n.connected, Target::SysNet(i as u8));
    }
}

fn pct(f: f32) -> String {
    format!("{}%", (f * 100.0).round() as u32)
}

/// Lay out the popup for a body `body_w` wide (content starts at `PAD_V`).
pub fn layout(body_w: u32, v: &View, fonts: &FontSet) -> Layout {
    let mut b = B { out: Vec::new(), hits: Vec::new(), x: F + PAD_X, w: body_w - 2 * PAD_X, y: PAD_V, first: true, fonts, hover: v.hover };
    // Section backgrounds detach into desktop widgets (targets added last,
    // so the controls inside win).
    let mut sections: Vec<(W, u32, u32)> = Vec::new();
    match v.popup {
        Popup::Net => network(&mut b, v, &mut sections),
        Popup::Bluetooth => bluetooth(&mut b, v, &mut sections),
        Popup::Sound => sound(&mut b, v, &mut sections),
        Popup::Battery => {
            battery(&mut b, v);
            profile(&mut b, v, &mut sections);
        }
        Popup::System => {
            machine(&mut b, v, &mut sections);
            b.separator();
            night(&mut b, v, &mut sections);
            if !v.battery_apart {
                profile(&mut b, v, &mut sections);
            }
            power_and_tray(&mut b, v);
        }
    }
    for (w, y0, y1) in sections.into_iter().filter(|(_, y0, y1)| y1 > y0) {
        let area = Rect::new(F, y0.saturating_sub(GAP / 2), body_w, y1 - y0 + GAP);
        b.hits.push(Hit { area, track: area, target: Target::SysSection(w) });
    }
    let content_h = b.y - PAD_V;
    Layout { items: b.out, hits: b.hits, content_h }
}

/// Minutes as they are said: not to the minute where it is hours.
fn lasting(minutes: u32) -> String {
    match minutes {
        0..60 => format!("{} min", minutes.max(1)),
        _ => {
            let m = (minutes + 2) / 5 * 5;
            if m.is_multiple_of(60) { format!("{} h", m / 60) } else { format!("{} h {} min", m / 60, m % 60) }
        }
    }
}

/// The battery: its charge, for how long, and how it is.
fn battery(b: &mut B, v: &View) {
    let Some((charge, charging)) = v.stats.battery else { return };
    b.stat("bat", charge, &format!("{}{}", if charging { "+" } else { "" }, pct(charge)), (N::level(), N::fg()));
    let Some(more) = v.battery else { return };
    let time = more.minutes.map(lasting);
    match (more.state, time) {
        (State::Charging, Some(t)) => b.told("full in", &t),
        (State::Charging, None) => b.told("status", "charging"),
        (State::Discharging, Some(t)) => b.told("time left", &t),
        (State::Discharging, None) => b.told("status", "on battery"),
        (State::Full, _) => b.told("status", "full, on power"),
        (State::Resting, _) => b.told("status", "on power, not charging"),
    }
    if more.watts >= 0.05 {
        b.told(if more.state == State::Charging { "charges with" } else { "uses" }, &format!("{:.1} W", more.watts));
    }
    if let Some(health) = more.health {
        b.told("health", &pct(health));
    }
    if let Some(cycles) = more.cycles {
        b.told("cycles", &cycles.to_string());
    }
}

/// The machine: its load, and fedup (when `fedup serve` runs).
fn machine(b: &mut B, v: &View, sections: &mut Vec<(W, u32, u32)>) {
    let (s, snap) = (v.stats, v.snap);
    // Stats.
    let y0 = b.mark();
    if let Some((bat, charging)) = s.battery.filter(|_| !v.battery_apart) {
        b.stat("bat", bat, &format!("{}{}", if charging { "+" } else { "" }, pct(bat)), (stats::color("bat"), N::fg()));
    }
    for (name, share) in [("cpu", s.cpu), ("ram", s.ram), ("disk", s.disk)] {
        b.stat(name, share, &pct(share), (stats::color(name), N::fg()));
    }
    sections.push((W::Stats, y0, b.y));

    // fedup (only while `fedup serve` answers).
    if let Some(f) = &snap.fedup {
        b.separator();
        let y = b.next(LABEL_H);
        let (x, w) = (b.x, b.w);
        b.label(x, y, LABEL_H, "fedup");
        if f.orphaned > 0 {
            let t = format!("{} orphaned", f.orphaned);
            let tw = b.fonts.measure(Family::Mono, &t, SMALL, 0.0) + 14;
            b.rect(Rect::new(x + w - tw, y, tw, LABEL_H), N::track(), 9.0);
            b.text(Rect::new(x + w - tw, y, tw, LABEL_H), &t, N::fg_on(&[N::track()]), SMALL, Family::Mono, 0.0, HAlign::Center);
        }
        let synced = f.managed == f.desired;
        let frac = if f.desired > 0 { f.managed as f32 / f.desired as f32 } else { 0.0 };
        b.stat("pkgs", frac, &format!("{}/{}", f.managed, f.desired), (N::level(), if synced { N::fg() } else { N::dim() }));
        // Updates pill: filled + clickable when pending, calm when synced.
        let y = b.next(ROW);
        let t = if f.updates > 0 {
            format!("\u{21bb}  {} update{}", f.updates, if f.updates == 1 { "" } else { "s" })
        } else {
            "\u{2713}  up to date".to_string()
        };
        let pw = b.fonts.measure(Family::Sans, &t, 12.0, 0.0) + 24;
        let pill = Rect::new(x, y, pw, ROW);
        let hov = b.hover == Some(Target::SysUpdates);
        let (bg, fg) = if f.updates > 0 { (N::mark(), N::on_mark()) } else if hov { (N::hover_tint(), N::dim()) } else { (N::track(), N::dim_on(&[N::track()])) };
        b.rect(pill, bg, 12.0);
        b.text(pill, &t, fg, 12.0, Family::Sans, 0.0, HAlign::Center);
        b.hit(pill, pill, Target::SysUpdates);
        for (name, n) in &f.managers {
            let y = b.next(ROW);
            b.rect(Rect::new(x + 8, y + (ROW - 5) / 2, 5, 5), N::level(), 2.5);
            b.text(Rect::new(x + 22, y, w.saturating_sub(22 + 56), ROW), name, N::fg(), TEXT, Family::Sans, 0.0, HAlign::Left);
            b.text(Rect::new(x + w - 56, y, 48, ROW), &n.to_string(), N::fg(), TEXT, Family::Mono, 0.0, HAlign::Right);
        }
    }
}

/// Wi-Fi: wired / network name / wifi / off, then the networks, then VPN.
fn network(b: &mut B, v: &View, sections: &mut Vec<(W, u32, u32)>) {
    let (s, snap) = (v.stats, v.snap);
    let y0 = b.mark();
    let wired = s.route.starts_with("en") || s.route.starts_with("eth");
    let net_name = snap.nets.iter().find(|n| n.connected).map(|n| n.ssid.clone());
    let status = if wired {
        "wired".to_string()
    } else if let Some(n) = net_name {
        n
    } else if !s.route.is_empty() {
        "wifi".to_string()
    } else {
        "off".to_string()
    };
    b.header("wifi", Some((snap.wifi_on, Target::SysWifi)), &status);
    if snap.wifi_on {
        b.networks(&snap.nets, v.page, v.asking.as_ref());
    }

    // VPN (only when NetworkManager has VPN/WireGuard connections).
    if !snap.vpns.is_empty() {
        let active = snap.vpns.iter().find(|v| v.active).map_or("off", |v| v.name.as_str()).to_string();
        b.header("vpn", None, &active);
        for (i, vp) in snap.vpns.iter().enumerate() {
            b.item(&vp.name, if vp.active { "connected" } else { "" }, vp.active, Target::SysVpn(i as u8));
        }
    }

    sections.push((W::Net, y0, b.y));
}

fn bluetooth(b: &mut B, v: &View, sections: &mut Vec<(W, u32, u32)>) {
    let snap = v.snap;
    let y0 = b.mark();
    if let Some(on) = snap.bt_on {
        b.header("bt", Some((on, Target::SysBt)), "");
        if on {
            for (i, d) in snap.bt.iter().enumerate() {
                let bat = d.battery.map(|p| format!("{p}%")).unwrap_or_default();
                b.item(&d.name, &bat, d.connected, Target::SysBtDev(i as u8));
            }
            b.new_devices(snap, v.adding.as_ref());
        }
        sections.push((W::Bt, y0, b.y));
    } else {
        b.header("bt", None, "no adapter");
    }
}

/// How loud it is, and what is heard and spoken through.
fn sound(b: &mut B, v: &View, sections: &mut Vec<(W, u32, u32)>) {
    let snap = v.snap;
    // The level: a press on it sets it, the speaker mutes.
    let y0 = b.mark();
    let y = b.next(ROW);
    let (x, w) = (b.x, b.w);
    let icon = if v.muted { Icon::SpeakerMuted } else { Icon::Speaker };
    let hov = b.hover == Some(Target::SysMute);
    let mute = Rect::new(x, y, 32, ROW);
    if hov {
        b.rect(mute, N::hover_tint(), 6.0);
    }
    b.out.push(Item::Icon { rect: Rect::new(x + 8, y + (ROW - 16) / 2, 16, 16), icon, color: if v.muted { N::dim() } else { N::fg() } });
    b.hit(mute, mute, Target::SysMute);
    let sx = x + 32 + 14;
    let track = Rect::new(sx, y + 9, (x + w).saturating_sub(sx + 8 + VALUE_W), 6);
    b.slider(track, v.vol, (N::track(), if v.muted { N::solid(N::dim()) } else { N::level() }), y, Target::SysVolume);
    let says = if v.muted { "muted".to_string() } else { pct(v.vol) };
    b.text(Rect::new(x + w - VALUE_W, y, VALUE_W, ROW), &says, if v.muted { N::dim() } else { N::fg() }, TEXT, Family::Mono, 0.0, HAlign::Right);
    // A curve that is being changed has the place of all else.
    if let Some((eq, edit)) = v.eq.as_ref().and_then(|eq| Some((eq, eq.edit.as_ref()?))) {
        return b.editor(eq, edit);
    }
    if !snap.sinks.is_empty() {
        let y = b.next(LABEL_H);
        let x = b.x;
        b.label(x, y, LABEL_H, "output");
        for (i, d) in snap.sinks.iter().enumerate() {
            b.item(&d.label, "", d.name == snap.sink, Target::SysSink(i as u8));
        }
    }
    if !snap.sources.is_empty() {
        let y = b.next(LABEL_H);
        let x = b.x;
        b.label(x, y, LABEL_H, "input");
        for (i, d) in snap.sources.iter().enumerate() {
            b.item(&d.label, "", d.name == snap.source, Target::SysSource(i as u8));
        }
    }
    sections.push((W::Audio, y0, b.y));
    if let Some(eq) = &v.eq {
        b.separator();
        b.equalizer(eq);
    }
}

fn night(b: &mut B, v: &View, sections: &mut Vec<(W, u32, u32)>) {
    // Night light: NIGHT (toggle) ▬▬▬●▬▬ 4500K.
    let y0 = b.mark();
    {
        let y = b.next(ROW);
        let (x, w) = (b.x, b.w);
        let n = v.night;
        b.label(x, y, ROW, "night");
        b.toggle(x + BAR_X, y, ROW, n.enabled, Target::SysNight);
        let sx = x + BAR_X + TOGGLE_W + 12;
        let sw = (x + w).saturating_sub(sx + 8 + VALUE_W);
        let frac = (n.temp - N::NIGHT_MIN) as f32 / (N::NIGHT_MAX - N::NIGHT_MIN) as f32;
        let (track_c, fill_c) = if n.enabled { (N::track(), N::mark()) } else { (N::sel_tint(), N::solid(N::dim())) };
        b.slider(Rect::new(sx, y + 9, sw, 6), frac, (track_c, fill_c), y, Target::SysNightSlider);
        let vc = if n.enabled { N::fg() } else { N::dim() };
        b.text(Rect::new(x + w - VALUE_W, y, VALUE_W, ROW), &format!("{}K", n.temp), vc, TEXT, Family::Mono, 0.0, HAlign::Right);
    }

    sections.push((W::Night, y0, b.y));
}

/// Power profile pills.
fn profile(b: &mut B, v: &View, sections: &mut Vec<(W, u32, u32)>) {
    let profile = v.snap.profile.as_str();
    if profile.is_empty() {
        return;
    }
    b.separator();
    let y0 = b.mark();
    let y = b.next(26);
    sections.push((W::Power, y0, y0 + 26));
    let mut px = b.x;
    for (i, (id, label)) in PROFILES.iter().enumerate() {
        let sel = profile == *id;
        let t = label.to_uppercase();
        let pw = b.fonts.measure(Family::Sans, &t, TEXT, 1.2) + 18;
        let pill = Rect::new(px, y + 1, pw, ROW);
        let hov = b.hover == Some(Target::SysProfile(i as u8));
        let bg = if sel { N::accent() } else if hov { N::hover_tint() } else { N::track() };
        b.rect(pill, bg, 12.0);
        b.text(pill, &t, if sel { N::on_accent() } else { N::fg_on(&[bg]) }, TEXT, Family::Sans, 1.2, HAlign::Center);
        b.hit(pill, pill, Target::SysProfile(i as u8));
        px += pw + 4;
    }
}

/// Lock, log out, restart and shut down, from the left of `room` on, and after
/// them the name of the one under the pointer or what a second click on it does
/// (`sure`). The launcher has them too.
pub fn power_icons(room: Rect, hover: Option<Target>, sure: Option<u8>, fonts: &FontSet) -> (Vec<Item>, Vec<Hit>) {
    let (mut out, mut hits) = (Vec::new(), Vec::new());
    let names = room.x + POWER_STEP * N::POWER_ICONS.len() as u32;
    for (k, i) in N::POWER_ICONS.into_iter().enumerate() {
        let action = &N::POWER[i as usize];
        let target = Target::SysPower(i);
        // The icon itself begins where the labels do.
        let r = Rect::new(room.x + k as u32 * POWER_STEP - (POWER_W - 16) / 2, room.y, POWER_W, POWER_H);
        let (hov, sure) = (hover == Some(target), sure == Some(i));
        if hov || sure {
            out.push(Item::Panel { rect: r, style: Style::default().bg(if sure { N::accent() } else { N::hover_tint() }).radius(8.0), tag: None });
            let says = if sure { format!("{}? click again", action.name) } else { action.name.to_string() };
            let rect = Rect::new(names, room.y, room.right().saturating_sub(names), POWER_H);
            let text = fonts.elide(Family::Sans, &says, 12.0, rect.w);
            out.push(Item::Text { rect, text, color: if sure { N::fg() } else { N::dim() }, size: 12.0, family: Family::Sans, tracking: 0.0, halign: HAlign::Left, valign: Align::Center, clip: false, tag: None });
        }
        let color = if sure { N::on_accent() } else if hov { N::fg() } else { N::dim() };
        out.push(Item::Icon { rect: Rect::new(r.x + (POWER_W - 16) / 2, room.y + 5, 16, 16), icon: action.icon, color });
        hits.push(Hit { area: r, track: r, target });
    }
    (out, hits)
}

/// Those (left), and the tray (right).
fn power_and_tray(b: &mut B, v: &View) {
    b.separator();
    let ic = crate::services::tray::ICON;
    let beside = v.tray.len() <= TRAY_BESIDE;
    let tray_w = (ic + TRAY_GAP) * v.tray.len() as u32;
    let (x, w) = (b.x, b.w);
    let y = b.next(26);
    let names = x + POWER_STEP * N::POWER_ICONS.len() as u32;
    let room = Rect::new(x, y, w.saturating_sub(if beside { tray_w } else { 0 }), POWER_H);
    let (items, hits) = power_icons(room, b.hover, v.sure, b.fonts);
    b.out.extend(items);
    b.hits.extend(hits);
    let y = if beside { y } else { b.next(26) };
    let mut tx = x + w;
    for (i, t) in v.tray.iter().enumerate().rev() {
        tx -= ic;
        let r = Rect::new(tx, y + (26 - ic) / 2, ic, ic);
        let target = Target::Tray(i as u8);
        if b.hover == Some(target) {
            b.rect(Rect::new(r.x - 4, r.y - 4, ic + 8, ic + 8), N::hover_tint(), 8.0);
            let left = if beside { names } else { x };
            let room = (x + w).saturating_sub(left + tray_w + 4);
            b.text(Rect::new(left, y, room, 26), &t.title, N::dim(), 12.0, Family::Sans, 0.0, HAlign::Right);
        }
        match &t.px {
            Some(px) => b.out.push(Item::Image { rect: r, radius: 0.0, px: px.clone() }),
            None => b.rect(Rect::new(r.x + ic / 2 - 3, r.y + ic / 2 - 3, 6, 6), N::accent(), 3.0),
        }
        b.hit(Rect::new(r.x - 4, y, ic + 8, 26), r, target);
        tx -= TRAY_GAP;
    }
}

/// The full display list at unroll `ext_h`: the droplet shape plus content.
pub fn items(g: &Geom, lay: &Layout, ext_h: u32) -> Vec<Item> {
    if ext_h == 0 {
        return Vec::new();
    }
    let mut v = vec![Item::Droplet {
        x: F as f32,
        y: 0.0,
        w: g.body_w as f32,
        ext: ext_h as f32,
        fillet: F as f32,
        radius: 18.0,
        color: N::bar_bg(),
    }];
    v.extend(lay.items.iter().cloned());
    v
}

/// Night-light temperature for a pointer x over the slider track.
pub fn slider_temp(track: Rect, x: f64) -> u32 {
    let f = crate::app::slider_frac(track, x);
    N::NIGHT_MIN + (f * (N::NIGHT_MAX - N::NIGHT_MIN) as f32).round() as u32
}

#[cfg(test)]
#[path = "syspanel_tests.rs"]
mod tests;
