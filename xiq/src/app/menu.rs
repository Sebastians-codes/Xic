//! A widget's right-click menu: style (now playing), lock, layer (on top /
//! behind windows), position presets, close (back to the bar). An overlay surface that
//! opens under the pointer; it closes on a choice or when the pointer
//! leaves it.

use super::dock::Edge;
use super::fold::from;
use super::widget::{Preset, Widget};
use super::*;
use crate::config::Look;
use crate::ui::scene::{Align, HAlign, Item, Style};

const MENU_W: u32 = 196;
const PAD: u32 = 6;
const ROW_H: u32 = 28;
const HEAD_H: u32 = 24;
const SEP_H: u32 = 9;
const TEXT: f32 = 13.0;
/// How far up-left of the pointer the menu opens (so it opens under it).
pub(super) const NUDGE: i32 = 10;
/// Pointer away from xiq this long with a menu open: it closes.
const MENU_AWAY: Duration = Duration::from_millis(400);
const PICKER_AWAY: Duration = Duration::from_millis(1500);

/// An applet's text shadow when it isn't set: on wherever no card sits
/// behind the text (the Clear look, the Wave player).
pub fn text_shadow_auto(k: crate::widgets::W, w: &super::widget::Widget) -> bool {
    w.look == super::widget::LOOK_CLEAR || (k == crate::widgets::W::Np && w.style == crate::widgets::player::WAVE)
}

/// Something the menu can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Lock,
    OnTop,
    Behind,
    Place(Preset),
    /// A look (now playing: `widgets::player::STYLES`).
    Style(u8),
    /// Background: card / glass / clear (`widget::LOOKS`).
    Look(u8),
    /// Give every applet this one's background look.
    LookAll,
    /// The compositor's blur behind it.
    Blur,
    /// It has the border that everything has, or none.
    Border,
    /// A drop shadow under the card.
    Shadow,
    /// Soft shadows behind the text.
    TextShadow,
    /// Show on every monitor (mirrored) / just this one.
    Mirror,
    /// Group with the applets it touches (they move as one) / ungroup.
    Group,
    /// Back to the designed size (after Ctrl+drag resizing).
    ResetSize,
    /// Open the accent colour picker.
    Accent,
    /// Open the wallpaper carousel.
    Wallpapers,
    /// A new backdrop (for building clusters of applets).
    AddBackdrop,
    /// The settings panel.
    Settings,
    /// A workspaces applet.
    AddWorkspaces,
    Close,
    /// A tray menu entry (index into its entries).
    Tray(u16),
    /// Pin / unpin the app on the launcher's shelf.
    LauncherPin,
    /// Dock: pin / unpin the app, its look, its edge, its behaviour, hide it.
    DockPin,
    DockLook(u8),
    DockEdge(u8),
    DockMode(u8),
    DockHide,
    /// The app's windows: focus the kth; act on the newest one.
    DockWin(u8),
    /// Start it (not running yet).
    NewWindow,
    /// One of the app's own actions ("New Window", "New Private Window").
    AppAction(u8),
    /// One of its games (Steam's).
    Game(u8),
    WinFullscreen,
    WinFloat,
    /// Move it to the kth other monitor (`DockMenu::others`).
    WinMove(u8),
    WinClose,
    WinCloseAll,
}

/// What a dock menu is about: an icon (its windows, pin) or the dock itself.
#[derive(Clone, Debug, PartialEq)]
pub struct DockMenu {
    /// The compositor has floating windows.
    pub floats: bool,
    /// Right-clicked on an icon (else the dock's background: settings).
    pub icon: bool,
    /// The app can be started (it's a known desktop app).
    pub launchable: bool,
    /// Its own actions' names.
    pub actions: Vec<String>,
    /// What it offers in the tray, and its games.
    pub more: super::dock::more::More,
    /// How high the screen is: the menu is no higher.
    pub tall: u32,
    /// Whether it is pinned to the dock, and to the launcher, if it can be.
    pub pin: Option<bool>,
    pub shelved: Option<bool>,
    pub look: super::dock::DockLook,
    pub edge: super::dock::Edge,
    pub mode: super::dock::Mode,
    /// (window id, title), newest first.
    pub wins: Vec<(String, String)>,
    /// The other monitors' names (move targets).
    pub others: Vec<String>,
}

/// What a menu shows.
pub enum Content<'a> {
    /// A widget's settings.
    Widget(Kind, &'a Widget),
    /// An app's tray menu (DBusMenu, flattened).
    Tray(&'a [crate::services::tray::MenuEntry]),
    /// The bar's own settings (right-click the bar).
    Bar,
    /// The dock: the icon right-clicked (`Some(pinned)` if it can be
    /// pinned), or its settings.
    Dock(&'a DockMenu),
}

impl Content<'_> {
    /// The rows of an app's own that it has.
    fn entries(&self) -> &[crate::services::tray::MenuEntry] {
        match self {
            Content::Tray(entries) => entries,
            Content::Dock(dm) => &dm.more.entries,
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Head(String),
    Sep,
    Item(Choice),
}

fn rows(c: &Content) -> Vec<Row> {
    let head = |s: &str| Row::Head(s.to_string());
    let mut v = Vec::new();
    match c {
        Content::Bar => {
            v.push(head("bar background"));
            v.extend((0..super::widget::LOOKS.len() as u8).map(|l| Row::Item(Choice::Look(l))));
            v.extend([Row::Sep, Row::Item(Choice::Accent), Row::Item(Choice::Wallpapers), Row::Item(Choice::AddWorkspaces), Row::Item(Choice::AddBackdrop), Row::Sep, Row::Item(Choice::Settings)]);
        }
        Content::Dock(dm) if dm.icon => v = icon_rows(dm),
        Content::Dock(_) => {
            v.push(head("look"));
            v.extend((0..super::dock::DockLook::ALL.len() as u8).map(|l| Row::Item(Choice::DockLook(l))));
            v.extend([Row::Sep, head("edge")]);
            v.extend((0..4u8).map(|e| Row::Item(Choice::DockEdge(e))));
            v.extend([Row::Sep, head("behaviour")]);
            v.extend((0..3u8).map(|m| Row::Item(Choice::DockMode(m))));
            // (Its background follows Settings → Theme's.)
            v.extend([Row::Sep, Row::Item(Choice::Settings), Row::Item(Choice::DockHide)]);
        }
        Content::Tray(entries) => v.extend(entry_rows(entries)),
        Content::Widget(widget, _) => {
            if let Kind::W(w) = widget {
                let styles = crate::widgets::styles(*w);
                if styles.len() > 1 {
                    v.push(head("design"));
                    v.extend((0..styles.len() as u8).map(|s| Row::Item(Choice::Style(s))));
                    v.push(Row::Sep);
                }
            }
            v.push(head("background"));
            v.extend((0..super::widget::LOOKS.len() as u8).map(|l| Row::Item(Choice::Look(l))));
            v.extend([Row::Item(Choice::Blur), Row::Item(Choice::LookAll), Row::Item(Choice::Accent), Row::Sep]);
            v.push(head("edges"));
            v.extend([Row::Item(Choice::Border), Row::Item(Choice::Shadow), Row::Item(Choice::TextShadow), Row::Sep]);
            v.extend([Row::Item(Choice::Lock), Row::Item(Choice::Group), Row::Item(Choice::Mirror)]);
            if let Content::Widget(_, w) = c {
                if (w.scale - 1.0).abs() > 0.01 || w.size.is_some() {
                    v.push(Row::Item(Choice::ResetSize));
                }
            }
            v.push(Row::Sep);
            v.extend([head("layer"), Row::Item(Choice::OnTop), Row::Item(Choice::Behind)]);
            v.extend([Row::Sep, head("position")]);
            v.extend(Preset::ALL.map(|p| Row::Item(Choice::Place(p))));
            v.extend([Row::Sep, Row::Item(Choice::Close)]);
        }
    }
    v
}

/// The rows of an app's own menu.
fn entry_rows(entries: &[crate::services::tray::MenuEntry]) -> impl Iterator<Item = Row> + '_ {
    entries.iter().enumerate().map(|(i, e)| {
        if e.separator {
            Row::Sep
        } else if e.submenu {
            Row::Head(e.label.clone())
        } else {
            Row::Item(Choice::Tray(i as u16))
        }
    })
}

/// A dock icon's rows. Where the screen is too low for all of them, the last of
/// the app's own are left out: its shortcuts first, then what it has in the
/// tray.
fn icon_rows(dm: &DockMenu) -> Vec<Row> {
    // (Its tray menu often has the same.)
    let actions: Vec<u8> = (0..dm.actions.len().min(ACTIONS) as u8).filter(|k| !dm.more.has(&dm.actions[*k as usize])).collect();
    let (mut shown, mut offered) = (actions.len(), dm.more.entries.len());
    loop {
        let rows = icon_rows_with(dm, &actions[..shown], offered);
        if rows.iter().map(row_h).sum::<u32>() + 2 * PAD <= dm.tall || (shown, offered) == (0, 0) {
            return rows;
        }
        if shown > 0 { shown -= 1 } else { offered -= 1 }
    }
}

/// Shortcuts of an app's desktop file shown at most.
const ACTIONS: usize = 6;

fn icon_rows_with(dm: &DockMenu, actions: &[u8], offered: usize) -> Vec<Row> {
    let head = |s: &str| Row::Head(s.to_string());
    let mut v = Vec::new();
    // Open (not running), and what the app itself offers — no generic "new
    // window": single-instance apps can't.
    if dm.launchable && dm.wins.is_empty() {
        v.extend([Row::Item(Choice::NewWindow), Row::Sep]);
    }
    if !dm.more.games.is_empty() {
        v.push(head("played last"));
        v.extend((0..dm.more.games.len() as u8).map(|k| Row::Item(Choice::Game(k))));
        v.push(Row::Sep);
    }
    v.extend(entry_rows(&dm.more.entries[..offered]));
    v.push(Row::Sep);
    v.extend(actions.iter().map(|k| Row::Item(Choice::AppAction(*k))));
    v.push(Row::Sep);
    if !dm.wins.is_empty() {
        v.push(head(if dm.wins.len() == 1 { "window" } else { "windows" }));
        v.extend((0..dm.wins.len().min(8) as u8).map(|k| Row::Item(Choice::DockWin(k))));
        v.extend([Row::Sep, Row::Item(Choice::WinFullscreen)]);
        v.extend(dm.floats.then_some(Row::Item(Choice::WinFloat)));
        v.extend((0..dm.others.len().min(4) as u8).map(|k| Row::Item(Choice::WinMove(k))));
        v.push(Row::Sep);
    }
    if dm.pin.is_some() {
        v.push(Row::Item(Choice::DockPin));
    }
    if dm.shelved.is_some() {
        v.push(Row::Item(Choice::LauncherPin));
    }
    v.push(Row::Item(Choice::Settings));
    if !dm.wins.is_empty() {
        v.extend([Row::Sep, Row::Item(Choice::WinClose)]);
        if dm.wins.len() > 1 {
            v.push(Row::Item(Choice::WinCloseAll));
        }
    }
    // (A line only between two parts that are there.)
    v.dedup_by(|a, b| *a == Row::Sep && *b == Row::Sep);
    if v.first() == Some(&Row::Sep) {
        v.remove(0);
    }
    v
}

fn row_h(r: &Row) -> u32 {
    match r {
        Row::Head(_) => HEAD_H,
        Row::Sep => SEP_H,
        Row::Item(_) => ROW_H,
    }
}

/// A row's label and whether it shows a check.
fn label(c: &Content, choice: Choice) -> (String, bool) {
    let w = match c {
        Content::Widget(_, w) => Some(*w),
        _ => None,
    };
    if let (Content::Bar, Choice::Look(l)) = (c, choice) {
        return (super::widget::LOOKS[l as usize].to_string(), N::bar_look() == l);
    }
    if let Choice::Tray(i) = choice {
        let e = &c.entries()[i as usize];
        return (format!("{}{}", "   ".repeat(e.depth as usize), e.label), e.check == Some(true));
    }
    if let Content::Dock(dm) = c {
        let (pin, edge) = (&dm.pin, &dm.edge);
        use super::dock::{DockLook, Edge, Mode};
        return match choice {
            Choice::DockPin => ((if *pin == Some(true) { "Unpin from dock" } else { "Pin to dock" }).into(), false),
            Choice::LauncherPin => ((if dm.shelved == Some(true) { "Unpin from launcher" } else { "Pin to launcher" }).into(), false),
            Choice::DockLook(l) => (DockLook::ALL[l as usize].name().into(), dm.look == DockLook::ALL[l as usize]),
            Choice::DockEdge(e) => (Edge::ALL[e as usize].label().into(), *edge == Edge::ALL[e as usize]),
            Choice::DockMode(m) => (Mode::ALL[m as usize].label().into(), dm.mode == Mode::ALL[m as usize]),
            Choice::DockHide => ("Hide the dock here".into(), false),
            Choice::DockWin(k) => {
                let t = dm.wins.get(k as usize).map_or("", |w| w.1.as_str());
                ((if t.is_empty() { "(untitled)" } else { t }).to_string(), false)
            }
            Choice::NewWindow => ("Open".into(), false),
            Choice::AppAction(k) => (dm.actions.get(k as usize).cloned().unwrap_or_default(), false),
            Choice::Game(k) => (dm.more.games.get(k as usize).map_or(String::new(), |g| g.name.clone()), false),
            Choice::WinFullscreen => ("Fullscreen".into(), false),
            Choice::WinFloat => ("Float / tile".into(), false),
            Choice::WinMove(k) => (format!("Move to {}", dm.others.get(k as usize).map_or("", |s| s.as_str())), false),
            Choice::WinClose => ((if dm.wins.len() > 1 { "Close newest window" } else { "Close window" }).into(), false),
            Choice::WinCloseAll => (format!("Close all {} windows", dm.wins.len()), false),
            Choice::Settings => ("Dock settings\u{2026}".into(), false),
            _ => (String::new(), false),
        };
    }
    let (s, on): (&str, bool) = match (choice, w) {
        (Choice::Lock, Some(w)) => ("Lock position", w.locked),
        (Choice::OnTop, Some(w)) => ("On top of windows", w.top),
        (Choice::Behind, Some(w)) => ("On the desktop", !w.top),
        (Choice::Place(p), _) => (p.label(), false),
        (Choice::Style(s), Some(w)) => {
            let names = match c {
                Content::Widget(Kind::W(k), _) => crate::widgets::styles(*k),
                _ => &[],
            };
            (names.get(s as usize).copied().unwrap_or("?"), w.style == s)
        }
        (Choice::Mirror, Some(w)) => ("Show on all monitors", w.mirror),
        (Choice::Blur, Some(w)) => ("Blur behind", w.blurred()),
        (Choice::Group, Some(w)) => (if w.group.is_some() { "Ungroup" } else { "Group with applets it touches" }, false),
        (Choice::ResetSize, Some(w)) => {
            return match w.size {
                Some((a, b)) => (format!("Reset size ({a}\u{00d7}{b})"), false),
                None => (format!("Reset size ({}%)", (w.scale * 100.0).round()), false),
            };
        }
        (Choice::Look(l), Some(w)) => (super::widget::LOOKS[l as usize], w.look == l),
        (Choice::LookAll, _) => ("Use this style everywhere", false),
        (Choice::Border, Some(w)) => ("Border", w.border),
        (Choice::Shadow, Some(w)) => ("Drop shadow", w.shadow),
        (Choice::TextShadow, Some(w)) => {
            let auto = match c {
                Content::Widget(Kind::W(k), _) => text_shadow_auto(*k, w),
                _ => false,
            };
            ("Text shadow", w.text_shadow.unwrap_or(auto))
        }
        (Choice::Accent, _) => ("Colours\u{2026}", false),
        (Choice::Wallpapers, _) => ("Wallpapers\u{2026}", false),
        (Choice::AddBackdrop, _) => ("Add backdrop", false),
        (Choice::AddWorkspaces, _) => ("Add workspaces applet", false),
        (Choice::Settings, _) => ("Settings\u{2026}", false),
        (Choice::Close, _) => {
            let label = match c {
                Content::Widget(Kind::W(k), _) if k.is_backdrop() => "Remove backdrop",
                Content::Widget(Kind::W(W::Ws), _) => "Remove applet",
                _ => "Back to the bar",
            };
            (label, false)
        }
        _ => ("", false),
    };
    (s.to_string(), on)
}

/// Menu size: as wide as its longest label (within limits).
pub fn size(c: &Content, fonts: &FontSet) -> (u32, u32) {
    let rows = rows(c);
    let widest = rows
        .iter()
        .map(|r| match r {
            Row::Item(ch) => fonts.measure(Family::Sans, &label(c, *ch).0, TEXT, 0.0) + 56,
            Row::Head(s) => fonts.measure(Family::Sans, &s.to_uppercase(), 11.0, 1.5) + 32,
            Row::Sep => 0,
        })
        .max()
        .unwrap_or(0);
    (widest.clamp(MENU_W, 360), rows.iter().map(row_h).sum::<u32>() + 2 * PAD)
}

/// The choices in row order (`Target::MenuRow(i)` indexes this).
pub fn choices(c: &Content) -> Vec<Choice> {
    rows(c).into_iter().filter_map(|r| if let Row::Item(c) = r { Some(c) } else { None }).collect()
}

/// Display list + pointer targets.
pub fn layout(c: &Content, hover: Option<Target>, fonts: &FontSet) -> (Vec<Item>, Vec<Hit>) {
    let (mw, mh) = size(c, fonts);
    let mut items = vec![Item::Panel { rect: Rect::new(0, 0, mw, mh), style: Style::default().bg(N::menu_bg()).radius(12.0), tag: None }];
    let mut hits = Vec::new();
    let text = |r: Rect, s: &str, c, size, tracking, halign| Item::Text {
        rect: r,
        text: fonts.elide(Family::Sans, s, size, r.w),
        color: c,
        size,
        family: Family::Sans,
        tracking,
        halign,
        valign: Align::Center,
        clip: false,
        tag: None,
    };
    let (x, iw) = (PAD, mw - 2 * PAD);
    let mut y = PAD;
    let mut idx = 0u8;
    for r in rows(c) {
        let h = row_h(&r);
        match r {
            Row::Head(s) => items.push(text(Rect::new(x + 10, y, iw - 10, h), &s.to_uppercase(), N::dim(), 11.0, 1.5, HAlign::Left)),
            Row::Sep => items.push(Item::Panel { rect: Rect::new(x + 4, y + h / 2, iw - 8, 1), style: Style::default().bg(N::hover_tint()), tag: None }),
            Row::Item(ch) => {
                let t = Target::MenuRow(idx);
                idx += 1;
                let area = Rect::new(x, y, iw, h);
                let enabled = match ch {
                    Choice::Tray(i) => c.entries()[i as usize].enabled,
                    _ => true,
                };
                if hover == Some(t) && enabled {
                    items.push(Item::Panel { rect: area, style: Style::default().bg(N::hover_tint()).radius(8.0), tag: None });
                }
                let (label, on) = label(c, ch);
                let color = if matches!(ch, Choice::Close | Choice::DockHide | Choice::WinClose | Choice::WinCloseAll) {
                    N::error_ink()
                } else if enabled {
                    N::fg()
                } else {
                    N::dim()
                };
                items.push(text(Rect::new(x + 10, y, iw - 40, h), &label, color, TEXT, 0.0, HAlign::Left));
                if on {
                    // A check / selection mark on the right.
                    let s = 12;
                    items.push(Item::Icon {
                        rect: Rect::new(x + iw - 14 - s, y + (h - s) / 2, s, s),
                        icon: crate::ui::render::path::Icon::Check,
                        color: N::fg(),
                    });
                }
                if enabled {
                    hits.push(Hit { area, track: area, target: t });
                }
            }
        }
        y += h;
    }
    (items, hits)
}

/// An open menu: for which widget, on which output, where (margins).
#[derive(Clone, Copy, Debug)]
pub struct Menu {
    /// The widget whose menu this is; for a tray menu (`tray`), the sys
    /// panel.
    pub widget: Kind,
    pub tray: bool,
    /// Showing the accent picker instead of rows.
    pub picker: bool,
    pub out: usize,
    pub x: i32,
    pub y: i32,
    /// How far down it, it was opened from: it unrolls from there.
    pub out_of: u32,
}

impl AppState {
    /// Right-click on widget `wk` at surface point (px, py).
    pub(super) fn open_menu(&mut self, wk: Kind, out: usize, px: f64, py: f64) {
        let Some((x0, y0)) = self.outs.get(out).and_then(|o| o.drop(wk).applied) else { return };
        let Some(w) = self.widgets.get(wk, &self.outs[out].name) else { return };
        let o = &self.outs[out];
        let (mw, mh) = size(&Content::Widget(wk, w), self.fonts.as_ref().unwrap());
        let sh = o.screen().1 as i32;
        let x = (x0 + px as i32 - NUDGE).clamp(0, (o.screen_w as i32 - mw as i32).max(0));
        let y = (y0 + py as i32 - NUDGE).clamp(0, (sh - mh as i32).max(0));
        self.show_menu(Menu { widget: wk, tray: false, picker: false, out, x, y, out_of: from(y0 + py as i32, y, mh) });
    }

    /// A menu open while the pointer is on none of xiq's surfaces (on a
    /// window, the desktop) for a moment: close it.
    pub(super) fn menu_away_check(&mut self) {
        let picking = self.drag.is_some_and(|d| matches!(d.target, Target::PickWheel | Target::PickValue | Target::PickAlpha));
        // (The colour picker can open away from the pointer — from Settings —
        // and closes once you've been on it and leave.)
        let picker = self.menu.is_some_and(|m| m.picker);
        if self.menu.is_none() || self.pointer.is_some() || picking {
            self.menu_away = None;
            return;
        }
        let now = Instant::now();
        match self.menu_away {
            None => self.menu_away = Some(now),
            // (The colour picker gets longer: it may open beside you.)
            Some(t) if now.duration_since(t) >= if picker { PICKER_AWAY } else { MENU_AWAY } => {
                self.menu_away = None;
                self.close_menu();
            }
            _ => {}
        }
    }

    /// When the loop must wake to close an abandoned menu, or to open one that
    /// has waited for its app.
    pub fn next_menu_deadline(&self) -> Option<Duration> {
        let wait = if self.menu.is_some_and(|m| m.picker) { PICKER_AWAY } else { MENU_AWAY };
        let away = self.menu_away.map(|t| (t + wait).saturating_duration_since(Instant::now()));
        [away, self.next_asked()].into_iter().flatten().min()
    }

    /// Right-click on the bar of output `out` at bar-surface point (px, py).
    pub(super) fn open_bar_menu(&mut self, out: usize, px: f64, py: f64) {
        let Some(o) = self.outs.get(out) else { return };
        let (mw, mh) = size(&Content::Bar, self.fonts.as_ref().unwrap());
        let ((left, top), (sw, sh)) = (o.bar_from(), o.screen());
        let (px, py) = (left + px as i32, top + py as i32);
        // Away from the bar's edge.
        let (x, y) = match o.bar_edge {
            Edge::Top => (px - NUDGE, py + 8),
            Edge::Bottom => (px - NUDGE, py - 8 - mh as i32),
            Edge::Left => (px + 8, py - NUDGE),
            Edge::Right => (px - 8 - mw as i32, py - NUDGE),
        };
        let x = x.clamp(0, (sw as i32 - mw as i32).max(0));
        let y = if o.bar_edge == Edge::Top { y.max(0) } else { y.clamp(0, (sh as i32 - mh as i32).max(0)) };
        self.show_menu(Menu { widget: Kind::Bar, tray: false, picker: false, out, x, y, out_of: from(py, y, mh) });
    }

    /// An app's menu arrived (after a right-click on its tray icon): open
    /// it where that click was.
    pub(super) fn open_tray_menu(&mut self, key: String, entries: Vec<crate::services::tray::MenuEntry>) {
        // (Where the click was, on the screen.)
        let Some((out, sx, sy)) = self.tray_click else { return };
        let Some(o) = self.outs.get(out) else { return };
        let (mw, mh) = size(&Content::Tray(&entries), self.fonts.as_ref().unwrap());
        let sh = o.screen().1 as i32;
        // (From a bar at the far side it goes back from there.)
        let at_bar = |edge, off: f64, side: i32| o.bar_edge == edge && off as i32 >= side - o.bar_h() as i32 - NUDGE;
        let (back_x, back_y) = (at_bar(Edge::Right, sx, o.screen_w as i32), at_bar(Edge::Bottom, sy, sh));
        let x = if back_x { sx as i32 + NUDGE - mw as i32 } else { sx as i32 - NUDGE };
        let y = if back_y { sy as i32 + NUDGE - mh as i32 } else { sy as i32 - NUDGE };
        let x = x.clamp(0, (o.screen_w as i32 - mw as i32).max(0));
        let y = y.clamp(0, (sh - mh as i32).max(0));
        self.tray_menu = Some((key, entries));
        self.show_menu(Menu { widget: Kind::Sys, tray: true, picker: false, out, x, y, out_of: from(sy as i32, y, mh) });
    }

    /// The menu of a dock icon (`key`, and whether it is pinned) or, without
    /// one, of the dock itself, opened at a point of its surface.
    pub(super) fn open_dock_menu_at(&mut self, out: usize, key: Option<(String, bool)>, px: f64, py: f64) {
        if self.outs.get(out).is_none_or(|o| o.dock.told.is_none()) {
            return;
        }
        self.dock_menu_key = key.as_ref().map(|(k, _)| k.clone());
        let dm = self.dock_menu(out);
        let icons = self.dock_count();
        let (sw, sh) = self.outs[out].screen();
        let (mw, mh) = size(&Content::Dock(&dm), self.fonts.as_ref().unwrap());
        // Dock surface origin on screen.
        let plan = self.dock_plan(out, icons);
        let ((ox, oy), (dw, dh)) = (plan.origin((sw, sh), self.dock_kept(out)), plan.surface());
        let (sw, sh) = (sw as i32, sh as i32);
        let (mut x, mut y) = (ox + px as i32 - NUDGE, oy + py as i32 - NUDGE);
        // Open away from the dock's edge — from the dock itself, not from what
        // its surface has around it.
        let deep = plan.reaches() as i32;
        match plan.edge {
            Edge::Bottom => y = oy + dh as i32 - deep - mh as i32 - 6,
            Edge::Top => y = oy + deep + 6,
            Edge::Left => x = ox + deep + 6,
            Edge::Right => x = ox + dw as i32 - deep - mw as i32 - 6,
        }
        let x = x.clamp(0, (sw - mw as i32).max(0));
        let y = y.clamp(0, (sh - mh as i32).max(0));
        self.dock_menu_key = key.map(|(k, _)| k);
        self.show_menu(Menu { widget: Kind::Dock, tray: false, picker: false, out, x, y, out_of: from(oy + py as i32, y, mh) });
    }

    /// Right-click on launcher row `row` (launcher-surface point px, py):
    /// the app's menu — pin to the launcher or the dock, and its windows if it
    /// runs.
    pub(super) fn open_launcher_menu(&mut self, out: usize, row: usize, px: f64, py: f64) {
        let Some(id) = self.launcher.row_app_id(row) else { return };
        let Some(g) = self.outs.get(out).and_then(|o| o.launcher_geom) else { return };
        let pinned = self.dock.pinned.contains(&id);
        self.dock_menu_key = Some(id.clone());
        let dm = self.dock_menu(out);
        let (mw, mh) = size(&Content::Dock(&dm), self.fonts.as_ref().unwrap());
        let o = &self.outs[out];
        let sh = o.screen().1 as i32;
        let sw = o.screen_w as i32;
        // (The menu opens above the pointer.)
        let (ox, oy) = g.stand.origin((sw, sh));
        let x = (ox + px as i32 - NUDGE).clamp(0, (sw - mw as i32).max(0));
        let y = (oy + py as i32 - mh as i32 + NUDGE).clamp(0, (sh - mh as i32).max(0));
        let _ = pinned;
        self.dock_menu_key = Some(id);
        self.show_menu(Menu { widget: Kind::Dock, tray: false, picker: false, out, x, y, out_of: from(oy + py as i32, y, mh) });
    }

    /// The open (or opening) dock menu's subject on monitor `out`.
    fn dock_menu(&mut self, out: usize) -> DockMenu {
        let key = self.dock_menu_key.clone();
        let entry = key.as_ref().and_then(|k| self.dock_entries().into_iter().find(|e| e.key == *k));
        let app = key.as_ref().and_then(|k| self.dock_app(k));
        let launchable = app.is_some();
        let actions: Vec<String> = app.map(|a| a.actions.iter().map(|(n, _)| n.clone()).collect()).unwrap_or_default();
        let title = |id: &str| self.model.comp.windows.iter().find(|w| w.id == id).map(|w| w.title.clone()).unwrap_or_default();
        DockMenu {
            floats: self.backend.as_ref().is_none_or(|b| b.floats()),
            icon: key.is_some(),
            launchable,
            actions,
            more: self.dock_more.clone(),
            tall: self.outs.get(out).map_or(u32::MAX, |o| o.screen().1).max(400),
            pin: key.as_ref().filter(|k| super::dock::of_app(k)).map(|k| self.dock.pinned.contains(k)),
            shelved: key.as_ref().filter(|k| launchable && super::dock::of_app(k)).map(|k| self.launcher.pins.has(k)),
            look: self.dock_look(out),
            edge: self.dock_edge(out),
            mode: self.dock_mode(out),
            wins: entry.map(|e| e.windows.iter().map(|id| (id.clone(), title(id))).collect()).unwrap_or_default(),
            others: self.outs.iter().enumerate().filter(|(i, o)| *i != out && !o.name.is_empty()).map(|(_, o)| o.name.clone()).collect(),
        }
    }

    pub(super) fn menu_choose(&mut self, i: u8) {
        let Some(m) = self.menu else { return };
        if m.widget == Kind::Dock {
            use super::dock::{DockLook, Edge, Mode};
            use crate::services::compositor::WinAction;
            let dm = self.dock_menu(m.out);
            let c = choices(&Content::Dock(&dm)).get(i as usize).copied();
            let newest = dm.wins.first().map(|w| w.0.clone());
            // Then go to it (focus follows it to another monitor), unless
            // it's closing.
            let act = |me: &Self, id: Option<&String>, a: WinAction| {
                if let (Some(id), Some(b)) = (id, me.backend.as_ref()) {
                    let close = a == WinAction::Close;
                    b.window_action(id, a);
                    if !close {
                        b.go_to_window(id);
                    }
                }
            };
            let name = self.outs.get(m.out).map(|o| o.name.clone()).unwrap_or_default();
            match c {
                Some(Choice::DockPin) => {
                    if let Some(k) = self.dock_menu_key.clone() {
                        self.dock_pin_toggle(&k);
                    }
                }
                Some(Choice::LauncherPin) => {
                    if let Some(k) = self.dock_menu_key.clone() {
                        self.launcher_pin_toggle(&k);
                    }
                }
                Some(Choice::DockLook(l)) => self.set_dock_look(m.out, DockLook::ALL[l as usize]),
                Some(Choice::DockEdge(e)) => self.dock_set(|s| s.set_edge(&name, Edge::ALL[e as usize])),
                Some(Choice::DockMode(md)) => self.dock_set(|s| s.set_mode(&name, Mode::ALL[md as usize])),
                Some(Choice::DockHide) => self.set_dock_on(m.out, false),
                Some(Choice::DockWin(k)) => {
                    if let (Some(w), Some(b)) = (dm.wins.get(k as usize), self.backend.as_ref()) {
                        b.go_to_window(&w.0);
                    }
                }
                Some(Choice::NewWindow) => {
                    if let Some(app) = self.dock_menu_key.clone().and_then(|k| self.dock_app(&k)) {
                        self.spawn_app(&app, app.argv.clone());
                    }
                }
                Some(Choice::AppAction(k)) => {
                    if let Some(app) = self.dock_menu_key.clone().and_then(|k| self.dock_app(&k)) {
                        if let Some((_, argv)) = app.actions.get(k as usize).cloned() {
                            self.spawn_app(&app, argv);
                        }
                    }
                }
                Some(Choice::Tray(e)) => {
                    if let (Some(e), Some(t)) = (dm.more.entries.get(e as usize), self.tray.as_ref()) {
                        t.send(crate::services::tray::Cmd::MenuClick { key: dm.more.tray.clone(), id: e.id });
                    }
                }
                Some(Choice::Game(k)) => {
                    if let (Some(game), Some(app)) = (dm.more.games.get(k as usize), self.dock_menu_key.clone().and_then(|k| self.dock_app(&k))) {
                        let argv = app.argv.iter().cloned().chain([game.url()]).collect();
                        self.spawn_app(&app, argv);
                    }
                }
                Some(Choice::WinFullscreen) => act(self, newest.as_ref(), WinAction::Fullscreen),
                Some(Choice::WinFloat) => act(self, newest.as_ref(), WinAction::ToggleFloating),
                Some(Choice::WinMove(k)) => {
                    if let Some(o) = dm.others.get(k as usize) {
                        act(self, newest.as_ref(), WinAction::MoveToMonitor(o.clone()));
                    }
                }
                Some(Choice::WinClose) => act(self, newest.as_ref(), WinAction::Close),
                Some(Choice::WinCloseAll) => {
                    for w in &dm.wins {
                        act(self, Some(&w.0), WinAction::Close);
                    }
                }
                Some(Choice::Settings) => {
                    self.close_menu();
                    return self.toggle_settings();
                }
                _ => {}
            }
            self.close_menu();
            return;
        }
        if m.widget == Kind::Bar {
            match choices(&Content::Bar).get(i as usize) {
                Some(Choice::Look(l)) => {
                    // This monitor's look.
                    let (l, name) = (*l, self.outs.get(m.out).map(|o| o.name.clone()).unwrap_or_default());
                    self.bar_prefs.edit(&name, |b| b.look = Some(l));
                    self.redraw_all();
                }
                Some(Choice::Accent) => return self.open_picker(),
                Some(Choice::Settings) => {
                    self.close_menu();
                    self.toggle_settings();
                    return;
                }
                Some(Choice::AddWorkspaces) => {
                    let out = m.out;
                    self.close_menu();
                    self.add_workspaces(out);
                    return;
                }
                Some(Choice::AddBackdrop) => {
                    let out = m.out;
                    self.close_menu();
                    self.add_backdrop(out);
                    return;
                }
                Some(Choice::Wallpapers) => {
                    let out = m.out;
                    self.close_menu();
                    self.toggle_carousel(out);
                    return;
                }
                _ => {}
            }
            self.close_menu();
            return;
        }
        if m.tray {
            if let Some((key, entries)) = self.tray_menu.as_ref() {
                if let Some(Choice::Tray(e)) = choices(&Content::Tray(entries)).get(i as usize) {
                    let (key, id) = (key.clone(), entries[*e as usize].id);
                    if let Some(t) = self.tray.as_ref() {
                        t.send(crate::services::tray::Cmd::MenuClick { key, id });
                    }
                }
            }
            self.close_menu();
            return;
        }
        let out = m.out;
        let Some(w) = self.widgets.get(m.widget, &self.outs[out].name).cloned() else { return };
        let Some(c) = choices(&Content::Widget(m.widget, &w)).get(i as usize).copied() else { return };
        let wk = m.widget;
        match c {
            Choice::Lock => {
                // (A group locks as one.)
                let locked = !w.locked;
                for k in self.group_members(wk, out) {
                    self.edit_widget(k, out, |w| w.locked = locked);
                }
            }
            Choice::Blur => {
                let on = !w.blurred();
                self.edit_widget(wk, out, |w| w.blur = Some(on))
            }
            Choice::Group => {
                if w.group.is_some() {
                    self.ungroup(wk, out);
                } else {
                    self.group_with_neighbours(wk, out);
                }
            }
            Choice::OnTop => self.edit_widget(wk, out, |w| w.top = true),
            Choice::Behind => self.edit_widget(wk, out, |w| w.top = false),
            Choice::Place(p) => self.place_preset(wk, out, p),
            Choice::Style(s) => self.edit_widget(wk, out, |w| w.style = s),
            Choice::Look(l) => self.edit_widget(wk, out, |w| w.look = l),
            Choice::Border => {
                let on = !w.border;
                self.edit_widget(wk, out, |w| w.border = on)
            }
            Choice::Shadow => {
                let on = !w.shadow;
                self.edit_widget(wk, out, |w| w.shadow = on)
            }
            Choice::TextShadow => {
                let Kind::W(k) = wk else { return };
                let on = !w.text_shadow.unwrap_or(text_shadow_auto(k, &w));
                // (Drawn apart from the items: forget the frame, or "nothing
                // changed" would skip the redraw.)
                for o in &mut self.outs {
                    o.drop_mut(wk).surf.prev_items.clear();
                }
                self.edit_widget(wk, out, |w| w.text_shadow = Some(on))
            }
            Choice::Mirror => self.toggle_mirror(wk, out),
            Choice::Accent => return self.open_picker(), // stays open as the picker
            Choice::ResetSize => {
                let name = self.outs[out].name.clone();
                if let Some(v) = self.widgets.get_mut(wk, &name) {
                    v.scale = 1.0;
                    v.size = None;
                }
                self.widgets.save();
                self.outs[out].drop_mut(wk).surf.change = Change::Full;
            }
            Choice::LookAll => {
                // This applet's whole style on every applet: background,
                // blur, border, shadows (so their edges match).
                let src = w.clone();
                for w in self.widgets.0.values_mut().chain(self.widgets.1.values_mut()) {
                    w.look = src.look;
                    w.border = src.border;
                    w.shadow = src.shadow;
                    w.text_shadow = src.text_shadow;
                    w.blur = src.blur;
                }
                self.widgets.save();
                for o in &mut self.outs {
                    for k in W::ALL {
                        let d = o.drop_mut(Kind::W(k));
                        d.surf.prev_items.clear();
                        d.surf.change = Change::Full;
                    }
                }
            }
            Choice::Close => self.reattach(wk, out),
            Choice::Tray(_) | Choice::Wallpapers | Choice::AddBackdrop | Choice::AddWorkspaces | Choice::Settings => {}
            Choice::LauncherPin | Choice::DockPin | Choice::DockLook(_) | Choice::Game(_) | Choice::DockEdge(_) | Choice::DockMode(_) | Choice::DockHide => {}
            Choice::DockWin(_) | Choice::NewWindow | Choice::AppAction(_) | Choice::WinFullscreen | Choice::WinFloat | Choice::WinMove(_) | Choice::WinClose | Choice::WinCloseAll => {}
        }
        self.close_menu();
    }

    pub(super) fn render_menu(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let menu = self.menu.filter(|m| m.out == i);
        let widget = menu.filter(|m| !m.tray).and_then(|m| self.widgets.get(m.widget, &self.outs[m.out].name).cloned());
        let tray = menu.filter(|m| m.tray).and_then(|_| self.tray_menu.clone());
        let shown = menu.filter(|m| m.widget == Kind::Bar || m.widget == Kind::Dock || widget.is_some() || tray.is_some());
        let dock_menu = self.dock_menu(i);
        let Some(m) = shown else {
            if self.menu_going(i, qh) {
                return;
            }
            let d = self.outs[i].drop_mut(Kind::Menu);
            if d.drawn_h.is_some() {
                d.surf.unmap();
                d.drawn_h = None;
                d.pos = None;
                d.geom = None;
            }
            d.surf.change = Change::Nothing;
            return;
        };
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        let content = match (&widget, &tray) {
            _ if m.widget == Kind::Bar => Content::Bar,
            _ if m.widget == Kind::Dock => Content::Dock(&dock_menu),
            (Some(w), _) => Content::Widget(m.widget, w),
            (_, Some((_, entries))) => Content::Tray(entries),
            _ => return,
        };
        let (mw, mh) = if m.picker { (super::picker::W, super::picker::H) } else { size(&content, self.fonts.as_ref().unwrap()) };
        // Shadows on: room around the menu for its shadow. The surface opens
        // that much up-left (so the menu itself stays where it was asked
        // for) — except against the screen's top / left edge, where the
        // content moves in instead.
        let room = if N::shadows() { crate::ui::render::deco::SHADOW_MARGIN as i32 } else { 0 };
        let (mx, my) = ((m.x - room).max(0), (m.y - room).max(0));
        let (dx, dy) = ((m.x - mx) as u32, (m.y - my) as u32);
        let (sw_, sh_) = (mw + dx + room as u32, mh + dy + room as u32);
        let pick = self.pick;
        let wall_opts = self.wall_accent_options(i);
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        let AppState { fonts, outs, drop_hover_target, .. } = self;
        let Some(fonts) = fonts.as_ref() else { return };
        let d = outs[i].drop_mut(Kind::Menu);
        // Another than the one that is there, elsewhere: that goes first, or
        // it would show where this one is to be until this one is drawn.
        if d.pos.is_none() && d.drawn_h.is_some() {
            d.surf.unmap();
            (d.drawn_h, d.geom) = (None, None);
        }
        if d.surf.surface.is_none() {
            let id = sid(i, Kind::Menu);
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Overlay, "xiq-menu".into(), qh, id);
            surface.set_buffer_scale(1);
            d.surf.surface = Some(surface);
            d.surf.layer = Some(layer);
        }
        if d.pos != Some((m.x, m.y)) || d.geom.map(|g| (g.w, g.h)) != Some((sw_, sh_)) {
            if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                layer.set_layer(Layer::Overlay);
                layer.set_anchor(Anchor::Top | Anchor::Left);
                layer.set_exclusive_zone(-1); // ignore reserved space (bar / dock): stay on the screen edge
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                layer.set_size(crate::app::up(sw_, d.surf.sc()), crate::app::up(sh_, d.surf.sc()));
                layer.set_margin(crate::app::upi(my, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(mx, d.surf.sc()));
                surface.commit();
            }
            d.pos = Some((m.x, m.y));
            d.geom = Some(crate::bar::nowplaying::Geom { margin_left: 0, top: 0, past: 0, w: sw_, h: sh_, body_w: mw });
        }
        if d.surf.request_map() {
            return;
        }
        let hover = drop_hover_target.filter(|t| matches!(t, Target::MenuRow(_)));
        let (mut items, hits) = if m.picker {
            super::picker::layout(&pick, *drop_hover_target, fonts, &wall_opts.0, wall_opts.1)
        } else {
            layout(&content, hover, fonts)
        };
        crate::ui::scene::translate_items(&mut items, dx, dy);
        let shift = |r: Rect| Rect::new(r.x + dx, r.y + dy, r.w, r.h);
        d.hits = hits.into_iter().map(|h| Hit { area: shift(h.area), track: shift(h.track), target: h.target }).collect();
        self.menu_open(super::fold::Shown { out: i, items, card: Rect::new(dx, dy, mw, mh), out_of: m.out_of }, qh);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_widget_choice_lands_on_its_row() {
        let mut app = AppState { runner: None, ..Default::default() };
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        let mut o = Out::new(<wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade()));
        o.name = "A".into();
        app.outs.push(o);
        for k in W::ALL {
            let wk = Kind::W(k);
            let w = Widget { output: "A".into(), x: 0, y: 0, locked: false, top: false, style: 0, look: 0, mirror: false, scale: 1.0, size: None, border: true, shadow: false, text_shadow: None, group: None, blur: None };
            app.widgets.0.insert((k, "A".into()), w.clone());
            let i = choices(&Content::Widget(wk, &w)).iter().position(|c| *c == Choice::Border).unwrap();
            app.menu = Some(Menu { widget: wk, tray: false, picker: false, out: 0, x: 0, y: 0, out_of: 0 });
            app.menu_choose(i as u8);
            assert_eq!(app.widgets.get(wk, "A").map(|w| w.border), Some(false), "{k:?}: no border");
        }
    }

    #[test]
    fn a_window_is_offered_floating_only_where_windows_float() {
        let offered = |floats| {
            let dm = DockMenu {
                floats,
                icon: true,
                launchable: false,
                actions: Vec::new(),
                more: Default::default(),
                tall: 1080,
                pin: None,
                shelved: None,
                look: Default::default(),
                edge: super::super::dock::Edge::Bottom,
                mode: super::super::dock::Mode::ALL[0],
                wins: vec![("1".into(), "one".into())],
                others: Vec::new(),
            };
            choices(&Content::Dock(&dm))
        };
        assert!(offered(true).contains(&Choice::WinFloat));
        let without = offered(false);
        assert!(without.contains(&Choice::WinFullscreen) && !without.contains(&Choice::WinFloat));
    }

    /// `XIQ_PREVIEW=/x.ppm XIQ_PINS=foot.desktop,mpv.desktop cargo test pinning_preview -- --ignored`:
    /// the launcher with this computer's apps, the last of those about to be
    /// pinned to it (its menu shows if it is among the first by name), all of
    /// them pinned, and something typed.
    #[test]
    #[ignore]
    fn pinning_preview() {
        use crate::launcher::{icons::Icons, view, Key, Launcher, Mode};
        let (Ok(to), Ok(pins)) = (std::env::var("XIQ_PREVIEW"), std::env::var("XIQ_PINS")) else { return };
        crate::config::accents::of_preview();
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let mut icons = Icons::spawn(22).unwrap();
        let pins: Vec<&str> = pins.split(',').collect();
        let (w, h) = (960, 760);
        let mut fb = crate::ui::render::fb::Framebuf::new(3 * w, h);
        let panels = crate::app::stand::Panels { apps: crate::app::stand::Apps::Icons, power: true, ..Default::default() };
        for (k, n) in [pins.len() - 1, pins.len(), pins.len()].into_iter().enumerate() {
            let mut l = Launcher::default();
            pins[..n].iter().for_each(|id| l.pins.toggle(id));
            l.open(Mode::Apps, Vec::new(), "xic");
            let g = view::Geom::for_screen((w, h), &panels, l.pinned());
            g.fit(&mut l);
            l.rebuild();
            match k {
                0 => l.sel = (0..l.rows.len()).find(|i| l.row_app_id(*i).as_deref() == Some(pins[n])).unwrap(),
                2 => drop(l.key(Key::Text("s".into()))),
                _ => {}
            }
            let a = view::Anim { ext: 1.0, body_h: g.body_h(&l), sel: l.sel as f32 };
            let px = g.icon(&l);
            let mut drawn = (Vec::new(), Vec::new());
            // (Until each icon was looked for, which takes a while the first time.)
            for _ in 0..100 {
                let mut there = true;
                drawn = view::items(&g, &l, &a, &fonts, |name| {
                    let found = icons.get_px(name, px);
                    there &= found.is_some() || name.is_empty() || icons.cache.contains_key(&format!("{name}@{px}"));
                    found
                });
                if there {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                icons.take();
            }
            let (mut out, hits) = drawn;
            out.extend(view::power(&g, &l, &a, &fonts, None, None).0);
            if let Some(at) = hits.iter().find(|x| k == 0 && x.target == Target::LauncherRow(l.sel as u16)) {
                let mut app = crate::app::input::tests::two_monitors(crate::app::STYLE_FULL, 0);
                (app.dock_apps, app.dock_scan, app.dock_menu_key) = (crate::launcher::desktop::scan(), Some(Instant::now()), Some(pins[n].into()));
                let dm = app.dock_menu(0);
                let c = Content::Dock(&dm);
                let row = choices(&c).iter().position(|c| *c == Choice::LauncherPin).unwrap();
                let (mut menu, _) = layout(&c, Some(Target::MenuRow(row as u8)), &fonts);
                crate::ui::scene::translate_items(&mut menu, at.area.x + at.area.w / 2, at.area.y + at.area.h / 2);
                out.extend(menu);
            }
            let at = g.stand.origin((w as i32, h as i32));
            crate::ui::scene::translate_items(&mut out, (at.0 + (k as u32 * w) as i32).max(0) as u32, at.1.max(0) as u32);
            if k == 0 {
                fb.view().fill(0xFF_50_60_70);
            }
            crate::ui::scene::CpuRenderer::new(&fonts).render(&out, &mut fb.view());
        }
        fb.save_ppm(&to);
    }

    #[test]
    fn an_app_is_pinned_to_the_launcher_and_to_the_dock_apart() {
        let mut app = crate::app::input::tests::two_monitors(crate::app::STYLE_FULL, 0);
        app.dock_apps = vec![crate::launcher::desktop::App { id: "foot.desktop".into(), name: "foot".into(), ..Default::default() }];
        app.dock_scan = Some(Instant::now());
        app.dock.pinned = vec!["foot.desktop".into()];
        let choose = |app: &mut AppState, c: Choice| {
            app.dock_menu_key = Some("foot.desktop".into());
            app.menu = Some(Menu { widget: Kind::Dock, tray: false, picker: false, out: 0, x: 0, y: 0, out_of: 0 });
            let dm = app.dock_menu(0);
            let i = choices(&Content::Dock(&dm)).iter().position(|o| *o == c).unwrap();
            let said = label(&Content::Dock(&dm), c).0;
            app.menu_choose(i as u8);
            (said, app.launcher.pins.has("foot.desktop"), app.dock.pinned.len())
        };
        assert_eq!(choose(&mut app, Choice::LauncherPin), ("Pin to launcher".into(), true, 1));
        assert_eq!(choose(&mut app, Choice::DockPin), ("Unpin from dock".into(), true, 0));
        assert_eq!(choose(&mut app, Choice::LauncherPin), ("Unpin from launcher".into(), false, 0));
        // The dock's own menu is about no app.
        app.dock_menu_key = None;
        assert!(!choices(&Content::Dock(&app.dock_menu(0))).contains(&Choice::LauncherPin));
    }

    #[test]
    fn every_choice_has_a_row_target() {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
        let fonts = FontSet::new(p(), p());
        let w = Widget { output: "A".into(), x: 0, y: 0, locked: true, top: false, style: 2, look: 1, mirror: false, scale: 1.5, size: None, border: true, shadow: false, text_shadow: None, group: None, blur: None };
        for k in [Kind::W(W::Np), Kind::W(W::Cal), Kind::W(W::Stats)] {
            let c = Content::Widget(k, &w);
            let (_, hits) = layout(&c, None, &fonts);
            assert_eq!(hits.len(), choices(&c).len());
            assert_eq!(choices(&c).last(), Some(&Choice::Close));
            assert!(hits.iter().all(|h| h.area.bottom() <= size(&c, &fonts).1));
        }
        assert!(choices(&Content::Widget(Kind::W(W::Np), &w)).contains(&Choice::Style(4)));
        let cal = choices(&Content::Widget(Kind::W(W::Cal), &w));
        assert!(cal.contains(&Choice::Style(1)) && !cal.contains(&Choice::Style(2)), "the calendar's two designs");
        assert!(cal.contains(&Choice::Mirror));
        // A tray menu: separators and submenu headings aren't clickable,
        // disabled entries neither.
        use crate::services::tray::MenuEntry;
        let e = |id, label: &str| MenuEntry { id, label: label.into(), enabled: true, separator: false, check: None, depth: 0, submenu: false };
        let entries = vec![
            e(1, "Show"),
            MenuEntry { separator: true, ..e(2, "") },
            MenuEntry { submenu: true, ..e(3, "Status") },
            MenuEntry { depth: 1, check: Some(true), ..e(4, "Online") },
            MenuEntry { enabled: false, ..e(5, "Muted") },
            e(6, "Quit"),
        ];
        let c = Content::Tray(&entries);
        assert_eq!(choices(&c).len(), 4);
        let (_, hits) = layout(&c, None, &fonts);
        assert_eq!(hits.len(), 3, "disabled entry has no target");
    }
}
