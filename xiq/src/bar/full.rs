//! The classic bars (Settings → Bar → Style): a full-width strip along the
//! top edge, or a floating rounded one inset from it. Unlike the notch they
//! are always there (reserving their space) and show what a desktop bar is
//! expected to: the song and the clock in the middle, and at its sides what
//! the user arranged there (`bar::status`).
//!
//! Pure: the display list and where things are. `app` presents it; the
//! panels (now playing, calendar, the popups) hang from its bottom edge, as
//! they do from the notch.

use crate::bar::notch::{fade, recorded_w};
use crate::bar::parts::{Parts, Side};
use crate::bar::size::Size;
use crate::bar::status::{Place, Show};
use crate::config as N;
use crate::model::{BarModel, Target};
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::scene::{Align, HAlign, Item, Style};

/// The floating bar lines up with the windows: inset from the screen's
/// sides and top by the compositor's gaps, its corners as round as theirs
/// (its bottom edge stays at its height, where the panels hang — so with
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
/// Content padding from the bar's ends, and what is kept free beside the
/// middle and the song.
const PAD: u32 = 16;
const APART: u32 = 24;
const CLOCK_SIZE: f32 = 15.0;
const TEXT: f32 = 12.0;
const CLOCK_GAP: u32 = 12;
/// The longest the song gets, and the shortest that is worth showing.
const SONG_MAX: u32 = 300;
const SONG_MIN: u32 = 60;

/// The bar's own rectangle on a surface `w` wide, and its corner radius.
pub fn frame(style: u8, w: u32, size: Size) -> (Rect, f32) {
    if style == crate::app::STYLE_FLOAT {
        let (g, r) = gaps();
        let h = size.h() - g;
        let most = w.saturating_sub(2 * g);
        let bw = (most * size.width as u32 / 100).min(most);
        (Rect::new((w - bw) / 2, g, bw, h), (r as f32).min(h as f32 / 2.0))
    } else {
        (Rect::new(0, 0, w, size.h()), 0.0)
    }
}

/// What the middle shows.
#[derive(Clone, Copy)]
pub struct Middle<'a> {
    pub clock: bool,
    pub date: bool,
    /// The song and how far it has faded in (None: no song shown).
    pub song: Option<(&'a str, f32)>,
}

impl Middle<'_> {
    /// The width of the clock, of the date, and of both.
    fn widths(&self, model: &BarModel, size: Size, fonts: &FontSet) -> [u32; 3] {
        let clock = if self.clock { fonts.measure(Family::Mono, &model.clock, size.scaled(CLOCK_SIZE), 0.0) } else { 0 };
        let date = if self.date { fonts.measure(Family::Sans, &model.date, size.scaled(N::DATE_SIZE), N::DATE_TRACK) } else { 0 };
        let gap = if self.clock && self.date { size.px(CLOCK_GAP) } else { 0 };
        [clock, date, clock + gap + date]
    }

    /// How wide the middle is, with what is told of a recording.
    pub fn width(&self, model: &BarModel, size: Size, fonts: &FontSet) -> u32 {
        self.widths(model, size, fonts)[2] + recorded_w(model, fonts)
    }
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

pub fn layout(v: &Show, parts: &Parts, middle: Middle, w: u32) -> Laid {
    let (model, size, fonts, a) = (v.model, v.size, v.fonts, v.look.alpha);
    let (bar, radius) = frame(v.style, w, size);
    let mut items = Vec::new();
    let shape = panel(bar, Some(N::bar_bg()), radius, None);
    items.push(shape.clone());
    let cy = bar.y + bar.h / 2;
    let row = |x: u32, w: u32| Rect::new(x, bar.y, w, bar.h);

    // ---- middle: the clock and date (hovering them opens the calendar).
    let cw = middle.width(model, size, fonts);
    let cx0 = (w / 2).saturating_sub(cw / 2);
    let [clock_w, date_w, _] = middle.widths(model, size, fonts);
    let date_tag = N::CALENDAR.then_some(Target::Date);
    let mut x = cx0;
    if middle.clock {
        items.push(text(row(x, clock_w + 2), model.clock.clone(), fade(N::fg(), a), size.scaled(CLOCK_SIZE), Family::Mono, 0.0, date_tag));
        x += clock_w;
    }
    if middle.date {
        x += if middle.clock { size.px(CLOCK_GAP) } else { 0 };
        items.push(text(row(x, date_w + 2), model.date.clone(), fade(N::dim(), a), size.scaled(N::DATE_SIZE), Family::Sans, N::DATE_TRACK, date_tag));
        x += date_w;
    }
    if let Some(told) = &model.recording {
        use crate::bar::notch::{REC_DOT, REC_GAP};
        let left = x + REC_GAP * 2;
        let tag = Some(Target::Recording);
        let told_w = fonts.measure(Family::Mono, told, 13.0, 0.0);
        items.push(panel(row(left - REC_GAP, REC_DOT + told_w + REC_GAP * 3), None, 0.0, tag));
        items.push(panel(Rect::new(left, cy - REC_DOT / 2, REC_DOT, REC_DOT), Some(fade(N::RECORDING, a)), REC_DOT as f32 / 2.0, tag));
        items.push(text(row(left + REC_DOT + REC_GAP, told_w + 2), told.clone(), fade(N::fg(), a), 13.0, Family::Mono, 0.0, tag));
    }

    // ---- the song, left of the clock (hovering it opens now playing), with
    // the room that the left side leaves. (The title makes way for it.)
    let outer = bar.x + PAD;
    let mut np_zone = None;
    let mut inner = cx0.saturating_sub(APART);
    if let Some((song, shown)) = middle.song.filter(|(s, f)| !s.is_empty() && *f > 0.01) {
        let room = inner.saturating_sub(outer + v.whole(parts, Side::Left) + APART).min(size.px(SONG_MAX));
        if room > SONG_MIN {
            let px = size.scaled(TEXT);
            let s = fonts.elide(Family::Sans, song, px, room);
            let sw = fonts.measure(Family::Sans, &s, px, 0.0).min(room);
            let r = row(inner - sw, sw + 2);
            items.push(text(r, s, fade(N::dim(), a * shown.clamp(0.0, 1.0)), px, Family::Sans, 0.0, None));
            np_zone = Some(Rect::new(r.x.saturating_sub(8), 0, r.w + 16, size.h()));
            inner = r.x.saturating_sub(APART);
        }
    }

    // ---- the sides.
    let place = |outer, room| Place { y: bar.y, h: bar.h, outer, room };
    items.extend(v.lay(parts, Side::Left, place(outer, inner.saturating_sub(outer))).0);
    let end = bar.right().saturating_sub(PAD);
    items.extend(v.lay(parts, Side::Right, place(end, end.saturating_sub(cx0 + cw + APART))).0);
    Laid { items, shape, np_zone }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::notch::Look;
    use crate::bar::parts::Part;
    use crate::bar::syspanel::TrayIcon;
    use crate::services::sys::Stats;

    fn fonts() -> FontSet {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).or_else(|_| crate::ui::render::font::Painter::new(N::MONO_FONTS[2])).unwrap();
        FontSet::new(p(), p())
    }

    const SONG: &str = "Artist — Song";

    fn laid_at(stats: &Stats, tray: &[TrayIcon], style: u8, w: u32, size: Size, parts: Parts) -> Laid {
        let model = BarModel { clock: "21:30".into(), date: "WED · NOV 25".into(), has_backlight: stats.battery.is_some(), vol: 0.5, ..Default::default() };
        let ws = Default::default();
        let look = Look { alpha: 1.0, ws: &ws, vol: 0.5, bright: 0.7, mute: 0.0, night: 0.0, lit: Default::default() };
        let (fonts, snap) = (fonts(), Default::default());
        let v = Show { model: &model, look: &look, output: "A", stats, snap: &snap, tray, title: Some("a window"), style, size, pinned: None, fonts: &fonts };
        layout(&v, &parts, Middle { clock: true, date: true, song: Some((SONG, 1.0)) }, w)
    }

    fn laid(stats: &Stats, tray: &[TrayIcon], style: u8) -> Laid {
        laid_at(stats, tray, style, 1920, Size::default(), Parts::usual(style))
    }

    fn tagged(l: &Laid, t: Target) -> usize {
        l.items.iter().filter(|it| matches!(it, Item::Panel { tag: Some(x), .. } | Item::Text { tag: Some(x), .. } if *x == t)).count()
    }

    /// Where that text starts and ends.
    fn at(l: &Laid, wanted: &str) -> Option<(u32, u32)> {
        l.items.iter().find_map(|it| match it {
            Item::Text { rect, text, .. } if text == wanted => Some((rect.x, rect.right())),
            _ => None,
        })
    }

    #[test]
    fn reads_niris_gaps_and_rounding() {
        let cfg = "input { gaps 99 }\nlayout {\n    // gaps 7\n    gaps 4\n    focus-ring { width 1 }\n}\nwindow-rule {\n    geometry-corner-radius 20\n}\n";
        assert_eq!(parse_niri(cfg), (Some(4.0), Some(20.0)));
        assert_eq!(parse_niri("layout { }"), (None, None));
    }

    #[test]
    fn desktop_has_no_battery_or_brightness() {
        let l = laid(&Stats::default(), &[], crate::app::STYLE_FULL);
        assert_eq!(tagged(&l, Target::Brightness), 0, "no backlight: no brightness");
        assert_eq!(tagged(&l, Target::Open(Part::Battery)), 0);
        assert_eq!(tagged(&l, Target::Volume), 1, "volume always");
        assert!(at(&l, SONG).unwrap().1 < at(&l, "21:30").unwrap().0 && at(&l, "a window").unwrap().1 < at(&l, SONG).unwrap().0);
    }

    #[test]
    fn tray_icons_are_targets_and_nothing_overlaps_the_clock() {
        let icon = |title: &str| TrayIcon { px: None, title: title.into() };
        let l = laid(&Stats::default(), &[icon("a"), icon("b")], crate::app::STYLE_FLOAT);
        assert_eq!(tagged(&l, Target::Tray(0)) + tagged(&l, Target::Tray(1)), 2);
        let clock = at(&l, "21:30").unwrap().1;
        for it in &l.items {
            if let Item::Panel { rect, tag: Some(Target::Tray(_)), .. } = it {
                assert!(rect.x > clock, "tray right of the clock");
            }
        }
    }

    #[test]
    fn a_floating_bar_is_as_wide_as_chosen_in_the_middle_of_the_screen() {
        let of = |style, width, height| frame(style, 1920, Size { width, height, zoom: 100 }).0;
        let (gap, _) = gaps();
        for (width, height) in [(100, 44), (60, 36), (140, 60)] {
            let bar = of(crate::app::STYLE_FLOAT, width, height);
            assert_eq!(bar.bottom(), height as u32, "the panels hang from its bottom edge");
            assert_eq!(bar.w, (1920 - 2 * gap) * width.min(100) as u32 / 100);
            assert!(bar.x.abs_diff(1920 - bar.right()) <= 1);
            assert_eq!(of(crate::app::STYLE_FULL, width, height), Rect::new(0, 0, 1920, height as u32));
        }
    }

    /// Whatever the bar's size and the screen's, nothing lies on anything.
    #[test]
    fn nothing_lies_on_anything_however_little_room_there_is() {
        let stats = Stats { battery: Some((0.84, true)), ..Default::default() };
        let icon = |title: &str| TrayIcon { px: None, title: title.into() };
        let tray = [icon("a"), icon("b"), icon("c")];
        let mut left = Parts::usual(crate::app::STYLE_FLOAT);
        for part in [Part::Net, Part::Volume, Part::Battery] {
            left.put(part, Side::Left, None);
        }
        for w in [640, 800, 1024, 1366, 1920, 2560] {
            for width in [40, 60, 80, 100] {
                for zoom in [85, 100, 140] {
                    for parts in [Parts::usual(crate::app::STYLE_FLOAT), left] {
                        let l = laid_at(&stats, &tray, crate::app::STYLE_FLOAT, w, Size { width, height: 44, zoom }, parts);
                        let (bar, _) = frame(crate::app::STYLE_FLOAT, w, Size { width, height: 44, zoom });
                        let mut spans: Vec<(u32, u32)> = l
                            .items
                            .iter()
                            .filter_map(|it| match it {
                                Item::Panel { rect, tag: Some(_), .. } => Some((rect.x, rect.right())),
                                Item::Text { rect, text, .. } if [SONG, "a window", "21:30"].contains(&text.as_str()) => Some((rect.x, rect.right())),
                                _ => None,
                            })
                            .collect();
                        spans.sort();
                        assert!(spans.windows(2).all(|s| s[0].1 <= s[1].0), "{w} {width} {zoom}: {spans:?}");
                        assert!(spans.iter().all(|s| s.0 >= bar.x && s.1 <= bar.right()), "{w} {width} {zoom}: {spans:?} in {bar:?}");
                    }
                }
            }
        }
    }
}
