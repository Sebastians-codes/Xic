//! Desktop widgets: a droplet panel (now playing, calendar) detached onto
//! the desktop. Click a panel's background to detach it: it peels off the
//! bar (fillets retract, top corners round, it drops away) and becomes a
//! card over the wallpaper, under windows (or on top, by choice) that you
//! drag anywhere. Right-click opens its menu (lock, layer, position
//! presets, close = back to the bar). While a widget exists, the bar
//! doesn't show that panel (nor, for now playing, the song droplet).
//!
//! Layer surfaces can't be moved by the compositor, so dragging moves the
//! surface's margins. Positions persist in `$XDG_STATE_HOME/xiq/widgets.json`.

use std::path::PathBuf;

use super::*;
use crate::bar::nowplaying::F;
use crate::ui::scene::Item;

/// Where a widget sits: output name + layer-surface margins (left, top).
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub output: String,
    pub x: i32,
    pub y: i32,
    /// Can't be dragged.
    pub locked: bool,
    /// Above windows (Top layer) instead of on the desktop (Bottom).
    pub top: bool,
    /// Design (index into `widgets::styles(kind)`).
    pub style: u8,
    /// Shown on every monitor, the copies following each other's changes.
    pub mirror: bool,
    /// Free size (Ctrl+drag), 1 = as designed.
    pub scale: f32,
    /// A backdrop's own size (Ctrl+drag stretches it); None = default.
    pub size: Option<(u32, u32)>,
    /// Background look: `LOOK_CARD`, `LOOK_GLASS` or `LOOK_CLEAR`.
    pub look: u8,
    /// Outline: 0 off, 1 subtle, 2 accent (as Settings → Theme's).
    pub outline: u8,
    /// A drop shadow under the card.
    pub shadow: bool,
    /// Soft shadows behind the text; `None` = automatic (on where there's
    /// no card behind it: the Clear look, the Wave player).
    pub text_shadow: Option<bool>,
    /// Frosted accents here (`None`: off — the theme's frosting is the shell's).
    pub frost_accent: Option<bool>,
    /// Frosted contents (all text and marks) here (`None`: off).
    pub frost_contents: Option<bool>,
    /// Grouped applets (the same id, on the same monitor) move as one.
    pub group: Option<u32>,
    /// The compositor's blur behind the card; `None` = with the Frosted
    /// look only (see [`Widget::blurred`]).
    pub blur: Option<bool>,
}

impl Widget {
    /// Blurred behind: as set, else with the Frosted look.
    pub fn blurred(&self) -> bool {
        self.blur.unwrap_or(self.look == LOOK_FROST)
    }
}

pub const LOOK_CARD: u8 = 0;
pub const LOOK_GLASS: u8 = 1;
pub const LOOK_CLEAR: u8 = 2;
/// Translucent card with the compositor blurring what's behind it.
pub const LOOK_FROST: u8 = 3;
pub const LOOKS: [&str; 4] = ["Card", "Glass", "Clear", "Frosted"];

/// Apply a background look to a widget's display list (after `card`):
/// glass makes the card translucent; clear removes it. (The text shadow is
/// drawn separately, blurred, when the applet is rendered.)
pub fn apply_look(items: &mut Vec<Item>, look: u8, text_shadow: bool) {
    match look {
        LOOK_GLASS => {
            if let Some(Item::Card { color, .. }) = items.first_mut() {
                color[3] = (color[3] as f32 * 0.62) as u8;
            }
        }
        LOOK_FROST => {
            // Lighter than glass: the blur behind does the work.
            if let Some(Item::Card { color, .. }) = items.first_mut() {
                color[3] = (color[3] as f32 * 0.45) as u8;
            }
        }
        LOOK_CLEAR => {
            if let Some(Item::Card { color, .. }) = items.first_mut() {
                color[3] = 0;
            }
        }
        _ => {}
    }
    let _ = text_shadow; // (drawn soft at render time: `deco::Cache::text_shadow`)
}

/// How close (px) a dragged card's edge must come to a snap line to land on it.
const SNAP: i32 = 12;

/// Snapping a dragged `card` (screen coordinates) on a `sw`×`sh` screen
/// whose top `top` px are the bar's: the nudge (dx, dy) that puts it on
/// the nearest line within [`SNAP`] — one `gap` from the screen's edges
/// and below the bar; one `gap` beside, above or below another card (or
/// lined up with its edges) when they're side by side / one above the
/// other. Each axis on its own; (0, 0) when nothing is near.
pub fn snap(card: Rect, sw: u32, sh: u32, top: u32, gap: u32, others: &[Rect]) -> (i32, i32) {
    let (x, y, w, h) = (card.x as i32, card.y as i32, card.w as i32, card.h as i32);
    let (g, sw, sh, top) = (gap as i32, sw as i32, sh as i32, top as i32);
    let mut xs = vec![g, sw - g - w];
    let mut ys = vec![top + g, sh - g - h];
    for o in others {
        let (ox, oy, ow, oh) = (o.x as i32, o.y as i32, o.w as i32, o.h as i32);
        // Side by side (their heights overlap, or nearly): beside it, or
        // lined up with its top / bottom.
        if y < oy + oh + g + SNAP && oy < y + h + g + SNAP {
            xs.extend([ox + ow + g, ox - g - w]);
            ys.extend([oy, oy + oh - h]);
        }
        // One above the other: below / above it, or lined up with its sides.
        if x < ox + ow + g + SNAP && ox < x + w + g + SNAP {
            ys.extend([oy + oh + g, oy - g - h]);
            xs.extend([ox, ox + ow - w]);
        }
    }
    let nearest = |at: i32, lines: &[i32]| lines.iter().map(|l| l - at).filter(|d| d.abs() <= SNAP).min_by_key(|d| d.abs()).unwrap_or(0);
    (nearest(x, &xs), nearest(y, &ys))
}

/// Free-size limits, and how far Ctrl+drag must travel to double it.
pub const SCALE_MIN: f32 = 0.5;
pub const SCALE_MAX: f32 = 2.5;
const SCALE_PER_PX: f32 = 1.0 / 300.0;

/// Detach animation length and how far the card drops away from the bar.
pub const DETACH_S: f32 = 0.42;
const DETACH_DROP: f32 = 28.0;

/// Where a position preset puts a widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

impl Preset {
    pub const ALL: [Preset; 5] = [Preset::TopLeft, Preset::TopRight, Preset::Center, Preset::BottomLeft, Preset::BottomRight];

    pub fn label(self) -> &'static str {
        match self {
            Preset::TopLeft => "Top left",
            Preset::TopRight => "Top right",
            Preset::BottomLeft => "Bottom left",
            Preset::BottomRight => "Bottom right",
            Preset::Center => "Center",
        }
    }

    /// Where a `bw`×`h` card goes on a `sw`×`sh` screen: the same gap
    /// from every edge (and below the bar), measured to the card itself. Cards
    /// already there (`others`, screen coordinates) are respected: the top
    /// presets stack downward below them, the bottom ones upward, center
    /// steps down past them. Returns the card's top-left corner.
    /// `g`: the gap (the compositor's, as snapping uses); `bar`: the top
    /// px the bar reserves.
    pub fn place(self, sw: i32, sh: i32, bw: i32, h: i32, others: &[Rect], g: i32, bar: i32) -> (i32, i32) {
        let (left, right) = (g, sw - g - bw);
        let (top, bottom) = (bar + g, sh - g - h);
        let (x, mut y) = match self {
            Preset::TopLeft => (left, top),
            Preset::TopRight => (right, top),
            Preset::BottomLeft => (left, bottom),
            Preset::BottomRight => (right, bottom),
            Preset::Center => ((sw - bw) / 2, (sh - h) / 2),
        };
        let down = !matches!(self, Preset::BottomLeft | Preset::BottomRight);
        // Step past whatever overlaps until clear (or out of room: then
        // the original spot, overlapping, beats going off screen).
        for _ in 0..=others.len() {
            let me = (x, y, x + bw, y + h);
            let hit = others.iter().find(|o| {
                let (ox, oy) = (o.x as i32, o.y as i32);
                me.0 < ox + o.w as i32 && ox < me.2 && me.1 < oy + o.h as i32 && oy < me.3
            });
            let Some(o) = hit else { return (x, y) };
            y = if down { o.y as i32 + o.h as i32 + g } else { o.y as i32 - g - h };
            if y < g || y + h > sh - g {
                break;
            }
        }
        match self {
            Preset::TopLeft | Preset::TopRight => (x, top),
            Preset::BottomLeft | Preset::BottomRight => (x, bottom),
            Preset::Center => (x, (sh - h) / 2),
        }
    }
}

/// A widget is one kind on one output: each monitor has its own set.
pub type WKey = (W, String);

/// The widgets on the desktop (.0), and the settings of ones sent back to
/// the bar (.1), restored when they're detached again.
#[derive(Default, Debug, PartialEq)]
pub struct Widgets(pub std::collections::BTreeMap<WKey, Widget>, pub std::collections::BTreeMap<WKey, Widget>);

/// A widget being dragged: which, and where in it the pointer grabbed.
#[derive(Clone, Copy, Debug)]
pub struct WidgetDrag {
    pub kind: Kind,
    pub out: usize,
    /// Where in the widget the pointer grabbed (absolute fallback).
    pub grab_x: f64,
    pub grab_y: f64,
    /// Widget margins when the drag began, and pointer travel since.
    pub start: (i32, i32),
    pub acc: (f64, f64),
    /// Following relative pointer deltas (else absolute motion).
    pub relative: bool,
    /// Ctrl+drag: the size when the drag began, and travel spent sizing.
    pub scale_start: f32,
    pub scale_acc: f64,
    /// Ctrl+drag on a backdrop: its size then, and the stretch since.
    pub size_start: (u32, u32),
    pub size_acc: (f64, f64),
}

fn state_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("xiq/widgets.json"))
}

impl Widgets {
    pub fn parse(json: &str) -> Self {
        let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        let read = |obj: &serde_json::Value| -> std::collections::BTreeMap<WKey, Widget> {
            obj.as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, w)| {
                    // null (older files) = not detached
                    let w = Widget {
                        output: w["output"].as_str()?.to_string(),
                        x: w["x"].as_i64()? as i32,
                        y: w["y"].as_i64()? as i32,
                        locked: w["locked"].as_bool().unwrap_or(false),
                        top: w["top"].as_bool().unwrap_or(false),
                        style: w["style"].as_u64().unwrap_or(0) as u8,
                        look: w["look"].as_u64().unwrap_or(0) as u8,
                        mirror: w["mirror"].as_bool().unwrap_or(false),
                        scale: (w["scale"].as_f64().unwrap_or(1.0) as f32).clamp(SCALE_MIN, SCALE_MAX),
                        size: w["size"].as_array().and_then(|a| Some((a.first()?.as_u64()? as u32, a.get(1)?.as_u64()? as u32))),
                        outline: w["outline"].as_u64().unwrap_or(0).min(2) as u8,
                        shadow: w["shadow"].as_bool().unwrap_or(false),
                        text_shadow: w["text_shadow"].as_bool(),
                        frost_accent: w["frost_accent"].as_bool(),
                        frost_contents: w["frost_contents"].as_bool(),
                        group: w["group"].as_u64().map(|g| g as u32),
                        blur: w["blur"].as_bool(),
                    };
                    // "kind@output" (older files: just "kind").
                    let kind = W::from_key(k.split('@').next()?)?;
                    Some(((kind, w.output.clone()), w))
                })
                .collect()
        };
        Self(read(&v), read(&v["closed"]))
    }

    pub fn to_json(&self) -> String {
        let write = |m: &std::collections::BTreeMap<WKey, Widget>| -> serde_json::Map<String, serde_json::Value> {
            m.iter()
                .map(|((k, out), w)| {
                    let v = serde_json::json!({
                        "output": w.output, "x": w.x, "y": w.y, "locked": w.locked, "top": w.top,
                        "style": w.style, "look": w.look, "mirror": w.mirror, "scale": w.scale, "size": w.size.map(|(a, b)| [a, b]),
                        "outline": w.outline, "shadow": w.shadow, "text_shadow": w.text_shadow, "frost_accent": w.frost_accent, "frost_contents": w.frost_contents,
                        "group": w.group, "blur": w.blur,
                    });
                    (format!("{}@{out}", k.key()), v)
                })
                .collect()
        };
        let mut m = write(&self.0);
        m.insert("closed".into(), serde_json::Value::Object(write(&self.1)));
        serde_json::Value::Object(m).to_string()
    }

    pub fn load() -> Self {
        state_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self) {
        if cfg!(test) {
            return; // (tests never touch the real widgets.json)
        }
        let Some(path) = state_file() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, self.to_json()).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }

    pub fn get(&self, kind: Kind, out: &str) -> Option<&Widget> {
        match kind {
            Kind::W(w) => self.0.get(&(w, out.to_string())),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, kind: Kind, out: &str) -> Option<&mut Widget> {
        match kind {
            Kind::W(w) => self.0.get_mut(&(w, out.to_string())),
            _ => None,
        }
    }

    /// `w` is out on monitor `out`.
    pub fn has_on(&self, w: W, out: &str) -> bool {
        self.0.contains_key(&(w, out.to_string()))
    }

    /// Apply `f` to (`w`, `out`), and — if it's mirrored — to its copies on
    /// the other monitors.
    pub fn edit(&mut self, w: W, out: &str, f: impl Fn(&mut Widget)) {
        let Some(me) = self.0.get_mut(&(w, out.to_string())) else { return };
        f(me);
        if me.mirror {
            for ((k, o), other) in self.0.iter_mut() {
                if *k == w && o != out && other.mirror {
                    f(other);
                }
            }
        }
    }
}

/// Targets that act when clicked; anything else on a panel or widget
/// (background, a calendar day, a sys section's background) detaches or
/// drags instead.
impl AppState {
    /// Monitor `i`'s workspaces for the workspaces applet: in order, with
    /// their windows' icons (loaded at the size they'll show).
    /// `zoom`: the applet's own size (Ctrl+drag), so icons load at the
    /// pixels they'll fill.
    pub(super) fn ws_views(&mut self, i: usize, zoom: f32) -> Vec<crate::widgets::ws::WsView> {
        let Some(name) = self.outs.get(i).map(|o| o.name.clone()) else { return Vec::new() };
        let px = crate::app::up(24, self.outs[i].ui_scale() * zoom.max(0.25));
        let spaces: Vec<_> = self.model.comp.on_output_named(&name).cloned().collect();
        let windows = self.model.comp.windows.clone();
        let apps = self.dock_apps_now();
        spaces
            .iter()
            .map(|w| {
                let mine: Vec<_> = windows.iter().filter(|x| x.ws_id == Some(w.id)).collect();
                let icons = mine
                    .iter()
                    .take(6)
                    .map(|x| {
                        let icon = crate::launcher::match_app(&apps, &x.app_id).map_or_else(|| x.app_id.clone(), |k| apps[k].icon.clone());
                        self.icons.as_mut().and_then(|ic| ic.get_px(&icon, px))
                    })
                    .collect();
                crate::widgets::ws::WsView {
                    id: w.id,
                    // Its name (e.g. pinned "6".."10" on a second monitor),
                    // else its place on this output.
                    label: if w.name.is_empty() { w.idx.to_string() } else { w.name.clone() },
                    active: w.active,
                    act: self.ws_anim.get(&w.id).map_or(w.active as u8 as f32, |a| a.active.value()),
                    urgent: w.urgent,
                    icons,
                    windows: mine.len(),
                }
            })
            .collect()
    }
}

pub fn is_control(t: Target) -> bool {
    !matches!(t, Target::CalDay(_) | Target::SysSection(_))
}

/// The panel's display list as a card `p` of the way through detaching
/// (1 = free-standing): the droplet's fillets retract over the first half,
/// its top corners round over the second.
pub fn card(items: &mut [Item], p: f32) {
    if let Some(Item::Droplet { x, w, ext, fillet, radius, .. }) = items.first().cloned() {
        // A widget's own look applies to the theme background (not the
        // bar's look, which the reused panel items were drawn with).
        let color = N::bg();
        items[0] = Item::Card {
            x,
            y: 0.0,
            w,
            h: ext,
            fillet: fillet * (1.0 - 2.0 * p).clamp(0.0, 1.0),
            top_radius: radius * (2.0 * p - 1.0).clamp(0.0, 1.0),
            radius,
            color,
        };
    }
}

/// How far above its resting place a card `p` of the way detached is. It
/// stays attached while its fillets retract (first half), then drops away
/// as its top corners round.
pub fn detach_lift(p: f32) -> i32 {
    let q = (2.0 * p - 1.0).clamp(0.0, 1.0);
    let q = 1.0 - (1.0 - q) * (1.0 - q); // ease out: falls, then settles
    (DETACH_DROP * (1.0 - q)).round() as i32
}

impl AppState {
    /// Detach panel `kind` (Np / Cal) on output `out` into a widget, right
    /// where the panel is: it peels off the bar in front of the panel.
    pub(super) fn detach(&mut self, kind: Kind, out: usize) {
        let (Some(&w), Some(g)) = (kind.widgets().first(), self.outs.get(out).and_then(|o| o.drop(kind).geom)) else {
            return;
        };
        self.add_widget(w, out, g.margin_left, N::BAR_H as i32);
        // Peeled off the bar: the song droplet goes with it (Settings can
        // put it back; the applet doesn't hide it by itself).
        if w == W::Np {
            let name = self.outs[out].name.clone();
            self.bar_prefs.edit(&name, |b| b.np = false);
        }
    }

    /// Detach sys panel section `w` (its background was clicked at `area`,
    /// sys panel coordinates) into its widget, at that spot.
    pub(super) fn detach_section(&mut self, w: W, out: usize, area: Rect) {
        let Some(g) = self.outs.get(out).and_then(|o| o.drop(Kind::Sys).geom) else { return };
        self.add_widget(w, out, g.margin_left + area.x as i32 - F as i32, N::BAR_H as i32 + area.y as i32);
    }

    /// A new backdrop on output `out`, in the middle of the screen (the
    /// first of the three that isn't out there yet).
    /// A workspaces applet on output `out` (centred near the top).
    pub(super) fn add_workspaces(&mut self, out: usize) -> bool {
        let Some(o) = self.outs.get(out) else { return false };
        if self.widgets.has_on(W::Ws, &o.name) {
            return false;
        }
        let (bw, _) = crate::widgets::body_size(W::Ws, 0, &crate::widgets::Ctx { ws: &[], ..self.widget_ctx() });
        let x = o.screen_w as i32 / 2 - bw as i32 / 2 - F as i32;
        self.add_widget(W::Ws, out, x, (N::BAR_H + 40) as i32);
        true
    }

    pub(super) fn add_backdrop(&mut self, out: usize) -> bool {
        let Some(o) = self.outs.get(out) else { return false };
        let Some(&w) = W::BACKDROPS.iter().find(|b| !self.widgets.has_on(**b, &o.name)) else { return false };
        let (bw, bh) = crate::widgets::BACKDROP_SIZE;
        let sh = if o.geom_w > 0 { o.geom_h * o.screen_w / o.geom_w } else { o.geom_h };
        let x = o.screen_w as i32 / 2 - bw as i32 / 2 - F as i32;
        let y = (sh as i32 / 2 - bh as i32 / 2).max(0) - DETACH_DROP as i32;
        self.add_widget(w, out, x, y);
        true
    }

    /// Detach the clock from the bar's bump on output `out`: the card
    /// starts centred under it.
    pub(super) fn detach_clock(&mut self, out: usize) {
        let Some(o) = self.outs.get(out) else { return };
        let (bw, _) = crate::widgets::clock::size(0, &self.widget_ctx());
        let x = o.screen_w as i32 / 2 - bw as i32 / 2 - F as i32;
        self.add_widget(W::Clock, out, x, N::BAR_H as i32);
        // The pill moved out to the desktop: off in the bar (Settings can
        // turn it back on alongside the applet).
        let name = self.outs[out].name.clone();
        self.bar_prefs.edit(&name, |b| b.clock = false);
    }

    /// Put widget `w` on output `out` with its surface at margins (x, y)
    /// before the drop, and start the detach animation.
    fn add_widget(&mut self, w: W, out: usize, x: i32, y: i32) {
        let name = self.outs[out].name.clone();
        let fresh = Widget { output: name.clone(), x, y: y + DETACH_DROP as i32, locked: false, top: false, style: 0, look: LOOK_CARD, mirror: false, scale: 1.0, size: None, outline: 0, shadow: false, text_shadow: None, frost_accent: None, frost_contents: None, group: None, blur: None };
        // Detached on this monitor before: everything as it was (design,
        // look, place, lock, layer).
        let widget = self.widgets.1.remove(&(w, name.clone())).map(|old| Widget { mirror: false, ..old }).unwrap_or(fresh);
        self.widgets.0.insert((w, name), widget);
        let mut t = crate::ui::anim::Tween::out_cubic(0.0, DETACH_S);
        t.to(1.0);
        self.w_anim = Some((Kind::W(w), out, t));
        self.widgets.save();
        self.after_widgets_changed();
    }

    /// Advance the detach animation; true while it moves.
    pub(super) fn step_widgets(&mut self, dt: f32) -> bool {
        let Some((wk, out, t)) = self.w_anim.as_mut() else { return false };
        let (wk, out) = (*wk, *out);
        let moved = t.step(dt);
        if !t.is_active() {
            self.w_anim = None; // done: settle onto its chosen layer
        }
        if let Some(o) = self.outs.get_mut(out) {
            o.drop_mut(wk).surf.change = Change::Full;
        }
        moved
    }

    /// Change widget `wk` on output `out` (and its mirrored copies) and
    /// redraw / re-place it.
    pub(super) fn edit_widget(&mut self, wk: Kind, out: usize, f: impl Fn(&mut Widget)) {
        let (Kind::W(w), Some(name)) = (wk, self.outs.get(out).map(|o| o.name.clone())) else { return };
        self.widgets.edit(w, &name, f);
        self.widgets.save();
        self.outs.iter_mut().for_each(|o| o.drop_mut(wk).surf.change = Change::Full);
    }

    /// Move widget `wk` to a preset spot on its output, clear of the
    /// other widgets there.
    pub(super) fn place_preset(&mut self, wk: Kind, i: usize, preset: Preset) {
        let Some(o) = self.outs.get(i) else { return };
        let sh = if o.geom_w > 0 { o.geom_h * o.screen_w / o.geom_w } else { o.geom_h };
        // This card (its group: all of it) and the others on this output,
        // in screen coordinates.
        let members = self.group_members(wk, i);
        if members.len() > 1 {
            let Some(b) = self.group_box(i, &members) else { return };
            let others = self.cards_except(i, &members);
            crate::bar::full::refresh_gaps();
            let gap = crate::bar::full::gaps().0 as i32;
            let (bx, y) = preset.place(o.screen_w as i32, sh as i32, b.w as i32, b.h as i32, &others, gap, o.bar_zone.max(0));
            return self.shift_group(i, &members, bx - b.x as i32, y - b.y as i32);
        }
        let Some(me) = self.card_at(wk, i, 0, 0) else { return };
        let others = self.cards_except(i, &[wk]);
        crate::bar::full::refresh_gaps();
        let gap = crate::bar::full::gaps().0 as i32;
        let (bx, y) = preset.place(o.screen_w as i32, sh as i32, me.w as i32, me.h as i32, &others, gap, o.bar_zone.max(0));
        // Only this monitor's copy: a preset is about this screen.
        let fx = self.widgets.get(wk, &o.name).map_or(F as i32, |w| (F as f32 * w.scale).round() as i32);
        let (Kind::W(w), name) = (wk, o.name.clone()) else { return };
        if let Some(m) = self.widgets.0.get_mut(&(w, name)) {
            (m.x, m.y) = (bx - fx, y);
        }
        self.widgets.save();
        self.outs[i].drop_mut(wk).surf.change = Change::Full;
    }

    /// Show widget `wk` (from output `out`) on every monitor, mirrored, or
    /// back to just this one.
    pub(super) fn toggle_mirror(&mut self, wk: Kind, out: usize) {
        let (Kind::W(w), Some(name)) = (wk, self.outs.get(out).map(|o| o.name.clone())) else { return };
        let Some(me) = self.widgets.0.get(&(w, name.clone())).cloned() else { return };
        if me.mirror {
            self.widgets.0.retain(|(k, o), v| !(*k == w && *o != name && v.mirror));
            self.widgets.edit(w, &name, |v| v.mirror = false);
        } else {
            for o in self.outs.iter().map(|o| o.name.clone()).collect::<Vec<_>>() {
                let copy = Widget { output: o.clone(), mirror: true, group: None, ..me.clone() };
                self.widgets.0.insert((w, o), copy);
            }
        }
        self.widgets.save();
        self.after_widgets_changed();
        for o in &mut self.outs {
            o.drop_mut(wk).surf.change = Change::Full;
        }
    }

    /// Send widget `wk` on output `out` back to the bar (mirrored: from
    /// every monitor).
    pub(super) fn reattach(&mut self, wk: Kind, out: usize) {
        let (Kind::W(w), Some(name)) = (wk, self.outs.get(out).map(|o| o.name.clone())) else { return };
        let mirror = self.widgets.0.get(&(w, name.clone())).is_some_and(|v| v.mirror);
        let keys: Vec<WKey> = self
            .widgets
            .0
            .iter()
            .filter(|((k, o), v)| *k == w && (*o == name || (mirror && v.mirror)))
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            // Back in the bar: switched on there again.
            match w {
                W::Np => self.bar_prefs.edit(&k.1, |b| b.np = true),
                W::Clock => self.bar_prefs.edit(&k.1, |b| b.clock = true),
                _ => {}
            }
            if let Some(old) = self.widgets.0.remove(&k) {
                // (Remembered for next time; out of its group.)
                self.widgets.1.insert(k, Widget { mirror: false, group: None, ..old });
            }
        }
        for o in &mut self.outs {
            o.drop_mut(wk).surf.change = Change::Full;
        }
        self.widgets.save();
        self.after_widgets_changed();
    }

    fn after_widgets_changed(&mut self) {
        self.update_open();
        self.dirty();
        self.dirty_drop(Kind::Np);
        self.dirty_drop(Kind::Cal);
        self.dirty_drop(Kind::Sys);
    }

    /// Left press on a widget's background: start dragging it.
    pub(super) fn start_drag(&mut self, kind: Kind, out: usize, px: f64, py: f64) {
        let Some(w) = self.outs.get(out).and_then(|o| self.widgets.get(kind, &o.name)) else { return };
        let (start, scale_start, size_start) = ((w.x, w.y), w.scale, w.size.unwrap_or(crate::widgets::BACKDROP_SIZE));
        // Relative pointer deltas don't depend on where the compositor has
        // the surface, so moving the surface can't feed back into the drag.
        let rel = match (&self.rel_mgr, &self.wl_pointer, &self.qh) {
            (Some(m), Some(p), Some(qh)) => Some(m.get_relative_pointer(p, qh, ())),
            _ => None,
        };
        let relative = rel.is_some();
        self.rel_ptr = rel;
        self.w_drag = Some(WidgetDrag { kind, out, grab_x: px, grab_y: py, start, acc: (0.0, 0.0), relative, scale_start, scale_acc: 0.0, size_start, size_acc: (0.0, 0.0) });
        crate::bar::full::refresh_gaps(); // (snapping goes by the compositor's gaps)
    }

    pub(super) fn end_drag(&mut self) {
        if let Some(r) = self.rel_ptr.take() {
            r.destroy();
        }
        if let Some(d) = self.w_drag.take() {
            self.widgets.save();
            self.release_focus(d.kind, d.out);
        }
    }

    /// A click gave widget `kind` keyboard focus (so xiq could see Ctrl):
    /// hand it back to the window.
    pub(super) fn release_focus(&mut self, kind: Kind, out: usize) {
        if let Some(dr) = self.outs.get(out).map(|o| o.drop(kind)) {
            if let (Some(layer), Some(surface)) = (&dr.surf.layer, &dr.surf.surface) {
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                surface.commit();
                layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
                surface.commit();
            }
        }
    }

    /// Pointer deltas during a drag (relative-pointer protocol).
    /// With Ctrl held the drag resizes (right / down = bigger), else it
    /// moves; each bit of travel goes to whichever applies at that moment.
    pub fn on_relative_motion(&mut self, dx: f64, dy: f64) {
        // (Pixels -> layout units on the dragged widget's monitor.)
        let s = self.w_drag.and_then(|d| self.outs.get(d.out)).map_or(1.0, |o| o.ui_scale() as f64);
        let (dx, dy) = (dx / s, dy / s);
        let ctrl = self.keyboard.ctrl();
        let Some(d) = self.w_drag.as_mut().filter(|d| d.relative) else { return };
        if ctrl && matches!(d.kind, Kind::W(w) if w.is_backdrop()) {
            // A backdrop stretches: right = wider, down = taller.
            d.size_acc.0 += dx;
            d.size_acc.1 += dy;
            let d = *d;
            let (mw, mh) = crate::widgets::BACKDROP_MIN;
            let sw = self.outs.get(d.out).map_or(4000, |o| o.screen_w);
            let nw = ((d.size_start.0 as f64 + d.size_acc.0).round() as i64).clamp(mw as i64, sw as i64) as u32;
            let nh = ((d.size_start.1 as f64 + d.size_acc.1).round() as i64).clamp(mh as i64, 3000) as u32;
            // 4 px steps: each new size reallocates the surface's buffers.
            let (nw, nh) = (nw / 4 * 4, nh / 4 * 4);
            let name = self.outs.get(d.out).map(|o| o.name.clone()).unwrap_or_default();
            if let Some(w) = self.widgets.get_mut(d.kind, &name) {
                if w.size != Some((nw, nh)) {
                    w.size = Some((nw, nh));
                    self.outs[d.out].drop_mut(d.kind).surf.change = Change::Full;
                }
            }
            return;
        }
        if ctrl {
            d.scale_acc += (dx + dy) / 2.0;
            let d = *d;
            let s = d.scale_start * (1.0 + d.scale_acc as f32 * SCALE_PER_PX);
            // 2% steps: each new size reallocates the surface's buffers.
            let s = ((s / 0.02).round() * 0.02).clamp(SCALE_MIN, SCALE_MAX);
            let name = self.outs.get(d.out).map(|o| o.name.clone()).unwrap_or_default();
            if let Some(w) = self.widgets.get_mut(d.kind, &name) {
                if (w.scale - s).abs() > 1e-4 {
                    w.scale = s;
                    self.outs[d.out].drop_mut(d.kind).surf.change = Change::Full;
                }
            }
            return;
        }
        d.acc.0 += dx;
        d.acc.1 += dy;
        let d = *d;
        self.move_widget(d.kind, d.out, d.start.0 as f64 + d.acc.0, d.start.1 as f64 + d.acc.1);
    }

    /// Absolute pointer motion during a drag: only without the relative
    /// pointer protocol. Coordinates are relative to where the compositor
    /// has the surface, which lags our moves — measured from the position
    /// it confirmed (a `wl_display.sync` after each move).
    pub(super) fn drag_widget(&mut self, d: WidgetDrag, x: f64, y: f64) {
        if d.relative {
            return;
        }
        let Some((x0, y0)) = self.outs.get(d.out).and_then(|o| o.drop(d.kind).applied) else { return };
        self.move_widget(d.kind, d.out, x0 as f64 + x - d.grab_x, y0 as f64 + y - d.grab_y);
    }

    /// Widget `kind`'s card on output `i` placed at margins (x, y), in
    /// screen coordinates: the surface less its fillets (scaled with the
    /// widget) and the room below for its shadow.
    fn card_at(&self, kind: Kind, i: usize, x: i32, y: i32) -> Option<Rect> {
        let o = self.outs.get(i)?;
        let g = o.drop(kind).geom?;
        let w = self.widgets.get(kind, &o.name)?;
        let f = (F as f32 * w.scale).round() as i32;
        let shadow = if w.shadow { (crate::ui::render::deco::SHADOW_MARGIN as f32 * w.scale).round() as u32 } else { 0 };
        Some(Rect::new((x + f).max(0) as u32, y.max(0) as u32, g.body_w, g.h.saturating_sub(shadow)))
    }

    /// The cards shown on output `i`, but for `skip`'s.
    fn cards_except(&self, i: usize, skip: &[Kind]) -> Vec<Rect> {
        let Some(o) = self.outs.get(i) else { return Vec::new() };
        W::ALL
            .iter()
            .map(|k| Kind::W(*k))
            .filter(|k| !skip.contains(k))
            .filter_map(|k| {
                let d = o.drop(k);
                d.drawn_h?; // shown here
                let (x, y) = d.pos?;
                self.card_at(k, i, x, y)
            })
            .collect()
    }

    /// Widget `kind`'s group on output `out` (just itself when ungrouped).
    pub(super) fn group_members(&self, kind: Kind, out: usize) -> Vec<Kind> {
        let Some(name) = self.outs.get(out).map(|o| o.name.as_str()) else { return vec![kind] };
        let Some(id) = self.widgets.get(kind, name).and_then(|w| w.group) else { return vec![kind] };
        W::ALL.iter().map(|k| Kind::W(*k)).filter(|k| self.widgets.get(*k, name).is_some_and(|w| w.group == Some(id))).collect()
    }

    /// The box around a group's cards (where they are now).
    fn group_box(&self, out: usize, members: &[Kind]) -> Option<Rect> {
        let name = &self.outs.get(out)?.name;
        let cards: Vec<Rect> = members
            .iter()
            .filter_map(|k| {
                let w = self.widgets.get(*k, name)?;
                self.card_at(*k, out, w.x, w.y)
            })
            .collect();
        let x0 = cards.iter().map(|r| r.x).min()?;
        let y0 = cards.iter().map(|r| r.y).min()?;
        let x1 = cards.iter().map(|r| r.right()).max()?;
        let y1 = cards.iter().map(|r| r.bottom()).max()?;
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Move every member of a group by (dx, dy).
    fn shift_group(&mut self, out: usize, members: &[Kind], dx: i32, dy: i32) {
        if (dx, dy) == (0, 0) {
            return;
        }
        let Some(name) = self.outs.get(out).map(|o| o.name.clone()) else { return };
        for k in members {
            if let Some(w) = self.widgets.get_mut(*k, &name) {
                w.x += dx;
                w.y += dy;
                self.outs[out].drop_mut(*k).surf.change = Change::Full;
            }
        }
        if self.w_drag.is_none() {
            self.widgets.save();
        }
    }

    /// Dragging a grouped widget to margins (x, y): the whole group goes
    /// along, kept on screen and snapped as one (its outer edges).
    fn move_group(&mut self, kind: Kind, out: usize, x: f64, y: f64, members: &[Kind]) {
        let Some(o) = self.outs.get(out) else { return };
        let Some(cur) = self.widgets.get(kind, &o.name).map(|w| (w.x, w.y)) else { return };
        let Some(b) = self.group_box(out, members) else { return };
        let sh = if o.geom_w > 0 { o.geom_h * o.screen_w / o.geom_w } else { o.geom_h } as i32;
        let sw = o.screen_w as i32;
        let (bx, by, br, bb) = (b.x as i32, b.y as i32, b.right() as i32, b.bottom() as i32);
        let dx = (x.round() as i32 - cur.0).clamp(-bx, (sw - br).max(-bx));
        let dy = (y.round() as i32 - cur.1).clamp(-by, (sh - bb).max(-by));
        let moved = Rect::new((bx + dx) as u32, (by + dy) as u32, b.w, b.h);
        let (sx, sy) = if N::snap_on() {
            snap(moved, o.screen_w, sh as u32, o.bar_zone.max(0) as u32, crate::bar::full::gaps().0, &self.cards_except(out, members))
        } else {
            (0, 0)
        };
        self.shift_group(out, members, dx + sx, dy + sy);
    }

    /// Group widget `kind` with every widget it touches (within a gap or
    /// so), and those they touch, on output `out` — joining any groups
    /// they're in. Nothing touching: nothing to group.
    pub(super) fn group_with_neighbours(&mut self, kind: Kind, out: usize) {
        let Some(name) = self.outs.get(out).map(|o| o.name.clone()) else { return };
        let reach = crate::bar::full::gaps().0 as i32 + 6;
        let shown: Vec<(Kind, Rect)> = W::ALL
            .iter()
            .map(|k| Kind::W(*k))
            .filter_map(|k| {
                let d = self.outs[out].drop(k);
                d.drawn_h?;
                let (x, y) = d.pos?;
                Some((k, self.card_at(k, out, x, y)?))
            })
            .collect();
        let near = |a: Rect, b: Rect| {
            let (ax, ay, ar, ab) = (a.x as i32 - reach, a.y as i32 - reach, a.right() as i32 + reach, a.bottom() as i32 + reach);
            ax < b.right() as i32 && (b.x as i32) < ar && ay < b.bottom() as i32 && (b.y as i32) < ab
        };
        let mut found = vec![kind];
        let mut k = 0;
        while k < found.len() {
            let Some(r) = shown.iter().find(|(s, _)| *s == found[k]).map(|(_, r)| *r) else { k += 1; continue };
            for (other, rect) in &shown {
                if !found.contains(other) && near(r, *rect) {
                    found.push(*other);
                }
            }
            k += 1;
        }
        // (Their groups come along whole.)
        for m in found.clone() {
            for g in self.group_members(m, out) {
                if !found.contains(&g) {
                    found.push(g);
                }
            }
        }
        if found.len() < 2 {
            return;
        }
        let id = self.widgets.0.values().filter_map(|w| w.group).max().map_or(1, |g| g + 1);
        for m in &found {
            if let Some(w) = self.widgets.get_mut(*m, &name) {
                w.group = Some(id);
            }
        }
        self.widgets.save();
    }

    /// Break widget `kind`'s group on output `out` up.
    pub(super) fn ungroup(&mut self, kind: Kind, out: usize) {
        let Some(name) = self.outs.get(out).map(|o| o.name.clone()) else { return };
        for m in self.group_members(kind, out) {
            if let Some(w) = self.widgets.get_mut(m, &name) {
                w.group = None;
            }
        }
        self.widgets.save();
    }

    /// Put widget `kind` at margins (x, y), kept on output `out`'s screen,
    /// snapped (see [`snap`]) to the screen's edges, the bar and the other
    /// widgets — one gap from each, the compositor's own between windows.
    fn move_widget(&mut self, kind: Kind, out: usize, x: f64, y: f64) {
        let members = self.group_members(kind, out);
        if members.len() > 1 {
            return self.move_group(kind, out, x, y, &members);
        }
        let Some(o) = self.outs.get(out) else { return };
        let Some(g) = o.drop(kind).geom else { return };
        let sh = if o.geom_w > 0 { o.geom_h * o.screen_w / o.geom_w } else { o.geom_h };
        let (fx, sw) = (F as i32, o.screen_w as i32);
        let mut nx = (x.round() as i32).clamp(-fx, (sw - g.w as i32 + fx).max(-fx));
        let mut ny = (y.round() as i32).clamp(0, (sh as i32 - g.h as i32).max(0));
        if let Some(card) = self.card_at(kind, out, nx, ny).filter(|_| N::snap_on()) {
            // (What the bar reserves at the top: below it.)
            let top = o.bar_zone.max(0) as u32;
            let (dx, dy) = snap(card, o.screen_w, sh, top, crate::bar::full::gaps().0, &self.cards_except(out, &[kind]));
            nx += dx;
            ny += dy;
        }
        let Some(o) = self.outs.get(out) else { return };
        let name = o.name.clone();
        if let Some(w) = self.widgets.get_mut(kind, &name) {
            if (w.x, w.y) != (nx, ny) {
                (w.x, w.y) = (nx, ny);
                self.outs[out].drop_mut(kind).surf.change = Change::Full;
            }
        }
    }

    /// Panel geometry for output `i` (as the bar places it).
    fn panel_geom(&self, i: usize, kind: Kind) -> Option<crate::bar::nowplaying::Geom> {
        let fonts = self.fonts.as_ref()?;
        let sw = self.outs[i].screen_w;
        if sw == 0 {
            return None;
        }
        let bar_w = Geom::for_screen(sw).bar_w;
        let bump_w = bump_width(&self.model, bar_w, fonts);
        match kind {
            Kind::Np => {
                let (_, line_h) = fonts.metrics(Family::Sans, 13.0);
                crate::bar::nowplaying::Geom::new(sw, bar_w, bump_w, line_h)
            }
            _ => crate::bar::calendar::geom(sw, bump_w),
        }
    }

    pub(super) fn render_widget(&mut self, i: usize, wk: Kind, qh: &QueueHandle<AppState>) {
        let Kind::W(w_kind) = wk else { return };
        // (Settings → Theme's frosting is for xiq's shell, not applets: they
        // frost by their own menu options only.)
        let _frost_off = N::ThemeFrostOff::new();
        // This monitor's own widget of this kind (a monitor that's gone
        // keeps its widgets for when it's back).
        let w = self.widgets.get(wk, &self.outs[i].name).cloned();
        let w = w.filter(|_| self.outs[i].screen_w > 0);
        let Some(w) = w else {
            // Not here (or nothing to show): unmap if it was shown.
            let d = self.outs[i].drop_mut(wk);
            if d.drawn_h.is_some() {
                d.surf.unmap();
                d.drawn_h = None;
                d.geom = None;
                d.pos = None;
                d.applied = None;
                self.trim_due = true;
            }
            d.surf.change = Change::Nothing;
            return;
        };
        // The panel looks reuse the panels' own geometry and drawing.
        let panel = match (w_kind, w.style) {
            (W::Np, 0) => Some(Kind::Np),
            (W::Cal, 0) => Some(Kind::Cal),
            _ => None,
        };
        let geom = match panel {
            Some(k) => self.panel_geom(i, k),
            None => {
                let (bw, h) = if w_kind.is_backdrop() {
                    w.size.unwrap_or(crate::widgets::BACKDROP_SIZE)
                } else {
                    let ws = if w_kind == W::Ws { self.ws_views(i, w.scale) } else { Vec::new() };
                    crate::widgets::body_size(w_kind, w.style, &crate::widgets::Ctx { ws: &ws, ..self.widget_ctx() })
                };
                Some(crate::bar::nowplaying::Geom { margin_left: 0, w: bw + 2 * F, h, body_w: bw })
            }
        };
        let Some(g) = geom else { return };
        // Free size: laid out at 1×, then everything scaled (`gs` is the
        // surface it ends up on).
        let sc = w.scale;
        let sz = |v: u32| (v as f32 * sc).round() as u32;
        let gs = crate::bar::nowplaying::Geom { margin_left: 0, w: sz(g.w), h: sz(g.h), body_w: sz(g.body_w) };
        if w_kind == W::Np {
            let size = match w.style {
                0 => crate::bar::nowplaying::art_size(&g), // the panel's own check
                // The turning record samples its art rotated: at 2× it stays
                // sharp (1:1 rotation blurs every pixel into its neighbours).
                st if st == crate::widgets::player::VINYL || st == crate::widgets::player::WAVE => sz(crate::widgets::player::art_size(st) * 2),
                st => sz(crate::widgets::player::art_size(st)), // crisp at any size
            };
            self.prepare_art(crate::app::up(size, self.outs[i].ui_scale()));
        }
        // Keep it on screen: a new style can be bigger, a restored spot can
        // come from another resolution.
        let w = {
            let o = &self.outs[i];
            let sh = if o.geom_w > 0 { o.geom_h * o.screen_w / o.geom_w } else { o.geom_h } as i32;
            let fx = F as i32;
            let x = w.x.clamp(-fx, (o.screen_w as i32 - gs.w as i32 + fx).max(-fx));
            let y = w.y.clamp(0, (sh - gs.h as i32).max(0));
            if (x, y) != (w.x, w.y) && self.w_drag.is_none() && sh > 0 {
                if let Some(m) = self.widgets.get_mut(wk, &o.name) {
                    (m.x, m.y) = (x, y);
                }
                self.widgets.save();
                Widget { x, y, ..w }
            } else {
                w
            }
        };
        let p = self.w_anim.as_ref().filter(|(k, o, _)| *k == wk && *o == i).map(|(_, _, t)| t.value());
        let pos = (w.x, w.y - detach_lift(p.unwrap_or(1.0)));
        // Detaching happens in front (it peels off the bar), then it
        // settles onto its layer.
        // Outline / drop shadow (its right-click menu); the shadow needs room
        // around the card.
        let deco = N::deco_for(w.outline, w.shadow, w.look == LOOK_FROST);
        let margin = if w.shadow { sz(crate::ui::render::deco::SHADOW_MARGIN) } else { 0 };
        let surf_g = crate::bar::nowplaying::Geom { h: gs.h + margin, ..gs };
        let room = Room::of(gs.w, gs.h, sz(F), w.shadow);
        let (dx, dy) = room.inset(pos);
        self.outs[i].drop_mut(wk).room = room;
        self.place_widget(i, wk, surf_g, pos, p.is_some() || w.top, qh);

        // Hover belongs to the widget under the pointer — not its mirror on
        // another monitor (the target is shared).
        let here = self.pointer.is_some_and(|p| p.kind == wk && p.out == i);
        let hov = self.drop_hover_target.filter(|_| here);
        let (mut items, hits) = match panel {
            Some(Kind::Np) => {
                let art = self.art_px(crate::app::up(crate::bar::nowplaying::art_size(&g), self.outs[i].ui_scale()));
                let fonts = self.fonts.as_ref().unwrap();
                let (_, line_h) = fonts.metrics(Family::Sans, 13.0);
                let items = crate::bar::nowplaying::items(&g, &self.model.np, self.np_pos, g.h, hov, art.as_ref(), fonts);
                (items, crate::bar::nowplaying::hits(&g, line_h))
            }
            Some(_) => {
                let fonts = self.fonts.as_ref().unwrap();
                let month = crate::bar::calendar::Month::new(self.today, self.cal_offset);
                (crate::bar::calendar::items(&g, &month, g.h, hov, fonts), crate::bar::calendar::hits(&month, fonts))
            }
            None => {
                let ws = if w_kind == W::Ws { self.ws_views(i, w.scale) } else { Vec::new() };
                crate::widgets::build(w_kind, w.style, g.body_w, g.h, &crate::widgets::Ctx { hover: hov, ws: &ws, ..self.widget_ctx() })
            }
        };
        // Frosted contents here when this applet differs from the theme's
        // setting: every mark frosted (or back to plain), background aside.
        let contents = w.frost_contents.unwrap_or(N::frost_contents());
        if contents != N::frost_contents() {
            crate::ui::scene::map_colors(&mut items, |c| if contents { N::frosted(c) } else { N::unfrosted(c) });
        }
        // Frosted accents here when this applet differs from the theme's
        // setting: swap the accent (any alpha) for its frosted version, or
        // back.
        let frost = w.frost_accent.unwrap_or(N::frost_accents());
        if frost != N::frost_accents() {
            let solid = N::accent_solid();
            let fro = N::frosted(solid);
            let (from, to, k) = if frost { (solid, fro, N::FROST_ALPHA) } else { (fro, solid, 1.0 / N::FROST_ALPHA) };
            crate::ui::scene::map_colors(&mut items, |c| {
                if c[..3] == from[..3] { [to[0], to[1], to[2], (c[3] as f32 * k).round().min(255.0) as u8] } else { c }
            });
        }
        card(&mut items, p.unwrap_or(1.0));
        // Text shadow: as set, else wherever no card sits behind the text.
        let text_shadow = w.text_shadow.unwrap_or(crate::app::menu::text_shadow_auto(w_kind, &w));
        apply_look(&mut items, w.look, text_shadow);
        crate::ui::scene::scale_items(&mut items, sc);
        crate::ui::scene::translate_items(&mut items, dx, dy);
        // (Hits stay the widget's own: pointer positions are brought to it.)
        let scale_rect = |r: Rect| Rect::new(sz(r.x), sz(r.y), sz(r.w), sz(r.h));
        let hits: Vec<Hit> = hits.into_iter().map(|h| Hit { area: scale_rect(h.area), track: scale_rect(h.track), target: h.target }).collect();
        let blur = self.blur();
        // (A see-through card of any look can have the blur too.)
        let frosted = w.blurred() && w.look != LOOK_CLEAR;
        let AppState { fonts, outs, shm, comp, .. } = self;
        let (Some(fonts), Some(shm), Some(comp)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref()) else { return };
        let d = outs[i].drop_mut(wk);
        // Traced from the card itself (the detach morph's fillets too).
        let frost = d.surf.frost(frosted, &items[..1.min(items.len())], room.w, room.h, fonts);
        if d.surf.request_map() {
            return;
        }
        d.hits = hits;
        let input = vec![[(sz(F) + dx) as i32, dy as i32, gs.body_w as i32, gs.h as i32]];
        // (A new outline / shadow redraws it all; a change under the shadow
        // redraws the shadow around it too.)
        let new_deco = d.surf.deco.deco() != deco;
        // (Sent first: a blur switched on / off changes nothing drawn, but
        // still needs a commit to apply.)
        let new_blur = d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        let changed = match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
            _ if new_deco => None,
            Some(r) => Some(r), // (`present` covers the shadow's reach around it)
            None if new_blur => Some(Rect::new(0, 0, 0, 0)),
            None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() && d.surf.settled() => {
                d.surf.change = Change::Nothing;
                return;
            }
            None => None,
        };
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, comp, qh, sid(i, wk), input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            dc.under(&mut b.clipped(clip), &items[..1.min(items.len())], deco, crate::ui::render::deco::Open::NONE, fonts);
            let visible = Rect::new(clip.x, clip.y, clip.w, (gs.h + dy).saturating_sub(clip.y).min(clip.h));
            if visible.h > 0 {
                let r = crate::ui::scene::CpuRenderer::new(fonts);
                if text_shadow && !items.is_empty() {
                    // Card, then the soft text shadow, then the content.
                    r.render(&items[..1], &mut b.clipped(visible));
                    let texts: Vec<Item> = items.iter().filter(|it| matches!(it, Item::Text { .. })).cloned().collect();
                    dc.text_shadow(&mut b.clipped(visible), &texts, fonts);
                    r.render(&items[1..], &mut b.clipped(visible));
                } else {
                    r.render(&items, &mut b.clipped(visible));
                }
            }
            dc.over(&mut b.clipped(clip), deco);
        });
        d.surf.deco = dc;
        let first = committed && d.drawn_h.is_none();
        if committed {
            d.drawn_h = Some(gs.h);
            d.surf.prev_items = items;
        }
        if first && p.is_some() {
            // The card is on screen exactly where the panel was: drop the
            // panel at once instead of rolling it up behind the card.
            match w_kind {
                W::Np => self.np_ext.set(0.0),
                W::Cal => self.cal_ext.set(0.0),
                _ => {}
            }
            self.dirty_drop(Kind::Np);
            self.dirty_drop(Kind::Cal);
        }
    }

    /// What the widgets draw from, right now.
    pub(super) fn widget_ctx(&self) -> crate::widgets::Ctx<'_> {
        crate::widgets::Ctx {
            fonts: self.fonts.as_ref().expect("fonts"),
            hover: self.drop_hover_target,
            stats: &self.sys_stats,
            snap: &self.sys_snap,
            night: self.night.as_ref(),
            series: &self.wdata.series,
            live: &self.wdata.live,
            clock: super::wdata::local_clock(),
            np: &self.model.np,
            np_pos: self.np_pos,
            // (What the players show: the old track's art until the new one
            // is in, then it fades over — see `WData::track_art`.)
            art: self.wdata.art_shown.as_ref().map(|(_, px)| px),
            ws: &[],
        }
    }

    /// Create / (re)configure widget `wk`'s surface on output `i` and move
    /// it to `pos` (margins; a move needs only a commit, no redraw).
    fn place_widget(
        &mut self,
        i: usize,
        wk: Kind,
        g: crate::bar::nowplaying::Geom,
        pos: (i32, i32),
        on_top: bool,
        qh: &QueueHandle<AppState>,
    ) {
        // Backdrops sit one layer below the applets (so applets land on
        // them): over the wallpaper, or under top-layer applets.
        let backdrop = matches!(wk, Kind::W(w) if w.is_backdrop());
        let layer_for = move |top: bool| match (backdrop, top) {
            (false, true) => Layer::Top,
            (false, false) | (true, true) => Layer::Bottom,
            (true, false) => Layer::Background,
        };
        let display = self.display.clone();
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        let d = self.outs[i].drop_mut(wk);
        if d.surf.surface.is_none() {
            let id = sid(i, wk);
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&output), layer_for(on_top), "xiq-widget".into(), qh, id);
            surface.set_buffer_scale(1);
            d.surf.surface = Some(surface);
            d.surf.layer = Some(layer);
        }
        let (Some(layer), Some(surface)) = (d.surf.layer.clone(), d.surf.surface.clone()) else { return };
        let (room, (dx, dy)) = (d.room, d.room.inset(pos));
        let (left, top) = (pos.0 - dx as i32, pos.1 - dy as i32);
        if d.geom != Some(g) {
            // Creation, resize, or after an unmap (which forgets everything).
            layer.set_layer(layer_for(on_top));
            layer.set_anchor(Anchor::Top | Anchor::Left);
            layer.set_exclusive_zone(-1); // ignore reserved space (bar / dock): stay on the screen edge
            // On demand: a click focuses it, so xiq sees Ctrl (resize).
            layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
            layer.set_size(crate::app::up(room.w, d.surf.sc()), crate::app::up(room.h, d.surf.sc()));
            layer.set_margin(crate::app::upi(top, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(left, d.surf.sc()));
            if d.drawn_h.is_none() {
                surface.commit();
            }
            d.geom = Some(g);
            d.pos = Some(pos);
            d.applied = Some(pos); // not mapped yet: no pointer events before this
            d.on_top = on_top;
            d.surf.change = Change::Full;
        } else if d.pos != Some(pos) || d.on_top != on_top {
            layer.set_margin(crate::app::upi(top, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(0, d.surf.sc()), crate::app::upi(left, d.surf.sc()));
            layer.set_layer(layer_for(on_top));
            if d.drawn_h.is_some() {
                surface.commit(); // keeps the current buffer, applies the move
                match &display {
                    Some(dpy) => drop(dpy.sync(qh, MoveSync { sid: sid(i, wk), pos })),
                    None => d.applied = Some(pos),
                }
            } else {
                d.applied = Some(pos);
            }
            d.pos = Some(pos);
            d.on_top = on_top;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_widgets_surface_has_shadow_room_around_it_as_far_as_the_screen_goes() {
        // A 100×50 widget (card and fillets) with 12 px fillets.
        let room = Room::of(100, 50, 12, true);
        assert_eq!(room, Room { side: 16, top: 28, w: 132, h: 106 });
        assert_eq!(room.inset((300, 200)), (16, 28));
        assert_eq!(room.inset((5, 0)), (5, 0), "against the screen's edges it starts there");
        assert_eq!(room.inset((-12, 3)), (0, 3), "its fillet off the screen: nothing added");
        let bare = Room::of(100, 50, 12, false);
        assert_eq!((bare.w, bare.h, bare.inset((300, 200))), (100, 50, (0, 0)));
    }

    #[test]
    fn grouped_applets_move_as_one() {
        let mut app = AppState { runner: None, ..Default::default() };
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        let mut o = Out::new(<wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade()));
        (o.name, o.screen_w, o.geom_w, o.geom_h) = ("A".into(), 1920, 1920, 1080);
        app.outs.push(o);
        let w = |x, y| Widget { output: "A".into(), x, y, locked: false, top: false, style: 0, look: 0, mirror: false, scale: 1.0, size: None, outline: 0, shadow: false, text_shadow: None, frost_accent: None, frost_contents: None, group: None, blur: None };
        // Two cards one above the other (touching), one far away.
        for (k, (x, y)) in [(W::Clock, (100, 100)), (W::Cal, (100, 306)), (W::Stats, (900, 600))] {
            app.widgets.0.insert((k, "A".into()), w(x, y));
            let d = app.outs[0].drop_mut(Kind::W(k));
            d.geom = Some(crate::bar::nowplaying::Geom { margin_left: 0, w: 200 + 2 * F, h: 200, body_w: 200 });
            d.pos = Some((x, y));
            d.drawn_h = Some(200);
        }
        app.group_with_neighbours(Kind::W(W::Clock), 0);
        let m = app.group_members(Kind::W(W::Clock), 0);
        assert!(m.len() == 2 && m.contains(&Kind::W(W::Cal)), "the touching one joins; the far one doesn't: {m:?}");
        // Dragging the calendar moves the clock along by the same amount.
        app.move_widget(Kind::W(W::Cal), 0, 400.0, 506.0);
        let at = |app: &AppState, k| app.widgets.get(Kind::W(k), "A").map(|w| (w.x, w.y)).unwrap();
        assert_eq!(at(&app, W::Cal), (400, 506));
        assert_eq!(at(&app, W::Clock), (400, 300));
        assert_eq!(at(&app, W::Stats), (900, 600), "not in the group");
        // Ungrouped: each on its own again.
        app.ungroup(Kind::W(W::Clock), 0);
        app.move_widget(Kind::W(W::Cal), 0, 500.0, 506.0);
        assert_eq!(at(&app, W::Clock), (400, 300));
    }

    #[test]
    fn widgets_round_trip_json() {
        let w = |out: &str, x, style, mirror| Widget { output: out.into(), x, y: 20, locked: false, top: false, style, look: 1, mirror, scale: 1.0, size: None, outline: 0, shadow: false, text_shadow: None, frost_accent: None, frost_contents: None, group: None, blur: None };
        let ws = Widgets(
            [((W::Np, "OUT-A".into()), Widget { group: Some(7), blur: Some(true), ..w("OUT-A", -12, 3, false) }), ((W::Np, "OUT-B".into()), w("OUT-B", 40, 5, false))].into_iter().collect(),
            [((W::Cal, "OUT-A".into()), w("OUT-A", 5, 1, false))].into_iter().collect(),
        );
        assert_eq!(Widgets::parse(&ws.to_json()), ws, "two monitors, each its own now playing");
        assert_eq!(Widgets::parse("garbage"), Widgets::default());
        // Older files: keyed by kind alone, nulls, no style / look / mirror.
        let old = Widgets::parse(r#"{"np":null,"cal":{"output":"A","x":1,"y":2}}"#);
        assert_eq!(old.0.keys().cloned().collect::<Vec<_>>(), [(W::Cal, "A".to_string())]);
    }

    #[test]
    fn mirrored_edits_follow_but_others_dont() {
        let w = |out: &str, mirror| Widget { output: out.into(), x: 0, y: 0, locked: false, top: false, style: 0, look: 0, mirror, scale: 1.0, size: None, outline: 0, shadow: false, text_shadow: None, frost_accent: None, frost_contents: None, group: None, blur: None };
        let mut ws = Widgets::default();
        ws.0.insert((W::Stats, "A".into()), w("A", true));
        ws.0.insert((W::Stats, "B".into()), w("B", true));
        ws.0.insert((W::Stats, "C".into()), w("C", false));
        ws.edit(W::Stats, "A", |v| v.style = 2);
        let style = |o: &str| ws.0[&(W::Stats, o.to_string())].style;
        assert_eq!((style("A"), style("B"), style("C")), (2, 2, 0));
        assert!(ws.has_on(W::Stats, "C") && !ws.has_on(W::Net, "A"));
    }

    #[test]
    fn card_replaces_the_droplet_shape() {
        let drop = Item::Droplet { x: 12.0, y: 0.0, w: 300.0, ext: 200.0, fillet: 12.0, radius: 18.0, color: N::bg() };
        let at = |p| {
            let mut items = vec![drop.clone()];
            card(&mut items, p);
            match items[0] {
                Item::Card { fillet, top_radius, h, .. } => (fillet, top_radius, h),
                _ => panic!("not a card"),
            }
        };
        assert_eq!(at(0.0), (12.0, 0.0, 200.0), "starts as the open droplet");
        assert_eq!(at(0.5), (0.0, 0.0, 200.0), "fillets gone, corners not yet round");
        assert_eq!(at(1.0), (0.0, 18.0, 200.0), "free card");
        assert_eq!((detach_lift(0.0), detach_lift(1.0)), (28, 0));
    }

    #[test]
    fn presets_use_one_gap_everywhere_and_stack() {
        let (sw, sh, bw, h) = (1920, 1080, 300, 200);
        let g = 24;
        assert_eq!(Preset::TopLeft.place(sw, sh, bw, h, &[], g, 0), (g, g));
        assert_eq!(Preset::TopRight.place(sw, sh, bw, h, &[], g, 0), (sw - g - bw, g));
        assert_eq!(Preset::BottomLeft.place(sw, sh, bw, h, &[], g, 0), (g, sh - g - h));
        assert_eq!(Preset::BottomRight.place(sw, sh, bw, h, &[], g, 0), (sw - g - bw, sh - g - h));
        // A card already top-left: the next stacks below it, one gap apart.
        let a = Rect::new(g as u32, g as u32, 280, 150);
        assert_eq!(Preset::TopLeft.place(sw, sh, bw, h, &[a], g, 0), (g, g + 150 + g));
        // Two there: below both.
        let b = Rect::new(g as u32, (g + 150 + g) as u32, 300, 100);
        assert_eq!(Preset::TopLeft.place(sw, sh, bw, h, &[a, b], g, 0), (g, g + 150 + g + 100 + g));
        // Bottom presets stack upward.
        let c = Rect::new((sw - g - 300) as u32, (sh - g - 120) as u32, 300, 120);
        assert_eq!(Preset::BottomRight.place(sw, sh, bw, h, &[c], g, 0), (sw - g - bw, sh - g - 120 - g - h));
        // No room left: the plain spot rather than off screen.
        let tall = Rect::new(g as u32, g as u32, 300, (sh - 2 * g) as u32);
        assert_eq!(Preset::TopLeft.place(sw, sh, bw, h, &[tall], g, 0), (g, g));
    }

    #[test]
    fn dragged_cards_snap_one_gap_from_everything() {
        let (sw, sh, g) = (1920, 1080, 4);
        // Near the top-left corner, under a 44 px bar: onto the gaps.
        assert_eq!(snap(Rect::new(9, 55, 200, 100), sw, sh, 44, g, &[]), (4 - 9, 48 - 55));
        // Far from everything: left alone.
        assert_eq!(snap(Rect::new(400, 400, 200, 100), sw, sh, 44, g, &[]), (0, 0));
        // Just below another card: one gap under it, its left edge lined up.
        let a = Rect::new(4, 48, 260, 300);
        assert_eq!(snap(Rect::new(10, 360, 260, 100), sw, sh, 44, g, &[a]), (-6, 352 - 360));
        // Beside it: one gap right of it, tops lined up.
        assert_eq!(snap(Rect::new(270, 52, 200, 100), sw, sh, 44, g, &[a]), (268 - 270, -4));
        // A card in the same column far below: lined up with it (columns
        // stay straight), but not pulled up against it.
        let far = Rect::new(600, 900, 200, 100);
        assert_eq!(snap(Rect::new(590, 300, 200, 100), sw, sh, 0, g, &[far]), (10, 0));
        // Off to the side and far: nothing.
        assert_eq!(snap(Rect::new(1200, 300, 200, 100), sw, sh, 0, g, &[far]), (0, 0));
    }

    #[test]
    fn controls_stay_controls() {
        assert!(is_control(Target::PlayPause) && is_control(Target::CalNext));
        assert!(!is_control(Target::CalDay(3)));
    }

    /// Frames of the detach morph side by side, for eyeballing:
    /// `XIQ_PREVIEW=/path.ppm cargo test detach_preview -- --ignored`.
    #[test]
    #[ignore]
    fn detach_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let g = crate::bar::calendar::geom(1920, 103).unwrap();
        let month = crate::bar::calendar::Month::new(crate::bar::calendar::today(), 0);
        let frames = [0.0, 0.25, 0.5, 0.75, 1.0];
        let (fw, fh) = (g.w + 8, g.h + 40);
        let mut fb = crate::ui::render::fb::Framebuf::new(fw * frames.len() as u32, fh);
        fb.view().fill(0xFF_3a_4a_5a);
        for (k, p) in frames.iter().enumerate() {
            let mut items = crate::bar::calendar::items(&g, &month, g.h, None, &fonts);
            card(&mut items, *p);
            let dy = 28 - detach_lift(*p) as u32 + 4;
            let mut tmp = crate::ui::render::fb::Framebuf::new(g.w, g.h);
            crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut tmp.view());
            let v = fb.view();
            // the "bar edge" the droplet hangs from
            for x in 0..g.w {
                v.px[(3 * fw * frames.len() as u32 + k as u32 * fw + x) as usize] = 0xFF_1c_1c_24;
            }
            for y in 0..g.h {
                for x in 0..g.w {
                    let px = tmp.pixel(x, y);
                    let a = px >> 24;
                    if a > 0 {
                        let i = ((y + dy) * fw * frames.len() as u32 + k as u32 * fw + x) as usize;
                        let bg = v.px[i];
                        let mix = |sh: u32| (((px >> sh) & 255) + ((bg >> sh) & 255) * (255 - a) / 255).min(255) << sh;
                        v.px[i] = 0xFF00_0000 | mix(16) | mix(8) | mix(0);
                    }
                }
            }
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
