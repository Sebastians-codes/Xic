//! The theme picker (any widget's menu → "Colours…"): four colours —
//! primary (fills), secondary (tracks), background, text — each from a hue /
//! saturation wheel, a brightness slider and an alpha slider, or a preset
//! swatch. Changes apply live and are saved when you let go, in
//! `$XDG_STATE_HOME/xiq/theme.json`.

use std::path::PathBuf;

use super::*;
use crate::config::Role;
use crate::ui::scene::{Align, HAlign, Item, Style};

pub const W: u32 = 304;
const PAD: u32 = 14;
const HEAD_H: u32 = 22;
const ROLE_H: u32 = 26;
const WHEEL_R: f32 = 86.0;
const SLIDER_H: u32 = 20;
const SWATCH_R: f32 = 9.0;
pub const H: u32 =
    PAD + HEAD_H + 6 + ROLE_H + 12 + 2 * WHEEL_R as u32 + 14 + SLIDER_H + 6 + SLIDER_H + 12 + 2 * SWATCH_R as u32 + PAD;

type Rgba = [u8; 4];

/// Presets per role (the theme's original colour first).
fn swatches(role: Role) -> [Rgba; 8] {
    match role {
        Role::Background => [
            N::BG,
            [0x14, 0x14, 0x15, 0xFF],
            [0x25, 0x25, 0x30, 0xFF],
            [0x1e, 0x20, 0x30, 0xFF],
            [0x2b, 0x2b, 0x2b, 0xFF],
            [0x00, 0x00, 0x00, 0xFF],
            [0x1c, 0x1c, 0x24, 0xB8], // glassy
            [0x1c, 0x1c, 0x24, 0x80],
        ],
        Role::Secondary => [
            N::TRACK,
            [0xff, 0xff, 0xff, 0x14],
            [0xff, 0xff, 0xff, 0x45],
            [0x60, 0x60, 0x79, 0xFF],
            [0xb4, 0xd4, 0xcf, 0x40],
            [0x7e, 0x98, 0xe8, 0x40],
            [0xd8, 0x64, 0x7e, 0x40],
            [0xf3, 0xbe, 0x7c, 0x40],
        ],
        Role::Primary | Role::Text => [
            N::FG,
            [0xb4, 0xd4, 0xcf, 0xFF], // teal
            [0x7e, 0x98, 0xe8, 0xFF], // periwinkle
            [0x6e, 0x94, 0xb2, 0xFF], // steel
            [0xd8, 0x64, 0x7e, 0xFF], // rose
            [0xf3, 0xbe, 0x7c, 0xFF], // amber
            [0x8f, 0xc7, 0x9a, 0xFF], // green
            [0xff, 0xff, 0xff, 0xFF], // white
        ],
    }
}

fn role_y() -> u32 {
    PAD + HEAD_H + 6
}

fn wheel_center() -> (f32, f32) {
    ((W / 2) as f32, (role_y() + ROLE_H + 12) as f32 + WHEEL_R)
}

fn value_rect() -> Rect {
    Rect::new(PAD, (wheel_center().1 + WHEEL_R) as u32 + 14, W - 2 * PAD, SLIDER_H)
}

fn alpha_rect() -> Rect {
    let v = value_rect();
    Rect::new(PAD, v.bottom() + 6, W - 2 * PAD, SLIDER_H)
}

fn swatch_center(i: usize) -> (f32, f32) {
    let y = alpha_rect().bottom() + 12 + SWATCH_R as u32;
    let step = (W - 2 * PAD) as f32 / 8.0;
    (PAD as f32 + step * (i as f32 + 0.5), y as f32)
}

/// The picker state: which role, its colour as HSV, its alpha.
#[derive(Clone, Copy, Debug)]
pub struct Pick {
    pub role: Role,
    pub hsv: (f32, f32, f32),
    pub alpha: u8,
}

impl Default for Pick {
    fn default() -> Self {
        Self::of(Role::Primary)
    }
}

impl Pick {
    pub fn of(role: Role) -> Self {
        let c = role.get();
        Self { role, hsv: N::to_hsv(c), alpha: c[3] }
    }

    pub fn color(&self) -> Rgba {
        let (h, s, v) = self.hsv;
        let mut c = N::hsv(h, s, v);
        c[3] = if self.role == Role::Primary { 0xFF } else { self.alpha };
        c
    }
}

/// A slider row: small label, track filled with `fill`, knob.
#[allow(clippy::too_many_arguments)]
fn slider(items: &mut Vec<Item>, hits: &mut Vec<Hit>, r: Rect, label: &str, frac: f32, fill: Rgba, t: Target, hover: Option<Target>) {
    items.push(Item::Text {
        rect: Rect::new(r.x, r.y, 44, r.h),
        text: label.to_uppercase(),
        color: N::dim(),
        size: 10.0,
        family: Family::Sans,
        tracking: 1.2,
        halign: HAlign::Left,
        valign: Align::Center,
        clip: false,
        tag: None,
    });
    let track = Rect::new(r.x + 50, r.y + r.h / 2 - 3, r.w - 56, 6);
    // Neutral controls: only the picker's text and background follow the
    // theme, so its tools never change under you as you pick.
    items.push(Item::Panel { rect: track, style: Style::default().bg([0xff, 0xff, 0xff, 0x29]).radius(3.0), tag: None });
    let f = (track.w as f32 * frac.clamp(0.0, 1.0)).round() as u32;
    if f > 0 {
        items.push(Item::Panel { rect: Rect::new(track.x, track.y, f, track.h), style: Style::default().bg(fill).radius(3.0), tag: None });
    }
    let k = if hover == Some(t) { 8.0 } else { 7.0 };
    items.push(Item::Pill { x: (track.x + f) as f32 - k, y: (track.y + 3) as f32 - k, w: 2.0 * k, h: 2.0 * k, color: [0xee, 0xee, 0xee, 0xff] });
    hits.push(Hit { area: r, track, target: t });
}

/// The picker's display list and targets (it wears the theme it edits).
/// `wall`: accent candidates from this monitor's wallpaper (shown for the
/// primary, in the alpha row it doesn't use), and which one is in use.
pub fn layout(p: &Pick, hover: Option<Target>, fonts: &FontSet, wall: &[Rgba], wall_pick: Option<usize>) -> (Vec<Item>, Vec<Hit>) {
    let (h, s, v) = p.hsv;
    let color = p.color();
    let opaque = [color[0], color[1], color[2], 0xFF];
    let (fg, dim) = (N::fg(), N::dim());
    let mut items = vec![Item::Panel { rect: Rect::new(0, 0, W, H), style: Style::default().bg(N::menu_bg()).radius(14.0), tag: None }];
    let mut hits = Vec::new();
    let text = |r: Rect, t: &str, c, size, tracking, halign| Item::Text {
        rect: r,
        text: fonts.elide(Family::Sans, t, size, r.w),
        color: c,
        size,
        family: Family::Sans,
        tracking,
        halign,
        valign: Align::Center,
        clip: false,
        tag: None,
    };
    items.push(text(Rect::new(PAD, PAD, 100, HEAD_H), "COLOURS", dim, 11.0, 1.5, HAlign::Left));
    let hex = if color[3] == 0xFF {
        format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", color[0], color[1], color[2], color[3])
    };
    items.push(text(Rect::new(W - PAD - 120, PAD, 94, HEAD_H), &hex, fg, 12.0, 0.0, HAlign::Right));
    items.push(Item::Panel { rect: Rect::new(W - PAD - 18, PAD + 2, 18, 18), style: Style::default().bg(color).radius(9.0), tag: None });

    // Role switch: four segments, each with its colour dot.
    // Segments sized to their labels, the spare room shared out.
    let natural: Vec<u32> = Role::ALL.iter().map(|r| fonts.measure(Family::Sans, r.label(), 11.0, 0.0) + 26).collect();
    let spare = (W - 2 * PAD).saturating_sub(natural.iter().sum()) / 4;
    let mut rx = PAD;
    for (i, role) in Role::ALL.iter().enumerate() {
        let rw = natural[i] + spare;
        let r = Rect::new(rx, role_y(), rw, ROLE_H);
        rx += rw;
        let t = Target::PickRole(i as u8);
        let on = *role == p.role;
        let bg = if on { [0xff, 0xff, 0xff, 0x24] } else if hover == Some(t) { [0xff, 0xff, 0xff, 0x12] } else { [0, 0, 0, 0] };
        items.push(Item::Panel { rect: Rect::new(r.x + 1, r.y, r.w - 2, r.h), style: Style::default().bg(bg).radius(8.0), tag: None });
        let c = role.get();
        items.push(Item::Pill { x: (r.x + 7) as f32, y: (r.y + r.h / 2 - 4) as f32, w: 8.0, h: 8.0, color: [c[0], c[1], c[2], 0xFF] });
        items.push(text(Rect::new(r.x + 18, r.y, r.w - 20, r.h), role.label(), if on { fg } else { dim }, 11.0, 0.0, HAlign::Left));
        hits.push(Hit { area: r, track: r, target: t });
    }

    // Wheel + marker.
    let (cx, cy) = wheel_center();
    // Always the full-brightness wheel (brightness is the slider below).
    items.push(Item::Wheel { cx, cy, r: WHEEL_R, value: 1.0 });
    let a = h * std::f32::consts::TAU;
    let (mx, my) = (cx + WHEEL_R * s * a.sin(), cy - WHEEL_R * s * a.cos());
    items.push(Item::Arc { cx: mx, cy: my, r: 7.0, width: 3.0, start: 0.0, sweep: std::f32::consts::TAU, color: [0xff, 0xff, 0xff, 0xff] });
    items.push(Item::Arc { cx: mx, cy: my, r: 9.5, width: 1.5, start: 0.0, sweep: std::f32::consts::TAU, color: [0, 0, 0, 0x99] });
    let wr = Rect::new((cx - WHEEL_R) as u32, (cy - WHEEL_R) as u32, 2 * WHEEL_R as u32, 2 * WHEEL_R as u32);
    hits.push(Hit { area: wr, track: wr, target: Target::PickWheel });

    slider(&mut items, &mut hits, value_rect(), "light", v, opaque, Target::PickValue, hover);
    if p.role != Role::Primary {
        slider(&mut items, &mut hits, alpha_rect(), "alpha", p.alpha as f32 / 255.0, color, Target::PickAlpha, hover);
    } else if !wall.is_empty() {
        // The wallpaper's accents, to pick from.
        let r = alpha_rect();
        items.push(text(Rect::new(r.x, r.y, 110, r.h), "WALLPAPER", dim, 10.0, 1.2, HAlign::Left));
        let (d, gap) = (16.0f32, 10.0f32);
        let n = wall.len() as f32;
        let mut x = (W - PAD) as f32 - n * d - (n - 1.0) * gap - 3.0;
        let cy = r.y as f32 + r.h as f32 / 2.0;
        for (k, c) in wall.iter().enumerate() {
            let t = Target::PickWall(k as u8);
            let (sx, sy) = (x + d / 2.0, cy);
            if wall_pick == Some(k) || hover == Some(t) {
                items.push(Item::Arc { cx: sx, cy: sy, r: d / 2.0 + 3.0, width: 1.5, start: 0.0, sweep: std::f32::consts::TAU, color: if wall_pick == Some(k) { fg } else { dim } });
            }
            items.push(Item::Pill { x, y: cy - d / 2.0, w: d, h: d, color: *c });
            let hr = Rect::new((x - 4.0) as u32, r.y, d as u32 + 8, r.h);
            hits.push(Hit { area: hr, track: hr, target: t });
            x += d + gap;
        }
    }

    for (i, c) in swatches(p.role).iter().enumerate() {
        let (sx, sy) = swatch_center(i);
        let t = Target::PickSwatch(i as u8);
        if *c == color || hover == Some(t) {
            items.push(Item::Arc { cx: sx, cy: sy, r: SWATCH_R + 3.0, width: 1.5, start: 0.0, sweep: std::f32::consts::TAU, color: fg });
        }
        // A faint ring so dark / translucent swatches still read.
        items.push(Item::Arc { cx: sx, cy: sy, r: SWATCH_R - 0.5, width: 1.0, start: 0.0, sweep: std::f32::consts::TAU, color: [0xff, 0xff, 0xff, 0x30] });
        items.push(Item::Pill { x: sx - SWATCH_R, y: sy - SWATCH_R, w: 2.0 * SWATCH_R, h: 2.0 * SWATCH_R, color: *c });
        let r = Rect::new((sx - SWATCH_R - 3.0) as u32, (sy - SWATCH_R - 3.0) as u32, 2 * SWATCH_R as u32 + 6, 2 * SWATCH_R as u32 + 6);
        hits.push(Hit { area: r, track: r, target: t });
    }
    (items, hits)
}

/// (hue, saturation) for a point on the wheel.
pub fn wheel_at(x: f64, y: f64) -> (f32, f32) {
    let (cx, cy) = wheel_center();
    let (dx, dy) = (x as f32 - cx, y as f32 - cy);
    let h = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0);
    (h, ((dx * dx + dy * dy).sqrt() / WHEEL_R).min(1.0))
}

fn theme_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("xiq/theme.json"))
}

/// "#rrggbb" or "#rrggbbaa" -> colour.
pub fn parse_hex(s: &str) -> Option<Rgba> {
    let s = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 0xFF]),
        8 => Some(v.to_be_bytes()),
        _ => None,
    }
}

fn hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
}

/// Load the saved theme (startup).
pub fn load_theme() {
    let v = theme_file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .unwrap_or_default();
    for role in Role::ALL {
        if let Some(c) = v[role.key()].as_str().and_then(parse_hex) {
            role.set(c);
        }
    }
    N::set_bar_look(v["bar_look"].as_u64().unwrap_or(0) as u8);
    N::set_outline_mode(v["outline"].as_u64().unwrap_or(0) as u8);
    N::set_shadows(v["shadow"].as_bool().unwrap_or(false));
    N::set_frost_accents(v["frost_accents"].as_bool().unwrap_or(false));
    N::set_frost_contents(v["frost_contents"].as_bool().unwrap_or(false));
    N::set_fps_cap(v["fps"].as_u64().map_or(0, |f| f.min(1000) as u16));
    N::set_snap(v["snap"].as_bool().unwrap_or(true));
    N::set_frost_on_blur(v["frost_on_blur"].as_bool().unwrap_or(true));
    N::set_secondary_manual(v["secondary_manual"].as_bool().unwrap_or(false));
}

pub fn save_theme() {
    let Some(path) = theme_file() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut m: serde_json::Map<String, serde_json::Value> = Role::ALL.iter().map(|r| (r.key().to_string(), hex(r.get()).into())).collect();
    m.insert("bar_look".into(), N::bar_look().into());
    m.insert("outline".into(), N::outline_mode().into());
    m.insert("shadow".into(), N::shadows().into());
    m.insert("frost_accents".into(), N::frost_accents().into());
    m.insert("frost_contents".into(), N::frost_contents().into());
    m.insert("fps".into(), N::fps_cap().into());
    m.insert("snap".into(), N::snap_on().into());
    m.insert("frost_on_blur".into(), N::frost_on_blur().into());
    m.insert("secondary_manual".into(), N::secondary_manual().into());
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, serde_json::Value::Object(m).to_string()).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}

/// The compositors' window borders and shadows follow xiq's theme: xiq
/// writes a small file each includes (`~/.config/niri/xiq.kdl`,
/// `~/.config/hypr/xiq.lua`, both git-ignored), and has them reload it.

/// The window border xiq's outline asks for: (active, inactive) colours as
/// RRGGBBAA hex, or `None` for off. xiq's own outline (`deco_for`: the
/// text colour at 22%, or the accent as drawn at 90%) at a little less, on
/// every window alike: xiq draws its line just inside the edge, over its
/// dark card, where it reads soft; the compositor draws a window's just
/// outside, over the wallpaper, where the same colour stood out far more.
fn border_colours(outline: u8, fg: Rgba, accent: Rgba) -> Option<(String, String)> {
    let h = |c: Rgba, a: f32| format!("{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], (c[3] as f32 * a) as u8);
    let c = match outline {
        1 => h(fg, 0.2),
        2 => h(accent, 0.8),
        _ => return None,
    };
    Some((c.clone(), c))
}

/// niri: the window border follows xiq's outline (off / subtle / accent),
/// the window shadows its shadow switch.
fn niri_theme(outline: u8, shadow: bool, fg: Rgba, accent: Rgba) -> String {
    let ring = match border_colours(outline, fg, accent) {
        Some((a, i)) => format!("    focus-ring {{ off; }}\n    border {{\n        on\n        width 1\n        active-color \"#{a}\"\n        inactive-color \"#{i}\"\n    }}\n"),
        None => "    focus-ring { off; }\n    border { off; }\n".to_string(),
    };
    let shadow = if shadow {
        "    shadow {\n        on\n        softness 24\n        spread 2\n        offset x=0 y=4\n        color \"#00000070\"\n    }\n"
    } else {
        "    shadow { off; }\n"
    };
    format!("// Written by xiq (Settings → Theme: outline, shadow, accent) — don't edit; config.kdl includes it.\nlayout {{\n{ring}{shadow}}}\n")
}

/// Hyprland: the same as niri — the active border from the outline, window
/// shadows from the shadow switch.
fn hypr_theme(outline: u8, shadow: bool, fg: Rgba, accent: Rgba) -> String {
    let (size, active, inactive) = match border_colours(outline, fg, accent) {
        Some((a, i)) => (1, format!("rgba({a})"), format!("rgba({i})")),
        None => (0, "rgba(00000000)".to_string(), "rgba(00000000)".to_string()),
    };
    format!(
        "-- Written by xiq (Settings → Theme: outline, shadow, accent) — don't edit; hyprland.lua loads it.\n\
         hl.config({{\n    general = {{\n        border_size = {size},\n        col = {{ active_border = \"{active}\", inactive_border = \"{inactive}\" }},\n    }},\n\
         \x20   decoration = {{ shadow = {{ enabled = {shadow} }} }},\n}})\n"
    )
}

/// Write `text` to `path` if it differs; true if it did.
fn write_if_changed(path: &std::path::Path, text: &str) -> bool {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return false;
    }
    let tmp = path.with_extension("xiq-tmp");
    std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, path).is_ok()
}

impl AppState {
    /// Bring niri's and Hyprland's theme files up to date (cheap when
    /// nothing changed: a compare). With the wallpaper's colours matched,
    /// the focused monitor's are the ones shown.
    pub(super) fn export_theme(&mut self) {
        self.theme_backend();
        let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else { return };
        let accent = self.theme_accent();
        // As xiq draws it: frosted with Settings → Theme's frosted accents.
        let accent = if N::frost_accents() || N::frost_contents() { N::frosted(accent) } else { accent };
        let fg = Role::Text.get();
        let hdir = home.join(".config/hypr");
        if hdir.is_dir() && write_if_changed(&hdir.join("xiq.lua"), &hypr_theme(N::outline_mode(), N::shadows(), fg, accent)) && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let _ = std::process::Command::new("hyprctl").arg("reload").stdout(std::process::Stdio::null()).status();
        }
        let ndir = home.join(".config/niri");
        // (niri watches its included files: it reloads by itself — asking it
        // to as well popped a "Reloaded the configuration" toast each time.)
        if ndir.is_dir() {
            write_if_changed(&ndir.join("xiq.kdl"), &niri_theme(N::outline_mode(), N::shadows(), fg, accent));
        }
    }

    /// The accent the theme goes by: with the wallpaper's colours matched,
    /// the focused monitor's.
    fn theme_accent(&self) -> Rgba {
        let wall = if self.wall.match_colours { self.outs.get(self.focused_out()).and_then(|o| o.wall.col_shown) } else { None };
        wall.map_or(N::accent_solid(), |(a, _)| a)
    }

    /// The same for a compositor that is told its colours (xic); nothing
    /// is sent that it has already. It gets where the colours are headed,
    /// not a step of the way there: it fades to each colour it is sent.
    pub(super) fn theme_backend(&self) {
        if let Some(backend) = &self.backend {
            let wall = self.wall_colours(self.focused_out());
            let accent = wall.map_or(N::accent_solid(), |(a, _)| a);
            backend.theme(accent, Role::Background.get());
        }
    }

    /// For an accent picked by hand: sent even if it was sent before, over
    /// whatever was set on the compositor since.
    pub(super) fn theme_backend_by_hand(&self) {
        if let Some(backend) = &self.backend {
            backend.theme_again();
        }
        self.theme_backend();
    }

    /// Set a theme colour and redraw everything.
    pub(super) fn apply_color(&mut self, role: Role, c: Rgba) {
        role.set(c);
        if role == Role::Secondary {
            // Picked by hand: it stops following the wallpaper.
            N::set_secondary_manual(true);
        }
        match role {
            Role::Primary => self.theme_backend_by_hand(),
            _ => self.theme_backend(),
        }
        self.dirty();
        for o in &mut self.outs {
            for d in o.drops.iter_mut() {
                d.surf.change = Change::Full;
            }
        }
    }

    /// Open the picker where the menu was (from its "Colours…").
    pub(super) fn open_picker(&mut self) {
        let Some(m) = self.menu else { return };
        self.pick = Pick::of(self.pick.role);
        // Open around the pointer (it starts inside: never stranded beside
        // a bigger panel), or centred if the pointer isn't on the menu.
        let o = &self.outs[m.out];
        let sh = if o.geom_w > 0 { o.geom_h * o.screen_w / o.geom_w } else { o.geom_h } as i32;
        let sw = o.screen_w as i32;
        let (cx, cy) = match self.pointer.filter(|p| p.kind == Kind::Menu && p.out == m.out) {
            // (The menu's surface starts up-left of it by its shadow room.)
            Some(p) => {
                let room = if N::shadows() { crate::ui::render::deco::SHADOW_MARGIN as i32 } else { 0 };
                let (ox, oy) = ((m.x - room).max(0), (m.y - room).max(0));
                (ox + p.x as i32, oy + p.y as i32)
            }
            None => (sw / 2, sh / 2 - H as i32 / 2 + 24),
        };
        let x = (cx - W as i32 / 2).clamp(0, (sw - W as i32).max(0));
        let y = (cy - 24).clamp(0, (sh - H as i32).max(0));
        self.outs[m.out].drop_mut(Kind::Menu).pos = None; // new size
        self.menu = Some(menu::Menu { picker: true, tray: false, x, y, ..m });
        self.outs[m.out].drop_mut(Kind::Menu).surf.change = Change::Full;
    }

    /// A press / drag on the picker at (x, y).
    pub(super) fn pick(&mut self, t: Target, track: Rect, x: f64, y: f64) {
        let p = &mut self.pick;
        let (h, s, v) = p.hsv;
        match t {
            Target::PickRole(i) => {
                *p = Pick::of(Role::ALL[i as usize % Role::ALL.len()]);
                if let Some(m) = self.menu {
                    self.outs[m.out].drop_mut(Kind::Menu).surf.change = Change::Full;
                }
                return;
            }
            Target::PickWheel => {
                // (Pointer back into the picker's own layout: the wheel's
                // area may sit shifted on the surface — the menu's shadow room.)
                let (cx0, cy0) = wheel_center();
                let ox = track.x as f64 - (cx0 - WHEEL_R) as u32 as f64;
                let oy = track.y as f64 - (cy0 - WHEEL_R) as u32 as f64;
                let (h, s) = wheel_at(x - ox, y - oy);
                p.hsv = (h, s, v);
            }
            Target::PickValue => p.hsv = (h, s, slider_frac(track, x)),
            Target::PickAlpha => p.alpha = (slider_frac(track, x) * 255.0).round() as u8,
            Target::PickSwatch(i) => {
                let c = swatches(p.role)[i as usize % 8];
                p.hsv = N::to_hsv(c);
                p.alpha = c[3];
            }
            _ => return,
        }
        let (role, c) = (p.role, p.color());
        self.apply_color(role, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips_and_hex_parses() {
        for c in swatches(Role::Primary) {
            let (h, s, v) = N::to_hsv(c);
            let back = N::hsv(h, s, v);
            for i in 0..3 {
                assert!((back[i] as i32 - c[i] as i32).abs() <= 1, "{c:?} -> {back:?}");
            }
        }
        assert_eq!(parse_hex("#ff8000"), Some([0xff, 0x80, 0x00, 0xff]));
        assert_eq!(parse_hex("#1c1c2480"), Some([0x1c, 0x1c, 0x24, 0x80]));
        assert_eq!(parse_hex("nope"), None);
    }

    #[test]
    fn wheel_maps_angle_to_hue_and_distance_to_saturation() {
        let (cx, cy) = wheel_center();
        let (h, s) = wheel_at(cx as f64, (cy - WHEEL_R) as f64);
        assert!(h.abs() < 0.01 || (h - 1.0).abs() < 0.01, "top is red: {h}");
        assert!((s - 1.0).abs() < 0.01);
        let (h, s) = wheel_at((cx + WHEEL_R / 2.0) as f64, cy as f64);
        assert!((h - 0.25).abs() < 0.01 && (s - 0.5).abs() < 0.01, "right, halfway: {h} {s}");
    }

    #[test]
    fn layout_fits_and_has_all_controls() {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
        let fonts = FontSet::new(p(), p());
        for role in Role::ALL {
            let (_, hits) = layout(&Pick::of(role), None, &fonts, &[[0xff, 0, 0, 0xff], [0, 0xff, 0, 0xff]], Some(0));
            assert_eq!(hits.iter().any(|h| h.target == Target::PickWall(1)), role == Role::Primary, "wallpaper accents for the primary");
            assert!(hits.iter().all(|h| h.area.right() <= W && h.area.bottom() <= H));
            let has = |t: Target| hits.iter().any(|h| h.target == t);
            assert!(has(Target::PickWheel) && has(Target::PickValue) && has(Target::PickRole(3)) && has(Target::PickSwatch(7)));
            assert_eq!(has(Target::PickAlpha), role != Role::Primary, "alpha for all but the (opaque) primary");
        }
    }

    /// `XIQ_PREVIEW=/path.ppm cargo test picker_preview -- --ignored`
    #[test]
    #[ignore]
    fn picker_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let p = Pick::of(Role::Primary);
        let wall = [[0xe8, 0x9a, 0x6c, 0xff], [0x5c, 0xb8, 0xd8, 0xff], [0xc4, 0x8c, 0xd8, 0xff]];
        let (items, _) = layout(&p, Some(Target::PickWall(2)), &fonts, &wall, Some(0));
        let mut fb = crate::ui::render::fb::Framebuf::new(W, H);
        fb.view().fill(0xFF_44_55_66);
        crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
        let mut out = format!("P6 {W} {H} 255\n").into_bytes();
        for y in 0..H {
            for x in 0..W {
                let p = fb.pixel(x, y);
                out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        std::fs::write(path, out).unwrap();
    }

    mod theme_sent {
        use super::*;
        use crate::services::compositor::{Backend, CompState, WinAction};
        use crate::services::wallpaper::{HueChroma, Palette};
        use std::sync::{Arc, Mutex};
        use wayland_client::protocol::wl_output::WlOutput;

        /// What the compositor was told: a colour, or `None` for "again".
        type Told = Arc<Mutex<Vec<Option<Rgba>>>>;

        #[derive(Default)]
        struct Recorder(Told, CompState);

        impl Backend for Recorder {
            fn name(&self) -> &'static str {
                "recorder"
            }
            fn fd(&self) -> std::os::fd::RawFd {
                -1
            }
            fn on_readable(&mut self) -> std::io::Result<bool> {
                Ok(false)
            }
            fn state(&self) -> &CompState {
                &self.1
            }
            fn focus_workspace(&self, _: i64) {}
            fn focus_window(&self, _: &str) {}
            fn window_action(&self, _: &str, _: WinAction) {}
            fn theme(&self, accent: Rgba, _: Rgba) {
                self.0.lock().unwrap().push(Some(accent));
            }
            fn theme_again(&self) {
                self.0.lock().unwrap().push(None);
            }
        }

        /// One monitor on an inert output, colours matched to its wallpaper.
        fn matched() -> (AppState, Told) {
            let mut app = AppState { runner: None, ..Default::default() };
            let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
            std::mem::forget(peer);
            let conn = wayland_client::backend::Backend::connect(sock).unwrap();
            let mut out = Out::new(<WlOutput as wayland_client::Proxy>::inert(conn.downgrade()));
            let hue = |h| HueChroma { h, c: 0.1 };
            out.wall.colours = Some(Palette { accents: vec![hue(30.0), hue(200.0)], secondary: hue(90.0) });
            app.outs.push(out);
            app.wall.match_colours = true;
            let told = Told::default();
            app.backend = Some(Box::new(Recorder(told.clone(), CompState::default())));
            (app, told)
        }

        #[test]
        fn a_new_wallpaper_colour_is_sent_once_at_the_start_of_its_fade() {
            let (mut app, told) = matched();
            let end = app.wall_colours(0).unwrap().0;
            app.outs[0].wall.col_shown = Some(([1, 2, 3, 255], [1, 2, 3, 255]));
            app.step_colours(0.01);
            app.theme_backend();
            app.step_colours(10.0);
            app.theme_backend();
            let sent = told.lock().unwrap().clone();
            assert!(sent.len() >= 2 && sent.iter().all(|c| *c == Some(end)), "{sent:?}, end {end:?}");
            assert_eq!(sent.len(), 3, "once as the colours turn, without waiting for a tick");
        }

        #[test]
        fn picking_an_accent_by_hand_sends_it_again() {
            let (mut app, told) = matched();
            app.pick_wall_accent(0, 1);
            let second = app.wall_colours(0).unwrap().0;
            assert_eq!(*told.lock().unwrap(), [None, Some(second)]);
            told.lock().unwrap().clear();
            app.apply_color(Role::Primary, Role::Primary.get());
            assert_eq!(*told.lock().unwrap(), [None, Some(second)]);
        }
    }
}
