//! The classic bars (Settings → Bar → Style): a full-width strip along an
//! edge, or a floating rounded one inset from it. Unlike the notch they
//! are always there (reserving their space) and show what a desktop bar is
//! expected to: at its sides and in its middle what the user arranged there
//! (`bar::status`), and the song beside the middle (`bar::along`).
//!
//! Pure: the display list and where things are. `app` presents it; the
//! panels (now playing, calendar, the popups) come out of its inner side, as
//! they do from the notch. Everything is worked out as for a bar at the top;
//! [`turn`] has it at the others. What is in one at the screen's sides stands on
//! top of each other instead (`bar::upright`).

use crate::app::{STYLE_COMPACT, STYLE_CURVED, STYLE_FLOAT, STYLE_FULL, STYLE_ISLANDS, STYLE_TABS};
use crate::bar::along::stretches;
use crate::bar::notch::{fade, recorded_w};
use crate::bar::parts::{Parts, Side};
use crate::bar::size::Size;
use crate::bar::status::{Place, Show};
use crate::config as N;
use crate::model::Target;
use crate::ui::render::deco::PAST;
use crate::ui::render::fb::Rect;
use crate::ui::render::font::Family;
use crate::ui::scene::{Align, HAlign, Item, ScreenEdge, Style};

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
pub(super) const PAD: u32 = 16;
const APART: u32 = 24;
pub(super) const CLOCK_SIZE: f32 = 15.0;
const TEXT: f32 = 12.0;
pub(super) const CLOCK_GAP: u32 = 12;
/// The pieces of a bar in pieces: how far they are apart, how those at the top
/// edge flare into it, and how round they are below.
const BETWEEN: u32 = 8;
const FLARE: u32 = 12;
const TAB_R: f32 = 14.0;
/// How far a curved bar's ends run down the screen's sides.
pub const CURVE: u32 = 16;
/// How far below a bar in pieces that hangs which opens under it: a piece is
/// narrower than that, so it stands by itself.
pub const FREE: u32 = 8;
/// The longest the song gets, and the shortest that is worth showing.
const SONG_MAX: u32 = 300;
const SONG_MIN: u32 = 60;

/// Where that rectangle of a bar at the top is in one at `at`, both in what is
/// `deep` from the screen's edge on.
pub fn turn(at: ScreenEdge, deep: u32, r: Rect) -> Rect {
    match at {
        ScreenEdge::Top => r,
        ScreenEdge::Bottom => Rect::new(r.x, deep.saturating_sub(r.bottom()), r.w, r.h),
        ScreenEdge::Left => Rect::new(r.y, r.x, r.h, r.w),
        ScreenEdge::Right => Rect::new(deep.saturating_sub(r.bottom()), r.x, r.h, r.w),
    }
}

/// The bar's own rectangle on a surface `w` wide, and its corner radius; of a
/// bar in pieces, all that they may take. (As one at the top has it.)
pub fn frame(style: u8, w: u32, size: Size) -> (Rect, f32) {
    let floats = [STYLE_FLOAT, STYLE_ISLANDS, STYLE_COMPACT].contains(&style);
    if !floats {
        return (Rect::new(0, 0, w, size.h()), 0.0);
    }
    let (g, r) = gaps();
    let h = size.h() - g;
    let most = w.saturating_sub(2 * g);
    let bw = if style == STYLE_COMPACT { most } else { (most * size.width as u32 / 100).min(most) };
    let round = h as f32 / 2.0;
    (Rect::new((w - bw) / 2, g, bw, h), if style == STYLE_FLOAT { round.min(r as f32) } else { round })
}

/// How far below the bar hangs what opens under it: 0 where that flows out of
/// the bar.
pub fn free(style: u8) -> u32 {
    if [STYLE_ISLANDS, STYLE_TABS, STYLE_COMPACT].contains(&style) { FREE } else { 0 }
}

/// How far the bar's shape reaches below the bar.
pub fn below(style: u8) -> u32 {
    whole(style).unwrap_or(0)
}

/// Of a bar that is in one piece all along its edge, how far its ends run down
/// the screen's sides.
pub fn whole(style: u8) -> Option<u32> {
    match style {
        STYLE_FULL => Some(0),
        STYLE_CURVED => Some(CURVE),
        _ => None,
    }
}

/// Such a bar's shape at that edge of its surface, which is so large: so deep,
/// its ends (the left or the top one, and the other) running on so far.
pub fn along(at: ScreenEdge, (w, h): (f32, f32), deep: f32, ends: [f32; 2], color: [u8; 4]) -> Item {
    // (Beyond the screen on three sides, so that no pixel there is half full.)
    let (long, thick) = (2.0 * PAST, deep + PAST);
    let (x, y, w, h) = match at {
        ScreenEdge::Top => (-PAST, -PAST, w + long, thick),
        ScreenEdge::Bottom => (-PAST, h - deep, w + long, thick),
        ScreenEdge::Left => (-PAST, -PAST, thick, h + long),
        ScreenEdge::Right => (w - deep, -PAST, thick, h + long),
    };
    Item::Curved { x, y, w, h, at, ends: ends.map(|on| (PAST, on)), color }
}

/// Where what opens under the bar may be, from left to right.
pub fn room(style: u8, w: u32, size: Size) -> (i32, i32) {
    let (bar, _) = frame(style, w, size);
    let f = crate::bar::nowplaying::F + below(style);
    (bar.x as i32 + f as i32, bar.right() as i32 - f as i32)
}

/// What is kept free between the middle and the sides.
pub(super) fn apart(style: u8) -> u32 {
    match style {
        STYLE_ISLANDS => 2 * PAD + BETWEEN,
        STYLE_TABS => 2 * (PAD + FLARE),
        _ => APART,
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
    /// The bar's background, in one piece or more (decorated and frosted): the
    /// first of the items.
    pub shapes: Vec<Item>,
    /// Where it takes the pointer: as if it were at the top.
    pub holds: Vec<Rect>,
    /// Where the parts in the middle are along it: from where, and how long.
    pub middle: (u32, u32),
    /// The middle of the clock and that of the date, along it, which the
    /// calendar opens under; of both where they are beside each other.
    pub hours: [Option<u32>; 2],
    /// Where the song is: hovering it opens the now-playing panel.
    pub np_zone: Option<Rect>,
}

pub(super) fn text(rect: Rect, s: String, color: [u8; 4], size: f32, family: Family, tracking: f32, tag: Option<Target>) -> Item {
    Item::Text { rect, text: s, color, size, family, tracking, halign: HAlign::Left, valign: Align::Center, clip: false, tag }
}

pub(super) fn panel(rect: Rect, color: Option<[u8; 4]>, radius: f32, tag: Option<Target>) -> Item {
    let mut style = Style::default().radius(radius);
    style.bg = color;
    Item::Panel { rect, style, tag }
}

/// The bar on what is so deep from the screen's edge on as it is, and `w` long,
/// with the song and how far that has faded in.
pub fn layout(v: &Show, parts: &Parts, song: Option<(&str, f32)>, w: u32) -> Laid {
    let song = song.filter(|(s, shown)| !s.is_empty() && *shown > 0.01).map(|(s, shown)| (s, shown.clamp(0.0, 1.0)));
    if v.at.upright() {
        return super::upright::layout(v, parts, song.map(|s| s.1), w);
    }
    let (size, fonts, a) = (v.size, v.fonts, v.look.alpha);
    let (flat, radius) = frame(v.style, w, size);
    let bar = turn(v.at, size.h(), flat);
    let row = |x: u32, w: u32| Rect::new(x, bar.y, w, bar.h);
    let place = |outer, room| Place { y: bar.y, h: bar.h, outer, room };
    // The song, as much of it as there is room for.
    let told = |room: u32| {
        let room = room.min(size.px(SONG_MAX));
        let s = fonts.elide(Family::Sans, song.filter(|_| room > SONG_MIN)?.0, size.scaled(TEXT), room);
        let sw = fonts.measure(Family::Sans, &s, size.scaled(TEXT), 0.0).min(room);
        Some((s, sw))
    };
    let at = stretches(v, parts, (flat.x, flat.w), w, recorded_w(v.model, fonts), told);

    let mut items = v.draw(&at.parts, at.middle.0, place(0, 0));
    recording(v, &mut items, at.middle.0 + at.parts.whole, bar);
    // (From where, how wide, how much of it there is.)
    let mut pieces = vec![(at.middle.0, at.middle.1, 1.0)];
    // Hovering the song opens now playing.
    let mut np_zone = None;
    if let Some(((s, (x, sw)), (_, shown))) = at.song.zip(song) {
        items.push(text(row(x, sw + 2), s, fade(N::dim(), a * shown), size.scaled(TEXT), Family::Sans, 0.0, None));
        np_zone = Some(Rect::new(x.saturating_sub(8), 0, sw + 18, size.h()));
        pieces.push((x, sw, shown));
    }
    let (outer, end) = (at.bar.0 + PAD, (at.bar.0 + at.bar.1).saturating_sub(PAD));
    let (left, lw) = v.lay(parts, Side::Left, place(outer, at.inner[0].saturating_sub(outer)));
    let (right, rw) = v.lay(parts, Side::Right, place(end, end.saturating_sub(at.inner[1])));
    items.extend(left);
    items.extend(right);

    // Under it all, the bar.
    pieces.extend([(outer, lw, 1.0), (end - rw, rw, 1.0)]);
    let (shapes, holds) = body(v, w, (Rect { x: at.bar.0, w: at.bar.1, ..flat }, radius), pieces);
    items.splice(0..0, shapes.iter().cloned());
    Laid { hours: hours(v, &items), items, shapes, holds, middle: at.middle, np_zone }
}

/// What is told of a recording, from `x` on: a click on it ends that.
fn recording(v: &Show, items: &mut Vec<Item>, x: u32, bar: Rect) {
    use crate::bar::notch::{REC_DOT, REC_GAP};
    let Some(told) = &v.model.recording else { return };
    let (left, a) = (x + REC_GAP * 2, v.look.alpha);
    let row = |x: u32, w: u32| Rect::new(x, bar.y, w, bar.h);
    let tag = Some(Target::Recording);
    let told_w = v.fonts.measure(Family::Mono, told, 13.0, 0.0);
    items.push(panel(row(left - REC_GAP, REC_DOT + told_w + REC_GAP * 3), None, 0.0, tag));
    let dot = Rect::new(left, bar.y + bar.h / 2 - REC_DOT / 2, REC_DOT, REC_DOT);
    items.push(panel(dot, Some(fade(N::RECORDING, a)), REC_DOT as f32 / 2.0, tag));
    items.push(text(row(left + REC_DOT + REC_GAP, told_w + 2), told.clone(), fade(N::fg(), a), 13.0, Family::Mono, 0.0, tag));
}

/// See [`Laid::hours`].
pub(super) fn hours(v: &Show, items: &[Item]) -> [Option<u32>; 2] {
    let of = |wanted: Target| {
        let spans = items.iter().filter_map(|it| match it {
            Item::Text { rect, tag: Some(tag), .. } if *tag == wanted => Some(if v.at.upright() { (rect.y, rect.bottom()) } else { (rect.x, rect.right() - 2) }),
            _ => None,
        });
        spans.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    };
    let mut spans = [Target::Time, Target::Date].map(of);
    if let [Some(a), Some(b)] = spans {
        if a.0.max(b.0) <= a.1.min(b.1) + v.size.px(CLOCK_GAP) {
            spans = [Some((a.0.min(b.0), a.1.max(b.1))); 2];
        }
    }
    spans.map(|s| s.map(|(from, to)| (from + to) / 2))
}

/// The bar itself, `long` as its surface is: its shapes, and where it takes the
/// pointer. `flat` is all of it, and how round, and `pieces` are what a bar in
/// pieces has one for each of: from where along it, how long, and how much of it
/// there is.
pub(super) fn body(v: &Show, long: u32, (flat, radius): (Rect, f32), mut pieces: Vec<(u32, u32, f32)>) -> (Vec<Item>, Vec<Rect>) {
    let (bg, deep) = (N::bar_bg(), v.size.h());
    if v.style != STYLE_ISLANDS && v.style != STYLE_TABS {
        let shape = match whole(v.style) {
            Some(on) => {
                let (long, deep) = (long as f32, deep as f32);
                along(v.at, if v.at.upright() { (deep, long) } else { (long, deep) }, deep, [on as f32; 2], bg)
            }
            None => panel(turn(v.at, deep, flat), Some(bg), radius, None),
        };
        return (vec![shape], vec![flat]);
    }
    pieces.retain(|p| p.1 > 0);
    let there: Vec<Rect> = pieces.iter().map(|(from, long, _)| Rect::new(from - PAD, flat.y, long + 2 * PAD, flat.h)).collect();
    let shape = |(r, p): (&Rect, &(u32, u32, f32))| {
        if v.style == STYLE_ISLANDS {
            panel(turn(v.at, deep, *r), Some(fade(bg, p.2)), radius, None)
        } else {
            tab(v.at, deep, *r, long, fade(bg, p.2))
        }
    };
    (there.iter().zip(&pieces).map(shape).collect(), there)
}

/// A piece that comes out of the screen's edge; one at that edge's end comes out
/// of the side there too, so its corner there is out of sight.
fn tab(at: ScreenEdge, deep: u32, r: Rect, long: u32, color: [u8; 4]) -> Item {
    let hidden = 2.0 * TAB_R;
    let from = if r.x == 0 { -hidden } else { r.x as f32 };
    let to = if r.right() >= long { long as f32 + hidden } else { r.right() as f32 };
    let (long, ext, fillet, radius) = (to - from, r.h as f32, FLARE as f32, TAB_R);
    // (At the far end of a surface a little beyond it: see `PAST`.)
    let (end, past) = (deep as f32 + PAST, ext + PAST);
    match at {
        ScreenEdge::Top => Item::Droplet { x: from, y: r.y as f32, w: long, ext, fillet, radius, color },
        ScreenEdge::Bottom => Item::Rise { x: from, bottom: end, w: long, ext: past, fillet, radius, color },
        ScreenEdge::Left => Item::SideDrop { edge: 0.0, top: from, h: long, ext, fillet, radius, color, left: true },
        ScreenEdge::Right => Item::SideDrop { edge: end, top: from, h: long, ext: past, fillet, radius, color, left: false },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::notch::Look;
    use crate::bar::parts::Part;
    use crate::bar::syspanel::TrayIcon;
    use crate::model::BarModel;
    use crate::services::sys::Stats;
    use crate::ui::render::font::FontSet;

    fn fonts() -> FontSet {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).or_else(|_| crate::ui::render::font::Painter::new(N::MONO_FONTS[2])).unwrap();
        FontSet::new(p(), p())
    }

    const SONG: &str = "Artist — Song";
    const DATE: &str = "WED · NOV 25";

    fn laid_at(stats: &Stats, tray: &[TrayIcon], style: u8, w: u32, size: Size, parts: Parts) -> Laid {
        laid_by(ScreenEdge::Top, stats, tray, style, w, size, parts)
    }

    fn laid_by(at: ScreenEdge, stats: &Stats, tray: &[TrayIcon], style: u8, w: u32, size: Size, parts: Parts) -> Laid {
        let model = BarModel { clock: "21:30".into(), date: DATE.into(), has_backlight: stats.battery.is_some(), vol: 0.5, ..Default::default() };
        let ws = Default::default();
        let look = Look { alpha: 1.0, ws: &ws, vol: 0.5, bright: 0.7, mute: 0.0, night: 0.0, heart: Default::default(), lit: Default::default() };
        let (fonts, snap) = (fonts(), Default::default());
        let v = Show { model: &model, look: &look, output: "A", stats, snap: &snap, tray, title: Some("a window"), style, size, at, pinned: None, fonts: &fonts };
        layout(&v, &parts, Some((SONG, 1.0)), w)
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

    /// Whatever the bar's style and size and the screen's, nothing lies on
    /// anything, and all of it is in the bar or one of its pieces.
    #[test]
    fn nothing_lies_on_anything_however_little_room_there_is() {
        let stats = Stats { battery: Some((0.84, true)), ..Default::default() };
        let icon = |title: &str| TrayIcon { px: None, title: title.into() };
        let tray = [icon("a"), icon("b"), icon("c")];
        let mut left = Parts::usual(STYLE_FLOAT);
        for part in [Part::Net, Part::Volume, Part::Battery] {
            left.put(part, Side::Left, None);
        }
        let (mut full, mut empty) = (left, left);
        for part in [Part::Title, Part::Tray, Part::Net, Part::Volume, Part::Battery] {
            full.put(part, Side::Middle, Some(Part::Date));
        }
        empty.put(Part::Clock, Side::Right, Some(Part::Tray));
        empty.put(Part::Date, Side::Left, None);
        for style in crate::app::STYLE_FULL..crate::app::BAR_STYLES.len() as u8 {
            for w in [640, 1024, 1366, 1920] {
                for (width, zoom) in [(40, 85), (60, 140), (100, 100), (100, 140)] {
                    for parts in [Parts::usual(style), left, full, empty] {
                        let l = laid_at(&stats, &tray, style, w, Size { width, height: 44, zoom }, parts);
                        let at = format!("{style} {w} {width} {zoom}");
                        let mut spans: Vec<(u32, u32)> = l
                            .items
                            .iter()
                            .filter_map(|it| match it {
                                Item::Panel { rect, tag: Some(_), .. } => Some((rect.x, rect.right())),
                                Item::Text { rect, text, .. } if [SONG, "a window", "21:30", DATE].contains(&text.as_str()) => Some((rect.x, rect.right())),
                                _ => None,
                            })
                            .collect();
                        spans.sort();
                        assert!(spans.windows(2).all(|s| s[0].1 <= s[1].0), "{at}: {spans:?}");
                        assert!(spans.iter().all(|s| l.holds.iter().any(|r| s.0 >= r.x && s.1 <= r.right())), "{at}: {spans:?} in {:?}", l.holds);
                        assert!(l.holds.iter().all(|r| r.right() <= w), "{at}: {:?}", l.holds);
                    }
                }
            }
        }
    }

    #[test]
    fn a_bar_in_pieces_has_one_for_each_group_and_leaves_the_pointer_between_them() {
        for (style, pieces) in [(STYLE_ISLANDS, 4), (STYLE_TABS, 4), (STYLE_COMPACT, 1), (STYLE_FLOAT, 1), (STYLE_CURVED, 1)] {
            let l = laid(&Stats::default(), &[], style);
            assert_eq!((l.shapes.len(), l.holds.len()), (pieces, pieces), "{style}");
            assert_eq!(l.items[..pieces], l.shapes[..], "they lie under everything");
            let mut holds = l.holds.clone();
            holds.sort_by_key(|r| r.x);
            assert!(holds.windows(2).all(|r| r[0].right() < r[1].x), "{style}: {holds:?}");
        }
    }

    /// However see-through it is drawn: the curved one was once left out, and
    /// what lay behind it showed sharp.
    #[test]
    fn every_style_s_bar_has_all_that_lies_behind_it_blurred() {
        let fonts = fonts();
        for style in [STYLE_FULL, STYLE_FLOAT, STYLE_ISLANDS, STYLE_TABS, STYLE_COMPACT, STYLE_CURVED] {
            let mut l = laid(&Stats::default(), &[], style);
            for it in &mut l.shapes {
                match it {
                    Item::Panel { style, .. } => style.bg = Some([0, 0, 0, 60]),
                    Item::Droplet { color, .. } | Item::Curved { color, .. } => *color = [0, 0, 0, 60],
                    other => panic!("{style}: {other:?}"),
                }
            }
            let blurred = crate::app::trace(&l.shapes, (1920, 80), 1.0, &fonts);
            let at = |x: i32, y: i32| blurred.iter().any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]);
            for bar in &l.holds {
                let middle = (bar.y + bar.h / 2) as i32;
                assert!((bar.x as i32 + 1..bar.right() as i32 - 1).all(|x| at(x, middle)), "{style}: {bar:?} of {blurred:?}");
            }
        }
    }

    const STYLES: [u8; 6] = [STYLE_FULL, STYLE_FLOAT, STYLE_ISLANDS, STYLE_TABS, STYLE_COMPACT, STYLE_CURVED];

    /// What is on a bar at the bottom is where it is on one at the top, only
    /// that much further down as the bar itself is.
    #[test]
    fn a_bar_at_the_bottom_is_the_one_at_the_top_mirrored() {
        for style in STYLES {
            let of = |at| laid_by(at, &Stats::default(), &[], style, 1920, Size::default(), Parts::usual(style));
            let (top, bottom) = (of(ScreenEdge::Top), of(ScreenEdge::Bottom));
            assert_eq!((top.middle, top.np_zone, &top.holds), (bottom.middle, bottom.np_zone, &bottom.holds), "{style}");
            let down = |l: &Laid| match &l.items[l.shapes.len()] {
                Item::Text { rect, .. } => rect.y,
                it => panic!("{it:?}"),
            };
            let hold = top.holds[0];
            assert_eq!(down(&top), hold.y);
            assert_eq!(down(&bottom), turn(ScreenEdge::Bottom, Size::default().h(), hold).y, "{style}");
        }
    }

    /// All that a bar takes the pointer in is its own shape, at every edge, and
    /// one that is at the screen's edge begins right there.
    #[test]
    fn a_bar_is_drawn_where_it_takes_the_pointer_at_every_edge() {
        let (fonts, size) = (fonts(), Size::default());
        let (deep, long) = (size.h(), 900);
        for at in [ScreenEdge::Top, ScreenEdge::Bottom, ScreenEdge::Left, ScreenEdge::Right] {
            for style in STYLES {
                let l = laid_by(at, &Stats::default(), &[], style, long, size, Parts::usual(style));
                let surface = if at.upright() { (deep, long) } else { (long, deep) };
                let drawn = crate::app::trace(&l.shapes, surface, 1.0, &fonts);
                let there = |x: u32, y: u32| drawn.iter().any(|r| (r[0]..r[0] + r[2]).contains(&(x as i32)) && (r[1]..r[1] + r[3]).contains(&(y as i32)));
                for hold in &l.holds {
                    let r = turn(at, deep, *hold);
                    assert!(r.right() <= surface.0 && r.bottom() <= surface.1, "{at:?} {style}: {r:?}");
                    let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
                    assert!(there(cx, cy), "{at:?} {style}");
                    // Its two long sides, which are as far off the edge as they
                    // are at the top.
                    let ends = if at.upright() { [(r.x, cy), (r.right() - 1, cy)] } else { [(cx, r.y), (cx, r.bottom() - 1)] };
                    assert!(ends.iter().all(|(x, y)| there(*x, *y)), "{at:?} {style}: {r:?} of {drawn:?}");
                }
            }
        }
    }

    #[test]
    fn a_compact_bar_is_as_wide_as_what_is_in_it_in_the_middle_of_the_screen() {
        let l = laid(&Stats::default(), &[], STYLE_COMPACT);
        let bar = l.holds[0];
        assert!(bar.w < 1200 && bar.x.abs_diff(1920 - bar.right()) <= 1, "{bar:?}");
        let more = laid(&Stats { battery: Some((0.84, true)), ..Default::default() }, &[], STYLE_COMPACT);
        assert!(more.holds[0].w > bar.w);
        assert_eq!(at(&l, "21:30").unwrap().0, l.middle.0);
    }

    fn put(parts: &[(Part, Side)]) -> Parts {
        let mut all = Parts::usual(STYLE_FULL);
        parts.iter().for_each(|(part, side)| all.put(*part, *side, None));
        all
    }

    fn full_with(parts: Parts) -> Laid {
        laid_at(&Stats::default(), &[], STYLE_FULL, 1920, Size::default(), parts)
    }

    #[test]
    fn what_is_put_in_the_middle_is_in_the_middle_of_the_screen_with_the_clock() {
        let l = full_with(put(&[(Part::Workspaces, Side::Middle), (Part::Volume, Side::Middle)]));
        assert!((l.middle.0 + l.middle.1 / 2).abs_diff(960) <= 1);
        let volume = l.items.iter().find_map(|it| if let Item::Panel { rect, tag: Some(Target::Volume), .. } = it { Some(*rect) } else { None }).unwrap();
        assert!(volume.x > at(&l, DATE).unwrap().1 && volume.right() <= l.middle.0 + l.middle.1);
        assert!(at(&l, SONG).unwrap().1 < l.middle.0);
    }

    #[test]
    fn the_song_is_in_the_middle_where_nothing_else_is() {
        let l = full_with(put(&[(Part::Clock, Side::Right), (Part::Date, Side::Left)]));
        let (from, to) = at(&l, SONG).unwrap();
        assert!(l.middle.1 == 0 && ((from + to) / 2).abs_diff(960) <= 2, "{from} {to}");
        assert_eq!(at(&l, "21:30").unwrap().1, 1920 - PAD + 2, "at the right's end");
    }

    /// The calendar opens under what is pointed at.
    #[test]
    fn the_clock_and_the_date_have_one_place_together_and_one_each_apart() {
        let l = full_with(Parts::usual(STYLE_FULL));
        assert_eq!(l.hours[0], l.hours[1]);
        assert!(l.hours[0].unwrap().abs_diff(960) <= 1);
        let l = full_with(put(&[(Part::Clock, Side::Right)]));
        let [Some(clock), Some(date)] = l.hours else { panic!("{:?}", l.hours) };
        assert!(clock > 1800 && date.abs_diff(960) <= 1);
        let mut none = Parts::usual(STYLE_FULL);
        [Part::Clock, Part::Date].iter().for_each(|p| none.change(*p, |s| s.shown = false));
        assert_eq!(full_with(none).hours, [None, None]);
    }

    /// A title there takes no more than the sides and the song leave.
    #[test]
    fn a_title_in_the_middle_makes_way_for_the_sides() {
        let sides = |l: &Laid| (tagged(l, Target::Volume), tagged(l, Target::Open(Part::Net)), at(l, SONG).is_some(), at(l, "21:30").is_some());
        for w in [1280, 1920] {
            let of = |parts| laid_at(&Stats::default(), &[], STYLE_FULL, w, Size::default(), parts);
            assert_eq!(sides(&of(put(&[(Part::Title, Side::Middle)]))), sides(&of(Parts::usual(STYLE_FULL))), "{w}");
        }
    }
}
