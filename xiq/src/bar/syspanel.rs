//! The system panel (Notch.qml `sysPanel` + SysContent.qml): geometry and
//! display list (pure; `app` presents it and performs the actions).
//!
//! It hangs under the bar right of the clock bump, from `2·filletR` past the
//! bump to just inside the bar's right end, and unrolls like the other
//! panels. Unlike them its height follows its content (the network,
//! Bluetooth and audio lists vary). Sections, top to bottom: stats, fedup
//! (when `fedup serve` runs), wifi, vpn (when any), bluetooth, audio output
//! and input, night light, power profile.

use crate::app::Hit;
use crate::bar::nowplaying::{Geom, F};
use crate::config as N;
use crate::model::Target;
use crate::services::nightlight::NightLight;
use crate::services::sys::{Net, Snapshot, Stats, NETS_SHOWN};
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::scene::{Align, HAlign, Item, Style};
use crate::widgets::W;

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

/// Placement for a screen. `surf_h` is the surface height — at least the
/// panel's (`app` rounds it up so small content changes don't resize).
pub fn geom(screen_w: u32, bar_w: u32, bump_w: u32, surf_h: u32) -> Option<Geom> {
    let left = screen_w as i32 / 2 + bump_w as i32 / 2 + 2 * N::FILLET as i32;
    let right = screen_w as i32 / 2 + bar_w as i32 / 2 - N::PAD_H as i32 - 10;
    geom_span(left, right, surf_h)
}

/// The panel with its body from screen x `left` to `right`.
pub fn geom_span(left: i32, right: i32, surf_h: u32) -> Option<Geom> {
    let body_w = right - left;
    if body_w < 200 {
        return None;
    }
    Some(Geom { margin_left: left - F as i32, w: body_w as u32 + 2 * F, h: surf_h, body_w: body_w as u32 })
}

/// Everything the panel shows.
pub struct View<'a> {
    pub stats: &'a Stats,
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
    fn stat(&mut self, label: &str, frac: f32, value: &str, value_c: [u8; 4]) {
        let y = self.next(ROW);
        let (x, w) = (self.x, self.w);
        self.label(x, y, ROW, label);
        let tw = w.saturating_sub(BAR_X + 8 + VALUE_W);
        self.rect(Rect::new(x + BAR_X, y + 9, tw, 6), N::track(), 3.0);
        let fill = (tw as f32 * frac.clamp(0.0, 1.0)).round() as u32;
        if fill > 0 {
            self.rect(Rect::new(x + BAR_X, y + 9, fill, 6), N::accent(), 3.0);
        }
        self.text(Rect::new(x + w - VALUE_W, y, VALUE_W, ROW), value, value_c, TEXT, Family::Mono, 0.0, HAlign::Right);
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

/// Lay out the panel for a body `body_w` wide (content starts at `PAD_V`).
pub fn layout(body_w: u32, v: &View, fonts: &FontSet) -> Layout {
    let mut b = B { out: Vec::new(), hits: Vec::new(), x: F + PAD_X, w: body_w - 2 * PAD_X, y: PAD_V, first: true, fonts, hover: v.hover };
    let s = v.stats;
    let snap = v.snap;

    // Section backgrounds detach into desktop widgets (targets added last,
    // so the controls inside win).
    let mut sections: Vec<(W, u32, u32)> = Vec::new();

    // Stats.
    let y0 = b.mark();
    if let Some((bat, charging)) = s.battery {
        b.stat("bat", bat, &format!("{}{}", if charging { "+" } else { "" }, pct(bat)), N::fg());
    }
    b.stat("cpu", s.cpu, &pct(s.cpu), N::fg());
    b.stat("ram", s.ram, &pct(s.ram), N::fg());
    b.stat("disk", s.disk, &pct(s.disk), N::fg());
    sections.push((W::Stats, y0, b.y));

    // fedup (only while `fedup serve` answers).
    if let Some(f) = &snap.fedup {
        b.separator();
        let y = b.next(LABEL_H);
        let (x, w) = (b.x, b.w);
        b.label(x, y, LABEL_H, "fedup");
        if f.orphaned > 0 {
            let t = format!("{} orphaned", f.orphaned);
            let tw = fonts.measure(Family::Mono, &t, SMALL, 0.0) + 14;
            b.rect(Rect::new(x + w - tw, y, tw, LABEL_H), N::track(), 9.0);
            b.text(Rect::new(x + w - tw, y, tw, LABEL_H), &t, N::fg_on(&[N::track()]), SMALL, Family::Mono, 0.0, HAlign::Center);
        }
        let synced = f.managed == f.desired;
        let frac = if f.desired > 0 { f.managed as f32 / f.desired as f32 } else { 0.0 };
        b.stat("pkgs", frac, &format!("{}/{}", f.managed, f.desired), if synced { N::fg() } else { N::dim() });
        // Updates pill: filled + clickable when pending, calm when synced.
        let y = b.next(ROW);
        let t = if f.updates > 0 {
            format!("\u{21bb}  {} update{}", f.updates, if f.updates == 1 { "" } else { "s" })
        } else {
            "\u{2713}  up to date".to_string()
        };
        let pw = fonts.measure(Family::Sans, &t, 12.0, 0.0) + 24;
        let pill = Rect::new(x, y, pw, ROW);
        let hov = b.hover == Some(Target::SysUpdates);
        let (bg, fg) = if f.updates > 0 { (N::accent(), N::on_accent()) } else if hov { (N::hover_tint(), N::dim()) } else { (N::track(), N::dim_on(&[N::track()])) };
        b.rect(pill, bg, 12.0);
        b.text(pill, &t, fg, 12.0, Family::Sans, 0.0, HAlign::Center);
        b.hit(pill, pill, Target::SysUpdates);
        for (name, n) in &f.managers {
            let y = b.next(ROW);
            b.rect(Rect::new(x + 8, y + (ROW - 5) / 2, 5, 5), N::accent(), 2.5);
            b.text(Rect::new(x + 22, y, w.saturating_sub(22 + 56), ROW), name, N::fg(), TEXT, Family::Sans, 0.0, HAlign::Left);
            b.text(Rect::new(x + w - 56, y, 48, ROW), &n.to_string(), N::fg(), TEXT, Family::Mono, 0.0, HAlign::Right);
        }
    }
    b.separator();

    let y0 = b.mark();
    // Wi-Fi: wired / network name / wifi / off, then the networks.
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

    // Bluetooth (when there's an adapter).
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
    }
    b.separator();

    // Audio devices.
    let y0 = b.mark();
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
    b.separator();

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
        let (track_c, fill_c) = if n.enabled { (N::track(), N::accent()) } else { (N::sel_tint(), N::solid(N::dim())) };
        let track = Rect::new(sx, y + 9, sw, 6);
        b.rect(track, track_c, 3.0);
        let fill = (sw as f32 * frac).round() as u32;
        b.rect(Rect::new(sx, y + 9, fill.max(1), 6), fill_c, 3.0);
        b.rect(Rect::new((sx + fill).saturating_sub(6), y + 6, 12, 12), fill_c, 6.0);
        b.hit(Rect::new(sx.saturating_sub(6), y, sw + 12, ROW), track, Target::SysNightSlider);
        let vc = if n.enabled { N::fg() } else { N::dim() };
        b.text(Rect::new(x + w - VALUE_W, y, VALUE_W, ROW), &format!("{}K", n.temp), vc, TEXT, Family::Mono, 0.0, HAlign::Right);
    }

    sections.push((W::Night, y0, b.y));

    // Power profile pills (left) and the tray (right).
    if !snap.profile.is_empty() || !v.tray.is_empty() {
        b.separator();
        let y0 = b.mark();
        let y = b.next(26);
        if !snap.profile.is_empty() {
            sections.push((W::Power, y0, y0 + 26));
        }
        // Tray: icons right-aligned; the hovered one's name to their left.
        let ic = crate::services::tray::ICON;
        let mut tx = b.x + b.w;
        for (i, t) in v.tray.iter().enumerate().rev() {
            tx -= ic;
            let r = Rect::new(tx, y + (26 - ic) / 2, ic, ic);
            let target = Target::Tray(i as u8);
            if b.hover == Some(target) {
                b.rect(Rect::new(r.x - 4, r.y - 4, ic + 8, ic + 8), N::hover_tint(), 8.0);
                let tw = fonts.measure(Family::Sans, &t.title, 12.0, 0.0).min(160);
                let left = b.x + b.w - (ic + TRAY_GAP) * v.tray.len() as u32 - tw - 6;
                b.text(Rect::new(left, y, tw + 2, 26), &t.title, N::dim(), 12.0, Family::Sans, 0.0, HAlign::Right);
            }
            match &t.px {
                Some(px) => b.out.push(Item::Image { rect: r, radius: 0.0, px: px.clone() }),
                None => b.rect(Rect::new(r.x + ic / 2 - 3, r.y + ic / 2 - 3, 6, 6), N::accent(), 3.0),
            }
            b.hit(Rect::new(r.x - 4, y, ic + 8, 26), r, target);
            tx -= TRAY_GAP;
        }
        let mut px = b.x;
        for (i, (id, label)) in PROFILES.iter().enumerate().filter(|_| !snap.profile.is_empty()) {
            let sel = snap.profile == *id;
            let t = label.to_uppercase();
            let pw = fonts.measure(Family::Sans, &t, TEXT, 1.2) + 18;
            let pill = Rect::new(px, y + 1, pw, ROW);
            let hov = b.hover == Some(Target::SysProfile(i as u8));
            let bg = if sel { N::accent() } else if hov { N::hover_tint() } else { N::track() };
            b.rect(pill, bg, 12.0);
            b.text(pill, &t, if sel { N::on_accent() } else { N::fg_on(&[bg]) }, TEXT, Family::Sans, 1.2, HAlign::Center);
            b.hit(pill, pill, Target::SysProfile(i as u8));
            px += pw + 4;
        }
        let _ = px;
    }

    for (w, y0, y1) in sections.into_iter().filter(|(_, y0, y1)| y1 > y0) {
        let area = Rect::new(F, y0.saturating_sub(GAP / 2), body_w, y1 - y0 + GAP);
        b.hits.push(Hit { area, track: area, target: Target::SysSection(w) });
    }
    let content_h = b.y - PAD_V;
    Layout { items: b.out, hits: b.hits, content_h }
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
mod tests {
    use super::*;
    use crate::services::sys::{Found, AudioDev, Net, Vpn};

    fn fonts() -> FontSet {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
        FontSet::new(p(), p())
    }

    #[test]
    fn geometry_spans_bump_to_bar_end() {
        // 1920: left = 960 + 51 + 24 = 1035, right = 960 + 525 - 20 - 10 = 1455.
        let g = geom(1920, 1050, 103, 300).unwrap();
        assert_eq!(g.body_w, 420);
        assert_eq!(g.margin_left, 1035 - F as i32);
        assert_eq!(g.h, 300);
    }

    #[test]
    fn layout_grows_with_lists_and_exposes_targets() {
        let f = fonts();
        let stats = Stats { cpu: 0.5, ram: 0.25, disk: 0.75, battery: Some((1.0, false)), route: "enp2s0".into() };
        let nl = NightLight::fixed(true, 4500);
        let empty = Snapshot { wifi_on: true, profile: "balanced".into(), ..Default::default() };
        let small = layout(420, &View { stats: &stats, snap: &empty, night: &nl, hover: None, tray: &[], page: 0, asking: None, adding: None }, &f);
        let full = Snapshot {
            wifi_on: true,
            nets: vec![Net { ssid: "Home".into(), signal: 90, connected: true, ..Default::default() }, Net { ssid: "Cafe".into(), signal: 40, ..Default::default() }],
            vpns: vec![Vpn { name: "Proton".into(), active: true }],
            bt_on: Some(true),
            sinks: vec![AudioDev { name: "a".into(), label: "Speakers".into() }],
            sink: "a".into(),
            profile: "balanced".into(),
            ..Default::default()
        };
        let big = layout(420, &View { stats: &stats, snap: &full, night: &nl, hover: None, tray: &[], page: 0, asking: None, adding: None }, &f);
        assert!(big.content_h > small.content_h, "lists add rows");
        let targets: Vec<Target> = big.hits.iter().map(|h| h.target).collect();
        for t in [Target::SysWifi, Target::SysNet(1), Target::SysVpn(0), Target::SysBt, Target::SysSink(0), Target::SysNight, Target::SysNightSlider, Target::SysProfile(2)] {
            assert!(targets.contains(&t), "missing {t:?}");
        }
    }

    fn nets(count: usize) -> Snapshot {
        let net = |i| Net { ssid: format!("Net {i}"), signal: 90 - i as u8, ..Default::default() };
        Snapshot { wifi_on: true, nets: (0..count).map(net).collect(), ..Default::default() }
    }

    fn laid(snap: &Snapshot, page: usize, asking: Option<Asking>) -> Layout {
        let (stats, night) = (Stats::default(), NightLight::fixed(false, 4500));
        layout(420, &View { stats: &stats, snap, night: &night, hover: None, tray: &[], page, asking, adding: None }, &fonts())
    }

    fn wifi(l: &Layout) -> Vec<Target> {
        let ours = |t: &Target| matches!(t, Target::SysNet(_) | Target::SysMoreNets | Target::SysNetBack | Target::SysNetJoin);
        l.hits.iter().map(|h| h.target).filter(ours).collect()
    }

    #[test]
    fn a_few_networks_are_shown_at_a_time_and_all_can_be_reached() {
        use Target::{SysMoreNets as More, SysNet as Row};
        assert_eq!(wifi(&laid(&nets(4), 0, None)), [Row(0), Row(1), Row(2), Row(3)]);
        let ten = nets(10);
        assert_eq!(wifi(&laid(&ten, 0, None)), [Row(0), Row(1), Row(2), Row(3), More]);
        assert_eq!(wifi(&laid(&ten, 1, None)), [Row(4), Row(5), Row(6), Row(7), More]);
        // As high as the others, so that the pointer stays on what turns them.
        assert_eq!(wifi(&laid(&ten, 2, None)), [Row(6), Row(7), Row(8), Row(9), More]);
        assert_eq!(wifi(&laid(&nets(5), 2, None)), [Row(1), Row(2), Row(3), Row(4), More], "some went out of sight");
        assert_eq!(wifi(&laid(&nets(0), 0, None)), []);
    }

    fn asking(ssid: &str, row: usize) -> Asking<'_> {
        Asking { ssid, row, typed: 0, says: "password", wrong: Some("too short"), open: true }
    }

    fn texts(l: &Layout) -> Vec<&str> {
        l.items.iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect()
    }

    /// Where the row of `target` is.
    fn at(l: &Layout, target: Target) -> u32 {
        l.hits.iter().find(|h| h.target == target).unwrap().area.y
    }

    #[test]
    fn a_password_is_asked_for_under_its_network_which_stays_where_it_was_clicked() {
        use Target::{SysNet as Row, SysNetBack as Back};
        let ten = nets(10);
        for row in 0..4 {
            let (list, field) = (laid(&ten, 1, None), laid(&ten, 1, Some(asking(&format!("Net {}", 4 + row), row))));
            assert_eq!(at(&field, Back), at(&list, Row(4 + row as u8)), "{row}");
            assert_eq!(field.content_h, list.content_h, "the panel stays as high, or the pointer could be out of it");
        }
        assert_eq!(wifi(&laid(&ten, 0, Some(asking("Net 1", 1)))), [Row(0), Back, Row(2), Row(3)], "the others can be clicked still");
        assert_eq!(wifi(&laid(&nets(2), 0, Some(asking("Net 1", 1)))), [Row(0), Back]);
    }

    /// Networks come, go and change places as their signals do.
    #[test]
    fn the_field_stays_wherever_its_network_goes() {
        use Target::{SysNet as Row, SysNetBack as Back};
        let elsewhere = laid(&nets(10), 0, Some(asking("Net 8", 1)));
        assert_eq!(wifi(&elsewhere), [Row(0), Back, Row(1), Row(2)]);
        assert!(texts(&elsewhere).contains(&"82%"));
        assert_eq!(wifi(&laid(&nets(0), 0, Some(asking("Net 8", 3)))), [Back], "out of sight");
    }

    #[test]
    fn what_is_typed_is_never_shown_and_fits_however_long_it_is() {
        let snap = nets(10);
        let of = |typed, wrong| laid(&snap, 0, Some(Asking { typed, wrong, ..asking("Net 1", 1) }));
        let (empty, short, full) = (of(0, Some("too short")), of(3, Some("too short")), of(300, None));
        let has = |l: &Layout, text| texts(l).contains(&text);
        assert_eq!([has(&empty, "password"), has(&empty, "too short"), has(&empty, "connect")], [true, false, false]);
        assert_eq!([has(&short, "password"), has(&short, "too short"), has(&short, "connect")], [false, true, false]);
        assert_eq!([has(&full, "password"), has(&full, "too short"), has(&full, "connect")], [false, false, true]);
        assert!(wifi(&full).contains(&Target::SysNetJoin) && !wifi(&short).contains(&Target::SysNetJoin));
        let right = F + 420 - PAD_X;
        assert!(full.items.iter().all(|i| if let Item::Panel { rect, .. } = i { rect.right() <= right } else { true }));
    }

    fn found(count: usize) -> Snapshot {
        let device = |i| Found { mac: format!("{i}:{i}"), name: format!("Device {i}") };
        Snapshot { bt_on: Some(true), searching: true, found: (0..count).map(device).collect(), ..Default::default() }
    }

    fn laid_bt(snap: &Snapshot, adding: Option<Adding>) -> Layout {
        let (stats, night) = (Stats::default(), NightLight::fixed(false, 4500));
        layout(420, &View { stats: &stats, snap, night: &night, hover: None, tray: &[], page: 0, asking: None, adding }, &fonts())
    }

    fn bt(l: &Layout) -> Vec<Target> {
        use Target::*;
        let ours = |t: &Target| matches!(t, SysBtSearch | SysBtFound(_) | SysBtMore | SysBtBack | SysBtYes | SysBtNo);
        l.hits.iter().map(|h| h.target).filter(ours).collect()
    }

    fn pairing(row: usize, field: Field<'_>) -> Option<Adding<'_>> {
        Some(Adding { page: 0, pairing: Some(Pairing { mac: "1:1", name: "Device 1", row, field }) })
    }

    #[test]
    fn found_devices_are_shown_a_few_at_a_time() {
        use Target::{SysBtFound as Row, SysBtMore as More, SysBtSearch as Search};
        let on = |page| Some(Adding { page, pairing: None });
        assert_eq!(bt(&laid_bt(&found(9), None)), [Search], "until they are searched for");
        assert_eq!(bt(&laid_bt(&found(2), on(0))), [Search, Row(0), Row(1)]);
        assert_eq!(bt(&laid_bt(&found(9), on(0))), [Search, Row(0), Row(1), Row(2), Row(3), More]);
        assert_eq!(bt(&laid_bt(&found(9), on(2))), [Search, Row(5), Row(6), Row(7), Row(8), More]);
        let none = laid_bt(&found(0), on(0));
        assert_eq!(bt(&none), [Search]);
        assert!(texts(&none).contains(&"put it in pairing mode"));
        let off = Snapshot { bt_on: Some(false), ..Default::default() };
        assert_eq!(bt(&laid_bt(&off, None)), []);
    }

    /// Devices come and go all the time while they are searched for.
    #[test]
    fn the_panel_stays_as_high_whatever_is_found_or_paired() {
        let high = |count, adding| laid_bt(&found(count), adding).content_h;
        let all = high(0, Some(Adding { page: 0, pairing: None }));
        for count in [1, 4, 5, 9] {
            assert_eq!(high(count, Some(Adding { page: 1, pairing: None })), all, "{count}");
            assert_eq!(high(count, pairing(0, Field::Says("x"))), all, "{count}");
        }
        assert_eq!(high(0, pairing(3, Field::Compare("004213"))), all);
    }

    #[test]
    fn a_device_is_paired_where_it_was_clicked() {
        use Target::{SysBtBack as Back, SysBtFound as Row, SysBtNo as No, SysBtSearch as Search, SysBtYes as Yes};
        let list = laid_bt(&found(4), Some(Adding { page: 0, pairing: None }));
        let of = |field| laid_bt(&found(4), pairing(1, field));
        let asked = of(Field::Compare("004213"));
        assert_eq!(at(&asked, Back), at(&list, Row(1)));
        assert_eq!(bt(&asked), [Search, Row(0), Back, No, Yes, Row(2), Row(3)]);
        assert!(texts(&asked).contains(&"004213"));
        assert_eq!(bt(&laid_bt(&found(0), pairing(1, Field::Says("x")))), [Search, Back], "out of reach meanwhile");
    }

    #[test]
    fn a_code_is_shown_as_far_as_it_is_typed_and_sent_once_it_is_whole() {
        let of = |field| laid_bt(&found(2), pairing(1, field));
        let has = |l: &Layout, all: &[&str]| all.iter().all(|t| texts(l).contains(t));
        assert!(has(&of(Field::Type { code: "004213", typed: 2 }), &["00", "4213"]));
        assert!(has(&of(Field::Type { code: "004213", typed: 9 }), &["004213"]), "Enter counts as one");
        let enter = |typed, ready| of(Field::Enter { typed, says: "the code it shows", ready });
        assert!(has(&enter("", false), &["the code it shows"]));
        let (part, whole) = (enter("12", false), enter("123456", true));
        assert!(has(&part, &["12"]) && !bt(&part).contains(&Target::SysBtYes));
        assert!(has(&whole, &["123456", "pair"]) && bt(&whole).contains(&Target::SysBtYes));
    }

    #[test]
    fn slider_maps_to_temperature() {
        let t = Rect::new(100, 0, 200, 6);
        assert_eq!(slider_temp(t, 100.0), N::NIGHT_MIN);
        assert_eq!(slider_temp(t, 300.0), N::NIGHT_MAX);
        assert_eq!(slider_temp(t, 200.0), (N::NIGHT_MIN + N::NIGHT_MAX) / 2);
    }

    /// Renders the panel with this machine's live data to a PPM for eyeballing:
    /// `XIQ_PREVIEW=/path.ppm cargo test sys_preview -- --ignored`.
    #[test]
    #[ignore]
    fn sys_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let f = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let mut sampler = crate::services::sys::Sampler::default();
        sampler.sample();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let stats = sampler.sample();
        let w = crate::services::sys::SysWorker::spawn().unwrap();
        {
            use crate::services::sys::{Topics, Wanted};
            w.want(Wanted::of(true, Topics::NONE, false, Topics::NONE));
        }
        let snap = loop {
            if let Some(s) = w.take() {
                break s;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let nl = NightLight::fixed(false, 4500);
        let hover = Some(Target::SysSink(1));
        let probe = layout(420, &View { stats: &stats, snap: &snap, night: &nl, hover, tray: &[], page: 0, asking: None, adding: None }, &f);
        let g = geom(1920, 1050, 103, panel_h(probe.content_h)).unwrap();
        let lay = layout(g.body_w, &View { stats: &stats, snap: &snap, night: &nl, hover, tray: &[], page: 0, asking: None, adding: None }, &f);
        let items = items(&g, &lay, g.h);
        let mut fb = crate::ui::render::fb::Framebuf::new(g.w, g.h + 10);
        {
            let mut b = fb.view();
            b.fill(0xFF_30_30_30);
            crate::ui::scene::CpuRenderer::new(&f).render(&items, &mut b);
        }
        let mut out = format!("P6 {} {} 255\n", fb.w, fb.h).into_bytes();
        for y in 0..fb.h {
            for x in 0..fb.w {
                let p = fb.pixel(x, y);
                out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        std::fs::write(path, out).unwrap();
    }
}
