//! The classic bars (Settings → Bar → Style): a full-width strip along the
//! top edge, or a floating rounded one inset from it. Unlike the notch they
//! are always there (reserving their space) and show what a desktop bar is
//! expected to: workspaces and the focused window on the left, the song and
//! the clock in the middle, and on the right the tray, volume, brightness
//! (with a backlight), the network, the battery (a laptop's own, never a
//! mouse's) and the system panel's dot.
//!
//! Pure: the display list and where things are. `app` presents it; the
//! panels (now playing, calendar, system) hang from its bottom edge at
//! `N::BAR_H`, as they do from the notch.

use crate::bar::notch::{fade, mix, recorded_w, Look};
use crate::bar::syspanel::TrayIcon;
use crate::config as N;
use crate::model::{BarModel, Target};
use crate::services::sys::Stats;
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};

/// The floating bar lines up with the windows: inset from the screen's
/// sides and top by the compositor's gaps, its corners as round as theirs
/// (its bottom edge stays at `N::BAR_H`, where the panels hang — so with
/// reserved space the windows start one gap below it). Read from the
/// compositor's config by [`refresh_gaps`].
static GAP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(6);
static RADIUS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(14);
/// At most this inset (the bar keeps some height).
const GAP_MAX: u32 = 14;

/// The floating bar's gap and corner radius now.
pub fn gaps() -> (u32, u32) {
    (GAP.load(std::sync::atomic::Ordering::Relaxed), RADIUS.load(std::sync::atomic::Ordering::Relaxed))
}

/// niri's `layout { gaps N }` and windows' `geometry-corner-radius N`.
pub fn parse_niri(cfg: &str) -> (Option<f32>, Option<f32>) {
    let num = |l: &str, key: &str| -> Option<f32> {
        let rest = l.trim().strip_prefix(key)?;
        rest.split(|c: char| c.is_whitespace() || c == ';').find(|t| !t.is_empty())?.parse().ok()
    };
    let (mut gaps, mut radius, mut depth, mut in_layout) = (None, None, 0i32, false);
    for line in cfg.lines() {
        let l = line.split("//").next().unwrap_or("");
        if depth == 0 && l.trim_start().starts_with("layout") {
            in_layout = true;
        }
        if in_layout && depth == 1 && gaps.is_none() {
            gaps = num(l, "gaps");
        }
        if radius.is_none() {
            radius = num(l, "geometry-corner-radius");
        }
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
        if depth <= 0 {
            in_layout = false;
            depth = 0;
        }
    }
    (gaps, radius)
}

/// Re-read the compositor's gaps and window rounding (niri's config, or
/// Hyprland's `gaps_out` / `rounding`). True if they changed.
pub fn refresh_gaps() -> bool {
    let (mut g, mut r) = (None, None);
    if std::env::var_os("NIRI_SOCKET").is_some() {
        if let Some(home) = std::env::var_os("HOME") {
            let cfg = std::env::var_os("NIRI_CONFIG")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from(home).join(".config/niri/config.kdl"));
            (g, r) = parse_niri(&std::fs::read_to_string(cfg).unwrap_or_default());
        }
    } else if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let opt = |o: &str| -> Option<serde_json::Value> {
            let out = std::process::Command::new("hyprctl").args(["getoption", o, "-j"]).stderr(std::process::Stdio::null()).output().ok()?;
            serde_json::from_slice(&out.stdout).ok()
        };
        // gaps_out: "top right bottom left" (the top one), or an int.
        g = opt("general:gaps_out").and_then(|v| {
            v["custom"].as_str().and_then(|s| s.split_whitespace().next()?.parse().ok()).or_else(|| v["int"].as_f64().map(|x| x as f32))
        });
        r = opt("decoration:rounding").and_then(|v| v["int"].as_f64()).map(|x| x as f32);
    }
    let gap = g.map_or(6, |g| (g.round().max(0.0) as u32).min(GAP_MAX));
    let radius = r.map_or(14, |r| r.round().max(0.0) as u32);
    let changed = gaps() != (gap, radius);
    GAP.store(gap, std::sync::atomic::Ordering::Relaxed);
    RADIUS.store(radius, std::sync::atomic::Ordering::Relaxed);
    changed
}
/// Content padding from the bar's ends, and between groups on the right.
const PAD: u32 = 16;
const GROUP_GAP: u32 = 18;
const ICON: u32 = 16;
const CLOCK_SIZE: f32 = 15.0;
const TEXT: f32 = 12.0;
const CLOCK_GAP: u32 = 12;
/// Longest the song / window title gets.
const SONG_MAX: u32 = 300;
const TITLE_MAX: u32 = 420;
/// The battery glyph: body and its nub.
const BAT_W: u32 = 22;
const BAT_H: u32 = 11;

/// The bar's own rectangle on a surface `w` wide, and its corner radius.
pub fn frame(style: u8, w: u32) -> (Rect, f32) {
    if style == crate::app::STYLE_FLOAT {
        let (g, r) = gaps();
        let h = N::BAR_H - g;
        (Rect::new(g, g, w.saturating_sub(2 * g), h), (r as f32).min(h as f32 / 2.0))
    } else {
        (Rect::new(0, 0, w, N::BAR_H), 0.0)
    }
}

/// The clock and date in the middle: their width.
pub fn center_w(model: &BarModel, clock: bool, fonts: &FontSet) -> u32 {
    let date = fonts.measure(Family::Sans, &model.date, N::DATE_SIZE, N::DATE_TRACK);
    let clock = if clock { fonts.measure(Family::Mono, &model.clock, CLOCK_SIZE, 0.0) + CLOCK_GAP } else { 0 };
    clock + date + recorded_w(model, fonts)
}

/// How the machine is online (from the default route's interface).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    Offline,
    Wired,
    Wifi,
}

pub fn net_kind(route: &str) -> Net {
    if route.is_empty() {
        Net::Offline
    } else if std::path::Path::new("/sys/class/net").join(route).join("wireless").exists() || route.starts_with("wl") {
        Net::Wifi
    } else {
        Net::Wired
    }
}

/// Everything the bar shows.
pub struct View<'a> {
    pub model: &'a BarModel,
    pub look: &'a Look<'a>,
    pub output: &'a str,
    pub style: u8,
    pub clock: bool,
    /// The song and how far it has faded in (None: no song shown).
    pub song: Option<(&'a str, f32)>,
    /// The focused window's title (on the monitor with focus only).
    pub title: Option<&'a str>,
    pub tray: &'a [TrayIcon],
    pub stats: &'a Stats,
    pub net: Net,
}

/// The laid-out bar.
pub struct Laid {
    pub items: Vec<Item>,
    /// The bar's background shape (decorated and frosted).
    pub shape: Item,
    /// Where the song is: hovering it opens the now-playing panel.
    pub np_zone: Option<Rect>,
}

fn text(rect: Rect, s: String, color: [u8; 4], size: f32, family: Family, tracking: f32, tag: Option<Target>) -> Item {
    Item::Text { rect, text: s, color, size, family, tracking, halign: HAlign::Left, valign: Align::Center, clip: false, tag }
}

fn panel(rect: Rect, color: Option<[u8; 4]>, radius: f32, tag: Option<Target>) -> Item {
    let mut style = Style::default().radius(radius);
    style.bg = color;
    Item::Panel { rect, style, tag }
}

/// A level: its track (the pointer target) and fill.
fn level(out: &mut Vec<Item>, x: u32, cy: u32, frac: f32, fill: [u8; 4], track: [u8; 4], target: Target) {
    let y = cy - N::WS_H / 2;
    let r = (N::WS_H / 2) as f32;
    out.push(panel(Rect::new(x, y, N::LVL_W, N::WS_H), Some(track), r, Some(target)));
    let fw = ((N::LVL_W as f32 * frac.clamp(0.0, 1.0)) as u32).min(N::LVL_W);
    if fw > 0 {
        out.push(panel(Rect::new(x, y, fw, N::WS_H), Some(fill), r, None));
    }
}

pub fn layout(v: &View, w: u32, fonts: &FontSet) -> Laid {
    let (bar, radius) = frame(v.style, w);
    let a = v.look.alpha;
    let mut items = Vec::new();
    let shape = panel(bar, Some(N::bar_bg()), radius, None);
    items.push(shape.clone());
    let cy = bar.y + bar.h / 2;
    let row = |x: u32, w: u32| Rect::new(x, bar.y, w, bar.h);

    // ---- middle: the clock and date (hovering them opens the calendar).
    let cw = center_w(v.model, v.clock, fonts);
    let cx0 = (w / 2).saturating_sub(cw / 2);
    let date_tag = N::CALENDAR.then_some(Target::Date);
    let mut x = cx0;
    if v.clock {
        let clock_w = fonts.measure(Family::Mono, &v.model.clock, CLOCK_SIZE, 0.0);
        items.push(text(row(x, clock_w + 2), v.model.clock.clone(), fade(N::fg(), a), CLOCK_SIZE, Family::Mono, 0.0, date_tag));
        x += clock_w + CLOCK_GAP;
    }
    let date_w = fonts.measure(Family::Sans, &v.model.date, N::DATE_SIZE, N::DATE_TRACK);
    items.push(text(row(x, date_w + 2), v.model.date.clone(), fade(N::dim(), a), N::DATE_SIZE, Family::Sans, N::DATE_TRACK, date_tag));

    if let Some(told) = &v.model.recording {
        use crate::bar::notch::{REC_DOT, REC_GAP};
        let left = x + date_w + REC_GAP * 2;
        let tag = Some(Target::Recording);
        let told_w = fonts.measure(Family::Mono, told, 13.0, 0.0);
        items.push(panel(row(left - REC_GAP, REC_DOT + told_w + REC_GAP * 3), None, 0.0, tag));
        items.push(panel(Rect::new(left, cy - REC_DOT / 2, REC_DOT, REC_DOT), Some(fade(N::RECORDING, a)), REC_DOT as f32 / 2.0, tag));
        items.push(text(row(left + REC_DOT + REC_GAP, told_w + 2), told.clone(), fade(N::fg(), a), 13.0, Family::Mono, 0.0, tag));
    }

    // ---- left: this monitor's workspace dots (the accent pill slides over
    // them: `app` adds it), then the focused window's title.
    let mut lx = bar.x + PAD;
    for ws in v.model.comp.on_output_named(v.output) {
        let (act, hov) = v.look.ws.get(&ws.id).map(|w| (w.active.value(), w.hover.value())).unwrap_or((ws.active as u8 as f32, 0.0));
        let dw = (N::WS_DOT as f32 + (N::WS_ACTIVE - N::WS_DOT) as f32 * act).round() as u32;
        let color = if ws.urgent { N::ERROR } else { mix(N::dot(), N::HOVER, hov) };
        items.push(panel(Rect::new(lx, cy - N::WS_H / 2, dw, N::WS_H), Some(fade(color, a)), (N::WS_H / 2) as f32, Some(Target::Workspace(ws.id))));
        lx += dw + N::WS_GAP;
    }
    let left_end = lx;

    // ---- right, from the end inward: sys dot, battery, network,
    // brightness, volume, tray.
    let mut rx = bar.right().saturating_sub(PAD);
    // The system panel's dot (hovering it, the battery or the network opens
    // the panel: Wi-Fi, Bluetooth, audio devices, power).
    rx -= N::SYS_DOT;
    items.push(panel(
        Rect::new(rx, cy - N::SYS_DOT / 2, N::SYS_DOT, N::SYS_DOT),
        Some(fade(mix(N::dot(), N::accent(), v.look.sys), a)),
        (N::SYS_DOT / 2) as f32,
        Some(Target::SysDot),
    ));
    if let Some((charge, charging)) = v.stats.battery {
        let pct = format!("{}%", (charge * 100.0).round() as u32);
        let tw = fonts.measure(Family::Sans, &pct, TEXT, 0.0);
        rx -= GROUP_GAP + tw;
        items.push(text(row(rx, tw + 2), pct, fade(N::fg(), a), TEXT, Family::Sans, 0.0, Some(Target::SysDot)));
        rx -= 5 + BAT_W + 2;
        let by = cy - BAT_H / 2;
        // Body, the charge inside it, and the nub on its right.
        items.push(panel(Rect::new(rx, by, BAT_W, BAT_H), Some(fade(N::dot(), a)), 3.0, None));
        let low = charge < 0.15 && !charging;
        let fill = if low { N::ERROR } else { N::fg() };
        let fw = ((BAT_W - 4) as f32 * charge.clamp(0.0, 1.0)).round() as u32;
        if fw > 0 {
            items.push(panel(Rect::new(rx + 2, by + 2, fw, BAT_H - 4), Some(fade(fill, a)), 1.5, None));
        }
        items.push(panel(Rect::new(rx + BAT_W, cy - 3, 2, 6), Some(fade(N::dot(), a)), 1.0, None));
        if charging {
            rx -= 4 + 12;
            items.push(Item::Icon { rect: Rect::new(rx, cy - 6, 12, 12), icon: Icon::Bolt, color: fade(N::accent(), a) });
        }
    }
    {
        rx -= GROUP_GAP + ICON;
        let (icon, color) = match v.net {
            Net::Wifi => (Icon::Wifi, N::fg()),
            Net::Wired => (Icon::Ethernet, N::fg()),
            Net::Offline => (Icon::Wifi, N::dot()),
        };
        let r = Rect::new(rx, cy - ICON / 2, ICON, ICON);
        items.push(Item::Icon { rect: r, icon, color: fade(color, a) });
        items.push(panel(r, None, 0.0, Some(Target::SysDot)));
    }
    if v.model.has_backlight {
        rx -= GROUP_GAP + N::LVL_W;
        let fill = fade(mix(N::accent(), N::NIGHT_TINT, v.look.night), a);
        level(&mut items, rx, cy, v.look.bright, fill, fade(N::dot(), a), Target::Brightness);
        rx -= 8 + ICON;
        items.push(Item::Icon { rect: Rect::new(rx, cy - ICON / 2, ICON, ICON), icon: Icon::Sun, color: fade(N::fg(), a) });
    }
    {
        rx -= GROUP_GAP + N::LVL_W;
        // Muted: the level stays, red (so "muted" and "0%" differ).
        let fill = fade(mix(N::accent(), N::ERROR, v.look.mute), a);
        level(&mut items, rx, cy, v.look.vol, fill, fade(N::dot(), a), Target::Volume);
        rx -= 8 + ICON;
        let icon = if v.model.muted { Icon::SpeakerMuted } else { Icon::Speaker };
        items.push(Item::Icon { rect: Rect::new(rx, cy - ICON / 2, ICON, ICON), icon, color: fade(N::fg(), a) });
    }
    if !v.tray.is_empty() {
        let ic = crate::services::tray::ICON;
        rx -= GROUP_GAP - 10;
        for (i, t) in v.tray.iter().enumerate().rev() {
            if rx < cx0 + cw + 40 + ic {
                break; // no room left beside the clock
            }
            rx -= 10 + ic;
            let r = Rect::new(rx, cy - ic / 2, ic, ic);
            match &t.px {
                Some(px) => items.push(Item::Image { rect: r, radius: 0.0, px: px.clone() }),
                None => items.push(Item::Pill { x: (rx + ic / 2 - 4) as f32, y: (cy - 4) as f32, w: 8.0, h: 8.0, color: fade(N::dim(), a) }),
            }
            items.push(panel(r, None, 0.0, Some(Target::Tray(i as u8))));
        }
    }

    // ---- the song, left of the clock (hovering it opens now playing).
    let mut np_zone = None;
    let left_limit = left_end + 24;
    let mut right_limit = cx0;
    if let Some((song, shown)) = v.song.filter(|(s, f)| !s.is_empty() && *f > 0.01) {
        let right = cx0.saturating_sub(24);
        let room = right.saturating_sub(left_limit).min(SONG_MAX);
        if room > 60 {
            let s = fonts.elide(Family::Sans, song, TEXT, room);
            let sw = fonts.measure(Family::Sans, &s, TEXT, 0.0).min(room);
            let r = row(right - sw, sw + 2);
            items.push(text(r, s, fade(N::dim(), a * shown.clamp(0.0, 1.0)), TEXT, Family::Sans, 0.0, None));
            np_zone = Some(Rect::new(r.x.saturating_sub(8), 0, r.w + 16, N::BAR_H));
            // (The title stops short of the song.)
            right_limit = r.x;
        }
    }
    let title_room = right_limit.saturating_sub(24).saturating_sub(left_limit);
    push_title(&mut items, v, fonts, left_limit, title_room, &row, a);
    Laid { items, shape, np_zone }
}

fn push_title(items: &mut Vec<Item>, v: &View, fonts: &FontSet, x: u32, room: u32, row: &dyn Fn(u32, u32) -> Rect, a: f32) {
    let Some(title) = v.title.filter(|t| !t.is_empty()) else { return };
    let room = room.min(TITLE_MAX);
    if room < 60 {
        return;
    }
    let s = fonts.elide(Family::Sans, title, TEXT, room);
    items.push(text(row(x, room), s, fade(N::dim(), a), TEXT, Family::Sans, 0.0, None));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::notch::WsAnim;

    fn fonts() -> FontSet {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).or_else(|_| crate::ui::render::font::Painter::new(N::MONO_FONTS[2])).unwrap();
        FontSet::new(p(), p())
    }

    fn laid(stats: &Stats, has_backlight: bool, tray: &[TrayIcon], style: u8) -> Laid {
        let model = BarModel { clock: "21:30".into(), date: "WED · NOV 25".into(), has_backlight, vol: 0.5, ..Default::default() };
        let ws: std::collections::HashMap<i64, WsAnim> = Default::default();
        let look = Look { alpha: 1.0, ws: &ws, vol: 0.5, bright: 0.7, mute: 0.0, night: 0.0, sys: 0.0 };
        let v = View { model: &model, look: &look, output: "A", style, clock: true, song: Some(("Artist — Song", 1.0)), title: Some("a window"), tray, stats, net: Net::Wired };
        layout(&v, 1920, &fonts())
    }

    fn tagged(l: &Laid, t: Target) -> usize {
        l.items.iter().filter(|it| matches!(it, Item::Panel { tag: Some(x), .. } | Item::Text { tag: Some(x), .. } if *x == t)).count()
    }

    #[test]
    fn reads_niris_gaps_and_rounding() {
        let cfg = "input { gaps 99 }\nlayout {\n    // gaps 7\n    gaps 4\n    focus-ring { width 1 }\n}\nwindow-rule {\n    geometry-corner-radius 20\n}\n";
        assert_eq!(parse_niri(cfg), (Some(4.0), Some(20.0)));
        assert_eq!(parse_niri("layout { }"), (None, None));
    }

    #[test]
    fn desktop_has_no_battery_or_brightness() {
        let l = laid(&Stats::default(), false, &[], crate::app::STYLE_FULL);
        assert_eq!(tagged(&l, Target::Brightness), 0, "no backlight: no brightness");
        assert!(!l.items.iter().any(|it| matches!(it, Item::Text { text, .. } if text.ends_with('%'))), "no battery");
        assert_eq!(tagged(&l, Target::Volume), 1, "volume always");
    }

    #[test]
    fn laptop_shows_battery_and_brightness() {
        let stats = Stats { battery: Some((0.84, true)), ..Default::default() };
        let l = laid(&stats, true, &[], crate::app::STYLE_FULL);
        assert_eq!(tagged(&l, Target::Brightness), 1);
        assert!(l.items.iter().any(|it| matches!(it, Item::Text { text, .. } if text == "84%")));
        assert!(l.items.iter().any(|it| matches!(it, Item::Icon { icon: Icon::Bolt, .. })), "charging bolt");
    }

    #[test]
    fn tray_icons_are_targets_and_nothing_overlaps_the_clock() {
        let tray = vec![TrayIcon { px: None, title: "a".into() }, TrayIcon { px: None, title: "b".into() }];
        let l = laid(&Stats::default(), false, &tray, crate::app::STYLE_FLOAT);
        assert_eq!(tagged(&l, Target::Tray(0)) + tagged(&l, Target::Tray(1)), 2);
        let clock = l.items.iter().find_map(|it| match it { Item::Text { rect, text, .. } if text == "21:30" => Some(*rect), _ => None }).unwrap();
        for it in &l.items {
            if let Item::Panel { rect, tag: Some(Target::Tray(_)), .. } = it {
                assert!(rect.x > clock.right(), "tray right of the clock");
            }
        }
        let (bar, _) = frame(crate::app::STYLE_FLOAT, 1920);
        assert_eq!(bar.bottom(), N::BAR_H, "the panels hang from the floating bar's bottom edge too");
    }
}
