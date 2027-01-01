//! Wallpapers (niri; Hyprland keeps hyprpaper): one background surface per
//! monitor, to which a new wallpaper comes in one of many ways
//! (`services::arrival`), auto-rotating on a timer if you like — and the picker (`xiq wallpaper picker`, or the
//! bar's right-click menu): every wallpaper in the folder with the
//! auto-rotate settings beneath (`carousel`).
//!
//! A wallpaper at rest costs no memory here: the pixels exist only while a
//! frame is drawn or a new one arrives (the old image is decoded again for
//! that), then the buffers are released — the compositor keeps the picture.

use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use crate::services::arrival::{Arrival, Field};
use crate::services::wallpaper::{list, Done, Job};
use crate::ui::anim::Tween;

/// How long a new one takes to arrive.
const ARRIVE_S: f32 = crate::services::arrival::LASTS_S;
/// A colour you changed eases over this.
const COLOUR_S: f32 = 0.35;
/// The same on a compositor whose window with the focus is on another
/// monitor now, one with colours of its own.
const REFOCUS_S: f32 = 0.15;
/// Auto-rotate choices (minutes).
pub const INTERVALS: [u32; 5] = [1, 3, 5, 15, 30];

/// Saved settings (`$XDG_STATE_HOME/xiq/wallpaper.json`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WallSettings {
    pub dir: PathBuf,
    pub current: Option<PathBuf>,
    pub auto: bool,
    pub minutes: u32,
    pub shuffle: bool,
    /// Each monitor its own wallpaper (and its own rotation — on the one
    /// shared timer, so they always change together).
    pub per_monitor: bool,
    /// Per monitor (by output name), when `per_monitor`.
    pub monitors: std::collections::BTreeMap<String, PathBuf>,
    /// When rotation next changes the wallpaper (unix seconds), so a
    /// restart carries on the countdown instead of starting it over.
    pub next_at: Option<u64>,
    /// Take the accent colours from each monitor's wallpaper.
    pub match_colours: bool,
    /// Which accent candidate you chose, per wallpaper (path -> index).
    pub accent_picks: std::collections::BTreeMap<String, u8>,
}

pub(super) fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn state_file() -> Option<PathBuf> {
    crate::services::state::file("wallpaper.json")
}

impl WallSettings {
    /// The default folder: the first of `config::WALLPAPER_DIRS` that has images.
    pub(super) fn default_dir() -> PathBuf {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        N::WALLPAPER_DIRS
            .iter()
            .map(|d| home.join(d))
            .find(|d| !list(d).is_empty())
            .unwrap_or_else(|| home.join(N::WALLPAPER_DIRS[0]))
    }

    pub fn load() -> Self {
        let v: serde_json::Value = state_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            dir: v["dir"].as_str().map(PathBuf::from).unwrap_or_else(Self::default_dir),
            current: v["current"].as_str().map(PathBuf::from).filter(|p| p.is_file()),
            auto: v["auto"].as_bool().unwrap_or(true),
            minutes: v["minutes"].as_u64().map(|m| m as u32).filter(|m| INTERVALS.contains(m)).unwrap_or(3),
            shuffle: v["shuffle"].as_bool().unwrap_or(true),
            per_monitor: v["per_monitor"].as_bool().unwrap_or(false),
            monitors: v["monitors"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, p)| Some((k.clone(), PathBuf::from(p.as_str()?))))
                .filter(|(_, p)| p.is_file())
                .collect(),
            next_at: v["next_at"].as_u64(),
            match_colours: v["match_colours"].as_bool().unwrap_or(false),
            accent_picks: v["accent_picks"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, i)| Some((k.clone(), i.as_u64()? as u8)))
                .collect(),
        }
    }

    /// What monitor `name` shows.
    pub fn current_for(&self, name: &str) -> Option<PathBuf> {
        if self.per_monitor {
            if let Some(p) = self.monitors.get(name) {
                return Some(p.clone());
            }
        }
        self.current.clone()
    }

    pub fn save(&self) {
        let Some(path) = state_file() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let v = serde_json::json!({
            "dir": self.dir, "current": self.current, "auto": self.auto,
            "minutes": self.minutes, "shuffle": self.shuffle,
            "per_monitor": self.per_monitor, "monitors": self.monitors,
            "next_at": self.next_at, "match_colours": self.match_colours,
            "accent_picks": self.accent_picks,
        });
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

/// One monitor's wallpaper state.
#[derive(Default)]
pub struct WallOut {
    /// What's on screen.
    shown: Option<PathBuf>,
    /// The change in progress: decoded old / new pictures, how the new one
    /// comes, and how far it is.
    want: Option<PathBuf>,
    old_px: Option<Arc<Vec<u32>>>,
    new_px: Option<Arc<Vec<u32>>>,
    need_old: bool,
    field: Option<Arc<Field>>,
    fade: Option<Tween>,
    /// How far it was in the frame before.
    drawn: Option<f32>,
    /// Release the buffers once the last frame is shown.
    drop_at: Option<Instant>,
    /// Size the decode was for.
    size: (u32, u32),
    /// The wallpaper's colours (primary, secondary rgb): the shown one's,
    /// and the incoming one's (taking over as it fades in).
    pub colours: Option<crate::services::wallpaper::Palette>,
    next_colours: Option<crate::services::wallpaper::Palette>,
    /// The wallpaper `colours` belong to (whose accent pick applies).
    colours_of: Option<PathBuf>,
    /// What this monitor draws with now (primary, secondary), easing from
    /// `col_from` to `col_to` — with the wallpaper's fade, or quicker for a
    /// colour you picked.
    pub col_shown: Option<([u8; 4], [u8; 4])>,
    col_from: Option<([u8; 4], [u8; 4])>,
    col_to: Option<([u8; 4], [u8; 4])>,
    col_t: Option<Tween>,
}

impl WallOut {
    /// How long its colours take to turn: with a wallpaper that arrives, as
    /// long as that does.
    fn turn_s(&self) -> f32 {
        if self.fade.as_ref().is_some_and(|t| t.is_active()) { self.lasts() } else { COLOUR_S }
    }

    /// How long the wallpaper that arrives takes to: some ways have more to
    /// show than others.
    fn lasts(&self) -> f32 {
        self.field.as_ref().map_or(ARRIVE_S, |f| f.lasts())
    }
}

impl WallOut {
    /// The picture that shows, or is on its way.
    pub fn picture(&self) -> Option<&std::path::Path> {
        self.want.as_deref().or(self.shown.as_deref())
    }
}

/// Deterministic-enough pick for shuffle (no rand crate): time-seeded,
/// `salt` keeps monitors picking at the same instant apart.
fn pick_other(n: usize, not: Option<usize>, salt: u64) -> usize {
    if n <= 1 {
        return 0;
    }
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = t ^ 0x9E37_79B9_7F4A_7C15 ^ salt.wrapping_mul(0xD1B5_4A32_D192_ED03);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    let mut i = (x % n as u64) as usize;
    if Some(i) == not {
        i = (i + 1) % n;
    }
    i
}

/// Whether wallpapers are xiq's job: wherever it can put a surface behind
/// the windows (niri, xic, ...), except under Hyprland, which runs hyprpaper.
fn draws_wallpapers(layer_shell: bool, compositor: Option<&str>) -> bool {
    layer_shell && compositor != Some("hyprland")
}

impl AppState {
    pub(super) fn wallpaper_enabled(&self) -> bool {
        let compositor = self.backend.as_ref().map(|b| b.name());
        N::WALLPAPER && draws_wallpapers(self.layer_shell.is_some(), compositor)
    }

    pub fn wall_fd(&self) -> Option<std::os::fd::RawFd> {
        self.wall_loader.as_ref().map(|l| l.fd())
    }

    /// Set the wallpaper (and remember it): on monitor `out` alone when
    /// each monitor has its own, else everywhere. Restarts the one shared
    /// rotation timer, so monitors keep changing together.
    pub(super) fn set_wallpaper(&mut self, path: PathBuf, out: Option<usize>) {
        let targets: Vec<usize> = match out.filter(|_| self.wall.per_monitor) {
            Some(i) => vec![i],
            None => (0..self.outs.len()).collect(),
        };
        for &i in &targets {
            let Some(o) = self.outs.get(i) else { continue };
            if self.wall.per_monitor && !o.name.is_empty() {
                self.wall.monitors.insert(o.name.clone(), path.clone());
            }
        }
        if out.is_none() || !self.wall.per_monitor {
            self.wall.current = Some(path.clone());
        }
        // A change (by hand or by rotation) restarts the countdown.
        self.restart_wall_timer();
        // One way for all monitors, out of the card that was picked if one was.
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let how = (self.panels.arrival.this_time(seed), self.wall_from.take().unwrap_or((0.5, 0.5)), seed);
        for i in targets {
            if i < self.outs.len() {
                self.outs[i].wall.want = Some(path.clone());
                self.request_wall(i, how);
            }
        }
        self.dirty_carousel();
    }

    /// Wallpapers come from `dir` from now on, if it has any. Where one from
    /// elsewhere shows, one of them does at once.
    pub(super) fn wallpapers_from(&mut self, dir: PathBuf) -> bool {
        let there = list(&dir);
        if there.is_empty() {
            return false;
        }
        self.wall.dir = dir;
        self.wall.save();
        let from_there = |o: &Out| self.wall.current_for(&o.name).is_some_and(|p| there.contains(&p));
        if self.wallpaper_enabled() && !self.outs.iter().all(from_there) {
            self.step_wallpaper(1, None);
        }
        true
    }

    /// The next / previous wallpaper (`xiq wallpaper next|prev`, rotation):
    /// on monitor `out` (each its own), or every monitor — each stepping
    /// from its own wallpaper when they differ.
    pub(super) fn step_wallpaper(&mut self, dir: i32, out: Option<usize>) {
        let paths = list(&self.wall.dir);
        if paths.is_empty() {
            return;
        }
        let pick = |cur: Option<usize>, salt: u64| {
            if self.wall.shuffle && dir > 0 {
                pick_other(paths.len(), cur, salt)
            } else {
                match cur {
                    Some(c) => (c as i32 + dir).rem_euclid(paths.len() as i32) as usize,
                    None => 0,
                }
            }
        };
        let pos = |p: Option<PathBuf>| p.and_then(|c| paths.iter().position(|x| *x == c));
        if !self.wall.per_monitor {
            let i = pick(pos(self.wall.current.clone()), 0);
            return self.set_wallpaper(paths[i].clone(), None);
        }
        let targets: Vec<usize> = match out {
            Some(i) => vec![i],
            None => (0..self.outs.len()).collect(),
        };
        let mut taken: Vec<usize> = Vec::new();
        let mut picks = Vec::new();
        for i in targets {
            let Some(o) = self.outs.get(i) else { continue };
            let mut k = pick(pos(self.wall.current_for(&o.name)), i as u64 + 1);
            // Shuffling several at once: not the same picture twice.
            if self.wall.shuffle && dir > 0 && paths.len() > taken.len() {
                while taken.contains(&k) {
                    k = (k + 1) % paths.len();
                }
            }
            taken.push(k);
            picks.push((i, k));
        }
        for (i, k) in picks {
            self.set_wallpaper(paths[k].clone(), Some(i));
        }
    }

    /// Ask the worker for what output `i` needs (once its size is known), the
    /// new picture coming that way, from there.
    fn request_wall(&mut self, i: usize, (way, from, seed): (Arrival, (f32, f32), u32)) {
        let Some((w, h)) = self.outs[i].drop(Kind::Wall).surf.conf else { return };
        let (Some(loader), Some(want)) = (self.wall_loader.as_ref(), self.outs[i].wall.want.clone()) else { return };
        let o = &mut self.outs[i].wall;
        o.size = (w, h);
        o.new_px = None;
        o.old_px = None;
        (o.field, o.drawn) = (None, None);
        // It takes the place of what's shown (decoded again: nothing is kept).
        o.need_old = o.shown.as_ref().is_some_and(|s| *s != want);
        if o.need_old {
            loader.send(Job::Field { way, w, h, out: i, from, seed });
            loader.send(Job::Full { path: o.shown.clone().unwrap(), w, h, out: i });
        }
        loader.send(Job::Full { path: want, w, h, out: i });
    }

    /// Decoded pictures / thumbnails arrived.
    pub fn on_wall_readable(&mut self) {
        let Some(loader) = self.wall_loader.as_ref() else { return };
        for done in loader.take() {
            match done {
                Done::Full { path, out, px, w, h, pal } => {
                    if std::env::var_os("XIQ_DEBUG_WALL").is_some() {
                        eprintln!("wall[{out}] decoded {} {w}x{h} ok={}", path.display(), px.is_some());
                    }
                    let Some(o) = self.outs.get_mut(out).map(|o| &mut o.wall) else { continue };
                    if o.size != (w, h) {
                        continue; // stale (the monitor changed size since)
                    }
                    if o.want.as_ref() == Some(&path) && o.new_px.is_none() {
                        o.next_colours = pal;
                        o.new_px = px;
                    } else if o.shown.as_ref() == Some(&path) && o.need_old {
                        o.old_px = px;
                    }
                    // (How it comes was worked out before both.)
                    let ready = o.new_px.is_some() && (!o.need_old || o.old_px.is_some());
                    if ready {
                        let mut t = Tween::new(0.0, o.lasts());
                        t.to(1.0);
                        o.fade = if o.need_old { Some(t) } else { None };
                        let colours_changed = o.colours != o.next_colours || o.colours_of != o.want;
                        o.colours = o.next_colours.clone();
                        o.colours_of = o.want.clone();
                        self.outs[out].drop_mut(Kind::Wall).surf.change = Change::Full;
                        if colours_changed && self.wall.match_colours {
                            // Its xiq takes on the new wallpaper's colours.
                            self.outs[out].dirty_all();
                        }
                    }
                }
                Done::Field { out, w, h, field } => {
                    if let Some(o) = self.outs.get_mut(out).map(|o| &mut o.wall).filter(|o| o.size == (w, h)) {
                        o.field = Some(field);
                    }
                }
                Done::Thumb { path, px } => self.on_thumb(path, px),
                Done::Sharp { path, px } => self.on_sharp(path, px),
            }
        }
    }

    /// Per frame: fades, carousel motion, rotation, releasing buffers.
    pub(super) fn step_wallpaper_anim(&mut self, dt: f32) -> bool {
        let mut moved = false;
        let now = Instant::now();
        for i in 0..self.outs.len() {
            let o = &mut self.outs[i].wall;
            let fading = o.fade.as_mut().map(|t| t.step(dt));
            moved |= fading == Some(true);
            let release = o.drop_at.is_some_and(|t| now >= t);
            if release {
                o.drop_at = None;
            }
            if fading.is_some() {
                self.outs[i].drop_mut(Kind::Wall).surf.change = Change::Full;
            }
            if release {
                // At rest: the decoded pictures are gone already; the idle
                // shm buffer's memory goes back too (the shown one stays —
                // the compositor reads it again).
                let s = &self.outs[i].drop(Kind::Wall).surf;
                match s.buffers.as_ref() {
                    Some(b) if b.free_slot().is_some() => b.release_idle(),
                    // Not released yet: try again shortly.
                    Some(_) => self.outs[i].wall.drop_at = Some(now + Duration::from_millis(500)),
                    None => {}
                }
                self.trim_due = true;
            }
        }
        if self.wall.auto && self.wall_next_at.is_none() && self.wallpaper_enabled() {
            // Carry on a saved countdown (xiq restarted, a new login); due
            // while away: change shortly.
            let full = self.wall.minutes as u64 * 60;
            match self.wall.next_at {
                Some(at) if at.saturating_sub(unix_now()) <= full => {
                    let left = at.saturating_sub(unix_now()).max(2);
                    self.wall_next_at = Some(now + Duration::from_secs(left));
                }
                _ => self.restart_wall_timer(),
            }
        }
        if self.wall_next_at.is_some_and(|t| now >= t) && self.wallpaper_enabled() {
            // One timer for all: every monitor changes at the same moment.
            self.step_wallpaper(1, None);
        }
        moved |= self.step_carousel(dt);
        moved |= self.step_xlip(dt);
        moved |= self.step_xsboard(dt);
        moved |= self.step_dock(dt);
        moved |= self.step_previews(dt);
        moved |= self.step_colours(dt);
        moved
    }

    pub(super) fn wallpaper_active(&self) -> bool {
        self.outs.iter().any(|o| o.wall.fade.as_ref().is_some_and(|t| t.is_active()) || o.wall.drop_at.is_some())
            || self.carousel_active()
            || self.xlip_active()
            || self.xsboard_active()
            || self.dock_active()
            || self.previews.active()
            || self.outs.iter().any(|o| o.wall.col_t.is_some())
    }

    /// The colours monitor `i` draws with: its wallpaper's (secondary at
    /// the theme's own alpha), when matching is on.
    pub(super) fn wall_colours(&self, i: usize) -> Option<([u8; 4], [u8; 4])> {
        if !self.wall.match_colours {
            return None;
        }
        let o = &self.outs.get(i)?.wall;
        let pal = o.colours.as_ref()?;
        let picked = o.colours_of.as_ref().and_then(|p| self.wall.accent_picks.get(&p.to_string_lossy().to_string())).copied();
        let bg = N::bg();
        let (p, s) = pal.taken(picked, [bg[0], bg[1], bg[2]])?;
        let a = N::theme_track()[3];
        Some(([p[0], p[1], p[2], 255], [s[0], s[1], s[2], a]))
    }

    /// Per frame: ease each monitor's colours towards what they should be
    /// (its wallpaper's when matching, else the theme's).
    pub(super) fn step_colours(&mut self, dt: f32) -> bool {
        let mut moved = false;
        let mut turned = false;
        for i in 0..self.outs.len() {
            let target = self.colours_of(i);
            let o = &mut self.outs[i].wall;
            if o.col_to != Some(target) {
                turned = true;
                // Start from what's on screen now (mid-ease included).
                o.col_from = Some(o.col_shown.unwrap_or(target));
                o.col_to = Some(target);
                let mut t = Tween::new(0.0, o.turn_s());
                t.to(1.0);
                o.col_t = Some(t);
            }
            let Some(t) = o.col_t.as_mut() else { continue };
            t.step(dt);
            // (xic turns the windows' along the same curve.)
            let k = t.value().clamp(0.0, 1.0);
            let (Some(a), Some(b)) = (o.col_from, o.col_to) else { continue };
            let mix = |x: [u8; 4], y: [u8; 4]| std::array::from_fn(|j| (x[j] as f32 + (y[j] as f32 - x[j] as f32) * k).round() as u8);
            let shown = (mix(a.0, b.0), mix(a.1, b.1));
            if o.col_shown != Some(shown) {
                o.col_shown = Some(shown);
                self.outs[i].dirty_all();
                moved = true;
            }
            if !self.outs[i].wall.col_t.as_ref().is_some_and(|t| t.is_active()) {
                self.outs[i].wall.col_t = None;
            }
        }
        // (A compositor that is told hears of it now, not at the next tick.)
        if turned {
            self.theme_backend();
        }
        moved
    }

    /// How long monitor `i`'s colours are still on their way.
    pub(super) fn colours_take(&self, i: usize) -> std::time::Duration {
        let Some(o) = self.outs.get(i).map(|o| &o.wall) else { return Default::default() };
        let left = match o.col_to {
            // They set out with the next picture.
            Some(to) if to != self.colours_of(i) => o.turn_s(),
            _ => o.col_t.as_ref().map(Tween::left).filter(|s| *s > 0.0).unwrap_or(REFOCUS_S),
        };
        std::time::Duration::from_secs_f32(left)
    }

    /// What monitor `i` is to be drawn in: its wallpaper's or the theme's.
    fn colours_of(&self, i: usize) -> ([u8; 4], [u8; 4]) {
        // (No override outside drawing. Frosted only as it is drawn.)
        self.wall_colours(i).unwrap_or((N::accent_solid(), N::track()))
    }

    /// Monitor `i`'s wallpaper accent candidates as they'd look (on the
    /// current background), and which is in use (when matching).
    pub(super) fn wall_accent_options(&self, i: usize) -> (Vec<[u8; 4]>, Option<usize>) {
        let Some(o) = self.outs.get(i).map(|o| &o.wall) else { return (Vec::new(), None) };
        let Some(pal) = o.colours.as_ref() else { return (Vec::new(), None) };
        let bg = N::bg();
        let v = pal
            .accents
            .iter()
            .map(|a| {
                let (c, _) = crate::services::wallpaper::tones(*a, pal.secondary, [bg[0], bg[1], bg[2]]);
                [c[0], c[1], c[2], 255]
            })
            .collect::<Vec<_>>();
        let pick = self.wall.match_colours.then(|| {
            let k = o.colours_of.as_ref().and_then(|p| self.wall.accent_picks.get(&p.to_string_lossy().to_string())).copied().unwrap_or(0) as usize;
            k.min(v.len().saturating_sub(1))
        });
        (v, pick)
    }

    /// Colour picker: accent `k` from monitor `i`'s wallpaper. Matching:
    /// it's this wallpaper's pick; else it becomes the primary colour.
    pub(super) fn pick_wall_accent(&mut self, i: usize, k: usize) {
        let (opts, _) = self.wall_accent_options(i);
        let Some(&c) = opts.get(k) else { return };
        if self.wall.match_colours {
            if let Some(p) = self.outs.get(i).and_then(|o| o.wall.colours_of.clone()) {
                self.wall.accent_picks.insert(p.to_string_lossy().to_string(), k as u8);
                self.wall.save();
            }
        } else {
            N::Role::Primary.set(c);
            super::picker::save_theme();
            self.pick = super::picker::Pick::of(N::Role::Primary);
        }
        self.theme_backend_by_hand();
        self.redraw_all();
    }

    /// Start the rotation countdown afresh (or stop it, auto off) — and
    /// remember when it ends.
    pub(super) fn restart_wall_timer(&mut self) {
        let secs = self.wall.minutes as u64 * 60;
        self.wall_next_at = self.wall.auto.then(|| Instant::now() + Duration::from_secs(secs));
        self.wall.next_at = self.wall.auto.then(|| unix_now() + secs);
        self.wall.save();
    }

    /// When rotation next needs the loop.
    pub fn next_wall_deadline(&self) -> Option<Duration> {
        self.wall_next_at.map(|t| t.saturating_duration_since(Instant::now()))
    }

    /// Output `i`'s background surface: create, keep sized to the output,
    /// draw the picture (or how far the new one is).
    pub(super) fn render_wall(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        if !self.wallpaper_enabled() {
            self.outs[i].drop_mut(Kind::Wall).surf.change = Change::Nothing;
            return;
        }
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        {
            let d = self.outs[i].drop_mut(Kind::Wall);
            if d.surf.surface.is_none() {
                let id = sid(i, Kind::Wall);
                let surface = comp.create_surface(qh, id);
                let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Background, "xiq-wallpaper".into(), qh, id);
                layer.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
                layer.set_exclusive_zone(-1); // under everything, ignoring other zones
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                layer.set_size(0, 0);
                surface.set_buffer_scale(1);
                surface.commit();
                d.surf.surface = Some(surface);
                d.surf.layer = Some(layer);
                d.surf.change = Change::Nothing;
                return; // wait for the Configure (the output's size)
            }
        }
        let Some((w, h)) = self.outs[i].drop(Kind::Wall).surf.conf else {
            self.outs[i].drop_mut(Kind::Wall).surf.change = Change::Nothing;
            return;
        };
        // First time, or the output changed size: (re)decode for it.
        if self.outs[i].wall.size != (w, h) {
            let name = self.outs[i].name.clone();
            let want = self.outs[i].wall.want.clone().or(self.outs[i].wall.shown.clone()).or(self.wall.current_for(&name));
            match want {
                Some(p) => {
                    self.outs[i].wall.shown = None; // no fade into a new size
                    self.outs[i].wall.want = Some(p);
                    self.request_wall(i, (Arrival::Fade, (0.5, 0.5), 0));
                }
                None => {
                    if !list(&self.wall.dir).is_empty() {
                        self.step_wallpaper(1, Some(i));
                    }
                }
            }
            self.outs[i].drop_mut(Kind::Wall).surf.change = Change::Nothing;
            return;
        }
        let o = &self.outs[i].wall;
        let Some(new) = o.new_px.clone() else {
            self.outs[i].drop_mut(Kind::Wall).surf.change = Change::Nothing;
            return;
        };
        let old = o.old_px.clone();
        let t = o.fade.as_ref().map_or(1.0, |f| f.value());
        let done = o.fade.as_ref().is_none_or(|f| !f.is_active());
        let n = (w * h) as usize;
        let coming = o.field.clone().filter(|_| !done && old.as_ref().is_some_and(|o| o.len() >= n));
        // Only the rows that move on, once the first frame is there.
        let changed = coming.as_ref().zip(o.drawn).map(|(f, was)| {
            let rows = f.changed(was, t);
            Rect::new(0, rows.start, w, rows.end - rows.start)
        });
        let glow = N::accent_solid();
        let AppState { outs, shm, .. } = self;
        let Some(shm) = shm.as_ref() else { return };
        if changed.is_some_and(|r| r.h == 0) {
            outs[i].wall.drawn = Some(t);
            outs[i].drop_mut(Kind::Wall).surf.change = Change::Nothing;
            return;
        }
        let d = outs[i].drop_mut(Kind::Wall);
        if new.len() < n {
            d.surf.change = Change::Nothing;
            return;
        }
        let committed = d.surf.present(shm, &comp, qh, sid(i, Kind::Wall), vec![], changed, |b, clip| {
            let px = &mut b.px[..n];
            match (&coming, &old) {
                (Some(field), Some(old)) => field.draw(t, clip.y..clip.bottom(), (old, &new), px, glow),
                _ => px.copy_from_slice(&new[..n]),
            }
        });
        if committed {
            outs[i].wall.drawn = Some(t);
        }
        if std::env::var_os("XIQ_DEBUG_WALL").is_some() {
            eprintln!("wall[{i}] {w}x{h} present committed={committed} done={done} t={t:.2}");
        }
        if committed && done {
            let o = &mut outs[i].wall;
            o.shown = o.want.take();
            o.old_px = None;
            o.new_px = None;
            (o.fade, o.field, o.drawn) = (None, None, None);
            o.need_old = false;
            o.drop_at = Some(Instant::now() + Duration::from_millis(800));
            self.trim_due = true;
        }
    }

    /// `xiq wallpaper …`.
    pub(super) fn wallpaper_cmd(&mut self, w: crate::ipc::WallCmd) -> Result<String, String> {
        use crate::ipc::WallCmd;
        if !self.wallpaper_enabled() {
            return Err("xiq draws no wallpaper here (Hyprland runs hyprpaper)".into());
        }
        match w {
            // (Each monitor its own: the focused one.)
            WallCmd::Next => self.step_wallpaper(1, Some(self.focused_out())),
            WallCmd::Prev => self.step_wallpaper(-1, Some(self.focused_out())),
            WallCmd::Picker => {
                self.toggle_carousel(self.focused_out());
            }
            WallCmd::Set(p) => {
                let p = PathBuf::from(p);
                if !p.is_file() {
                    return Err(format!("no such file: {}", p.display()));
                }
                self.set_wallpaper(p, Some(self.focused_out()));
            }
            WallCmd::Auto(on) => {
                self.wall.auto = on.unwrap_or(!self.wall.auto);
                self.restart_wall_timer();
                self.dirty_carousel();
            }
        }
        let name = self.outs.get(self.focused_out()).map(|o| o.name.clone()).unwrap_or_default();
        Ok(self.wall.current_for(&name).map(|p| p.display().to_string()).unwrap_or_default())
    }

    /// The monitor with keyboard focus (else the first there is). A monitor
    /// that went keeps its slot and its name, and is never it.
    pub(super) fn focused_out(&self) -> usize {
        let there = |name: Option<&str>| self.outs.iter().position(|o| !o.gone && name.is_none_or(|n| o.name == n));
        there(Some(&self.model.comp.focused_output)).or_else(|| there(None)).unwrap_or(0)
    }

}

#[cfg(test)]
mod tests {
    #[test]
    fn wallpapers_are_drawn_under_niri_and_any_compositor_with_layers_but_hyprland() {
        use super::draws_wallpapers;
        assert!(draws_wallpapers(true, Some("niri")));
        // xic, and others xiq has no backend for.
        assert!(draws_wallpapers(true, None));
        assert!(!draws_wallpapers(true, Some("hyprland")));
        assert!(!draws_wallpapers(false, None));
        assert!(!draws_wallpapers(false, Some("niri")));
    }

    use super::*;

    #[test]
    fn shuffle_never_repeats_the_current_one() {
        for _ in 0..50 {
            assert_ne!(pick_other(5, Some(2), 0), 2);
            assert_ne!(pick_other(5, Some(2), 7), 2);
        }
        assert_eq!(pick_other(1, Some(0), 3), 0);
    }

    #[test]
    fn each_monitor_falls_back_to_the_shared_one() {
        let mut w = WallSettings { current: Some("/w/a.jpg".into()), ..Default::default() };
        w.monitors.insert("OUT-A".into(), "/w/b.jpg".into());
        // One for all: the map is ignored.
        assert_eq!(w.current_for("OUT-A"), Some("/w/a.jpg".into()));
        w.per_monitor = true;
        assert_eq!(w.current_for("OUT-A"), Some("/w/b.jpg".into()));
        assert_eq!(w.current_for("OUT-B"), Some("/w/a.jpg".into()));
    }

    /// Whatever the screen's rate, each of its frames shows the next step.
    #[test]
    fn an_arrival_goes_on_at_every_refresh() {
        let mut app = AppState { runner: None, ..Default::default() };
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        app.outs.push(Out::new(<wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade())));
        app.wall.auto = false;
        let mut fade = crate::ui::anim::Tween::new(0.0, ARRIVE_S);
        fade.to(1.0);
        app.outs[0].wall.fade = Some(fade);
        for frame in 0..100 {
            app.outs[0].drop_mut(Kind::Wall).surf.change = Change::Nothing;
            assert!(app.step_wallpaper_anim(1.0 / 165.0), "{frame}: under way");
            assert!(app.outs[0].drop(Kind::Wall).surf.change == Change::Full, "{frame}: has something new to show");
        }
    }
}
