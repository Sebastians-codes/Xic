//! Per-monitor UI scale: xiq's own size on each monitor (the compositor's
//! output scale is left alone). Saved by output name in
//! `$XDG_STATE_HOME/xiq/scale.json`; any monitor, nothing hard-coded.
//!
//! Layout stays in its usual coordinates; surfaces are sized `scale` times
//! larger and the renderer draws the vectors and text at that size, so a
//! scaled UI is as crisp as an unscaled one.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::*;
use crate::bar::parts::{Part, Parts};
use crate::bar::size::Size;
use super::dock::Edge;

/// The steps offered (settings panel, `xiq scale`).
pub const STEPS: [f32; 7] = [0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5];

fn state_file() -> Option<PathBuf> {
    crate::services::state::file("scale.json")
}

fn load_all() -> BTreeMap<String, f32> {
    let v: serde_json::Value =
        state_file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, s)| Some((k.clone(), (s.as_f64()? as f32).clamp(0.5, 3.0))))
        .collect()
}

fn save_all(m: &BTreeMap<String, f32>) {
    let Some(path) = state_file() else { return };
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, serde_json::json!(m).to_string()).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}

/// One monitor's bar: the now-playing droplet and the clock pill on or
/// off, the pill's behaviour (0 always, 1 autohide, 2 dodge), and whether
/// its space is reserved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarMon {
    pub np: bool,
    /// The workspaces droplet (in the song droplet's spot, when that's
    /// off or an applet).
    pub ws_drop: bool,
    pub clock: bool,
    pub clock_mode: u8,
    pub reserve: bool,
    /// Background look (card / glass / clear / frosted) for everything of
    /// xiq's on this monitor; `None` = the shared one.
    pub look: Option<u8>,
    /// The bar's style ([`BAR_STYLES`]): the notch, or a classic bar.
    pub style: u8,
    /// The date in the bar.
    pub date: bool,
    /// Where everything in the bar is; `None` = as usual for its style.
    pub parts: Option<Parts>,
    pub size: Size,
    /// The screen's edge that a classic bar is at.
    pub edge: Edge,
}

impl BarMon {
    /// (Whether the clock and the date are there is this monitor's, however
    /// they are arranged: the notch has them too.)
    pub fn arranged(&self) -> Parts {
        let mut parts = self.parts.unwrap_or_else(|| Parts::usual(self.style));
        parts.change(Part::Clock, |s| s.shown = self.clock);
        parts.change(Part::Date, |s| s.shown = self.date);
        parts
    }

    /// Takes over an arrangement as [`BarMon::arranged`] gives it.
    pub fn arrange(&mut self, mut parts: Parts) {
        (self.clock, self.date) = (parts.shows(Part::Clock), parts.shows(Part::Date));
        for part in [Part::Clock, Part::Date] {
            parts.change(part, |s| s.shown = true);
        }
        self.parts = (parts != Parts::usual(self.style)).then_some(parts);
    }

    /// Where the bar is: the notch hangs from the top.
    pub fn at(&self) -> Edge {
        if self.style == STYLE_NOTCH { Edge::Top } else { self.edge }
    }

    /// What the file says of a monitor, on top of what holds for all. (One that
    /// says nothing of a style is from before there were others than the notch.)
    fn read(m: &serde_json::Value, fallback: &BarMon) -> Self {
        let style = m["style"].as_u64().map_or(STYLE_NOTCH, |s| s.min(BAR_STYLES.len() as u64 - 1) as u8);
        Self {
            np: m["now_playing"].as_bool().unwrap_or(true),
            ws_drop: m["ws_droplet"].as_bool().unwrap_or(false),
            clock: m["clock"].as_bool().unwrap_or(true),
            clock_mode: m["clock_mode"].as_u64().map_or(fallback.clock_mode, |x| x.min(2) as u8),
            reserve: m["reserve"].as_bool().unwrap_or(fallback.reserve),
            look: m["look"].as_u64().map(|l| l.min(3) as u8),
            style,
            date: m["date"].as_bool().unwrap_or(true),
            // (One that says nothing of it was kept before that icon moved.)
            parts: Parts::from_json(&m["parts"], style).map(|p| if m["windows_by_sound"] == true { p } else { p.moved_on() }),
            size: Size::read(&m["size"]),
            edge: Edge::ALL.into_iter().find(|e| m["edge"] == e.key()).unwrap_or(Edge::Top),
        }
    }

    fn kept(&self) -> serde_json::Value {
        serde_json::json!({
            "now_playing": self.np,
            "ws_droplet": self.ws_drop,
            "clock": self.clock,
            "clock_mode": self.clock_mode,
            "reserve": self.reserve,
            "look": self.look,
            "style": self.style,
            "date": self.date,
            "parts": self.parts.map(Parts::to_json),
            "windows_by_sound": true,
            "size": self.size.kept(),
            "edge": self.edge.key(),
        })
    }
}

/// Bar styles: the notch (hides, the clock pill hanging) and the classic ones,
/// which are always there: as wide as the screen, floating, in three floating
/// pieces, in three that hang from the top edge, with ends that curve down the
/// screen's sides, and one floating piece as wide as what is in it.
pub const BAR_STYLES: [&str; 7] = ["Notch", "Full", "Floating", "Islands", "Tabs", "Curved", "Compact"];
pub const STYLE_NOTCH: u8 = 0;
pub const STYLE_FULL: u8 = 1;
pub const STYLE_FLOAT: u8 = 2;
pub const STYLE_ISLANDS: u8 = 3;
pub const STYLE_TABS: u8 = 4;
pub const STYLE_CURVED: u8 = 5;
pub const STYLE_COMPACT: u8 = 6;

/// The curved bar, which windows stay clear of.
impl Default for BarMon {
    fn default() -> Self {
        Self { np: true, ws_drop: false, clock: true, clock_mode: 0, reserve: true, look: None, style: STYLE_CURVED, date: true, parts: None, size: Size::default(), edge: Edge::Top }
    }
}

/// Per-monitor bar settings (`bar.json`), by output name. Missing = the
/// defaults (or the older file's shared values).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarPrefs {
    pub monitors: BTreeMap<String, BarMon>,
    /// For monitors without their own settings.
    pub fallback: BarMon,
}

impl BarPrefs {
    fn file() -> Option<PathBuf> {
        state_file().map(|p| p.with_file_name("bar.json"))
    }
    /// (A test neither depends on the user's own bar nor changes it.)
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        Self::read(&Self::file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    fn read(v: &serde_json::Value) -> Self {
        // (Older files: a flat map, or shared clock_mode / reserve.)
        let shared = BarMon {
            clock_mode: v["clock_mode"].as_u64().unwrap_or(0).min(2) as u8,
            reserve: v["reserve"].as_bool().unwrap_or(false),
            ..Default::default()
        };
        let mons = if v["monitors"].is_object() { &v["monitors"] } else { v };
        Self {
            monitors: mons
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, m)| m.is_object())
                .map(|(k, m)| (k.clone(), BarMon::read(m, &shared)))
                .collect(),
            // (What was shared was for the notch, which lies over windows.)
            fallback: BarMon { clock_mode: shared.clock_mode, ..Default::default() },
        }
    }
    pub fn save(&self) {
        let Some(path) = Self::file() else { return };
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let m: serde_json::Map<String, serde_json::Value> = self.monitors.iter().map(|(k, b)| (k.clone(), b.kept())).collect();
        let v = serde_json::json!({ "monitors": m, "clock_mode": self.fallback.clock_mode, "reserve": self.fallback.reserve });
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
    pub fn of(&self, name: &str) -> BarMon {
        self.monitors.get(name).copied().unwrap_or(self.fallback)
    }
    /// Change monitor `name`'s settings (saved).
    pub fn edit(&mut self, name: &str, f: impl FnOnce(&mut BarMon)) {
        let mut b = self.of(name);
        f(&mut b);
        self.monitors.insert(name.to_string(), b);
        self.save();
    }
    pub fn np(&self, name: &str) -> bool {
        self.of(name).np
    }
    pub fn clock(&self, name: &str) -> bool {
        self.of(name).clock
    }
}

/// The saved scale for monitor `name` (1 if none).
pub fn load_for(name: &str) -> f32 {
    if name.is_empty() {
        return 1.0;
    }
    load_all().get(name).copied().unwrap_or(1.0)
}

/// Snap to a hundredth (keeps sizes stable across save/load).
fn snap(s: f32) -> f32 {
    (s.clamp(0.5, 3.0) * 100.0).round() / 100.0
}

impl AppState {
    /// The clock pill is tucked away on monitor `i` (its behaviour): while
    /// the bar is closed (autohide), or a window covers the top centre
    /// (dodge). The hover area stays, so the bar still opens.
    /// Per frame: ease each monitor's clock pill in or out. Pointing at the
    /// top edge (the bar's surface) peeks it out; it stays a moment after.
    pub(super) fn step_tuck(&mut self, dt: f32) -> bool {
        const PEEK_HOLD: Duration = Duration::from_millis(650);
        let now = Instant::now();
        let mut moved = false;
        for i in 0..self.outs.len() {
            let on_bar = self.pointer.is_some_and(|p| p.kind == Kind::Bar && p.out == i);
            // (Only where it can tuck: an always visible bar has nothing to
            // hold.) The hold counts from when the pointer leaves: a resting
            // pointer sends no events, so nothing runs to renew a deadline.
            let name = self.outs[i].name.as_str();
            let can_tuck = self.bar_prefs.of(name).clock_mode != 0;
            let o = &mut self.outs[i];
            if on_bar {
                o.peeked = can_tuck;
                o.tuck_hold = None;
            } else if std::mem::take(&mut o.peeked) {
                o.tuck_hold = Some(now + PEEK_HOLD);
            }
            // (A hold that has run out goes: `tucking` waits for one.)
            o.tuck_hold = o.tuck_hold.filter(|&t| now < t);
            let peek = on_bar || self.outs[i].tuck_hold.is_some();
            let want = self.clock_tucked(i) && !peek;
            let t = self.outs[i].tuck.get_or_insert_with(|| crate::ui::anim::Tween::new(if want { 1.0 } else { 0.0 }, N::UNROLL_S));
            t.to(if want { 1.0 } else { 0.0 });
            if t.step(dt) {
                self.outs[i].bar.change = Change::Full;
                moved = true;
            }
        }
        moved
    }

    /// A pill is on its way in or out, or one the pointer left is still
    /// peeking: the loop keeps stepping. (Under the pointer it is at rest,
    /// and the leave wakes it.)
    pub(super) fn tucking(&self) -> bool {
        let moving = |o: &Out| o.tuck.as_ref().is_some_and(|t| t.is_active());
        self.outs.iter().any(|o| moving(o) || o.tuck_hold.is_some())
    }

    /// How far monitor `i`'s clock pill is tucked away (0 showing, 1 gone).
    pub(super) fn tuck_of(&self, i: usize) -> f32 {
        self.outs.get(i).and_then(|o| o.tuck.as_ref()).map_or(0.0, |t| t.value())
    }

    /// The bar is away, or on its way there.
    pub(super) fn tuck_wanted(&self, i: usize) -> bool {
        self.outs.get(i).and_then(|o| o.tuck.as_ref()).is_some_and(|t| t.target() > 0.0)
    }

    pub(super) fn clock_tucked(&self, i: usize) -> bool {
        // (What comes out of the same edge would be on top of it.)
        if self.panel_at(i, super::stand::Place::by(self.bar_edge(i))) {
            return true;
        }
        if self.bar_style(i) != STYLE_NOTCH {
            return self.classic_tucked(i);
        }
        // That something is recorded is always to be seen.
        if self.recording.is_some() {
            return false;
        }
        let closed = self.reveal_of(i) < 0.02;
        let name = self.outs.get(i).map(|o| o.name.as_str()).unwrap_or("");
        match self.bar_prefs.of(name).clock_mode {
            1 => closed,
            2 => {
                let Some(o) = self.outs.get(i) else { return false };
                let w = 200;
                closed && self.dock_covered(i, Rect::new(o.screen_w.saturating_sub(w) / 2, 0, w, N::BAR_H), self.tuck_wanted(i))
            }
            _ => false,
        }
    }

    /// Set monitor `out`'s UI scale (saved; applied on the next frame).
    pub(super) fn set_ui_scale(&mut self, out: usize, s: f32) {
        let Some(o) = self.outs.get_mut(out) else { return };
        let s = snap(s);
        if !o.name.is_empty() {
            let mut all = load_all();
            if (s - 1.0).abs() < 1e-4 {
                all.remove(&o.name);
            } else {
                all.insert(o.name.clone(), s);
            }
            save_all(&all);
        }
        if (o.ui_scale() - s).abs() > 1e-4 {
            o.rescale = Some(s);
            o.bar.change = Change::Full; // wake the render loop
        }
    }

    /// Monitor `i` learned its name: its saved scale, if different.
    pub(crate) fn scale_for_name(&mut self, i: usize) {
        let Some(o) = self.outs.get_mut(i) else { return };
        let s = load_for(&o.name);
        if (o.ui_scale() - s).abs() > 1e-4 {
            o.rescale = Some(s);
            o.bar.change = Change::Full;
        }
    }

    /// A pending scale change on monitor `i`: every xiq surface there (not
    /// the wallpaper) is resized in place — it keeps showing its last frame
    /// until the compositor confirms the new size, then redraws. Nothing is
    /// unmapped, so nothing blinks.
    pub(super) fn apply_rescale(&mut self, i: usize, _qh: &QueueHandle<AppState>) {
        let Some(s) = self.outs.get_mut(i).and_then(|o| o.rescale.take()) else { return };
        let o = &mut self.outs[i];
        o.scale = s;
        let wall = Kind::Wall.drop_idx();
        let rescale = |surf: &mut Surf| {
            surf.scale = s;
            // The last size, in the new layout units, until the Configure.
            if let Some((w, h)) = surf.conf_px {
                surf.conf = Some(((w as f32 / s).round() as u32, (h as f32 / s).round() as u32));
            }
            // Regions and the frame are in pixels: send / draw them again.
            surf.input = None;
            surf.blur_sent = None;
            surf.prev_items.clear();
            surf.prev_slide = None;
            surf.change = Change::Full;
        };
        for (k, d) in o.drops.iter_mut().enumerate() {
            if k == wall {
                continue;
            }
            rescale(&mut d.surf);
            // Forget what was sent: sizes and margins go out again, scaled.
            d.geom = None;
            d.pos = None;
            d.stand = None;
        }
        rescale(&mut o.bar);
        o.sized = false; // re-sends the bar's size
        o.screen_w = if o.screen_px > 0 { (o.screen_px as f32 / s).round() as u32 } else { o.screen_w };
        o.carousel_geom = None;
        o.launcher_geom = None;
        o.dock.told = None;
        o.hits.clear();
        o.np_zone = None;
        if self.pointer.is_some_and(|p| p.out == i) {
            self.pointer = None; // its coordinates were in the old units
        }
        self.outs[i].dirty_all();
        self.trim_due = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitors_bar_is_read_back_as_it_was_kept() {
        use crate::bar::parts::Side;
        let mut parts = Parts::usual(STYLE_FLOAT);
        parts.put(Part::Net, Side::Left, None);
        let size = Size { width: 60, height: 52, zoom: 120 };
        let bar = BarMon { style: STYLE_FLOAT, date: false, parts: Some(parts), size, clock_mode: 2, ..Default::default() };
        assert_eq!(BarMon::read(&bar.kept(), &BarMon::default()), bar);
        // The icon of tiling moves once: put back, it stays there.
        parts.put(Part::NewWindows, Side::Left, Some(Part::Title));
        let bar = BarMon { parts: Some(parts), ..bar };
        let mut kept = bar.kept();
        assert_eq!(BarMon::read(&kept, &BarMon::default()), bar);
        kept.as_object_mut().unwrap().remove("windows_by_sound");
        let read = BarMon::read(&kept, &BarMon::default()).arranged();
        assert_eq!(read.of(Part::NewWindows).side, Side::Right);
        for edge in Edge::ALL {
            let bar = BarMon { edge, ..bar };
            assert_eq!(BarMon::read(&bar.kept(), &BarMon::default()), bar);
            assert_eq!((bar.at(), BarMon { style: STYLE_NOTCH, ..bar }.at()), (edge, Edge::Top), "the notch hangs from the top");
        }
        // One kept before there was anything to arrange.
        let old = BarMon::read(&serde_json::json!({"style": 1, "clock_mode": 2}), &BarMon::default());
        assert_eq!(old, BarMon { style: STYLE_FULL, clock_mode: 2, ..Default::default() });
        assert_eq!(old.arranged(), Parts::usual(STYLE_FULL));
    }

    #[test]
    fn the_clock_and_the_date_are_shown_as_the_monitor_has_them_wherever_they_are() {
        use crate::bar::parts::Side;
        let mut bar = BarMon { style: STYLE_FULL, date: false, ..Default::default() };
        let mut parts = bar.arranged();
        assert!(parts.shows(Part::Clock) && !parts.shows(Part::Date));
        bar.arrange(parts);
        assert_eq!((bar.parts, bar.clock, bar.date), (None, true, false), "as usual but for that");
        parts.put(Part::Date, Side::Right, None);
        parts.change(Part::Date, |s| s.shown = true);
        parts.change(Part::Clock, |s| s.shown = false);
        bar.arrange(parts);
        assert_eq!((bar.clock, bar.date, bar.arranged()), (false, true, parts));
        assert_eq!(BarMon::read(&bar.kept(), &BarMon::default()), bar);
    }

    /// A bar that was there before stays as it was.
    #[test]
    fn the_bar_is_curved_and_has_its_space_where_nothing_was_chosen() {
        let bar = |v: serde_json::Value| { let b = BarPrefs::read(&v).of("A"); (b.style, b.reserve, b.clock_mode) };
        assert_eq!(bar(serde_json::Value::Null), (STYLE_CURVED, true, 0));
        let other = |shared: serde_json::Value| { let mut v = shared; v["monitors"] = serde_json::json!({"B": {"style": 0}}); bar(v) };
        assert_eq!(other(serde_json::json!({"clock_mode": 2, "reserve": false})), (STYLE_CURVED, true, 2));
        let had = |a: serde_json::Value| bar(serde_json::json!({"clock_mode": 0, "reserve": false, "monitors": {"A": a}}));
        assert_eq!(had(serde_json::json!({"clock": true})), (STYLE_NOTCH, false, 0), "from before there were styles");
        assert_eq!(had(serde_json::json!({"style": 0, "reserve": false, "clock_mode": 1})), (STYLE_NOTCH, false, 1));
        let all = BarPrefs::read(&serde_json::Value::Null);
        assert_eq!(all, BarPrefs::default());
    }

    #[test]
    fn steps_snap_and_clamp() {
        assert_eq!(snap(1.499_99), 1.5);
        assert_eq!(snap(9.0), 3.0);
        assert!(STEPS.contains(&1.0));
    }
}
