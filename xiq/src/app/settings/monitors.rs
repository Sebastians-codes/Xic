//! The Monitors page (niri): a proportional canvas of the connected
//! outputs that drags with the real mouse and snaps to neighbours' edges,
//! centres and gaps; per-output resolution/refresh, scale, transform and
//! on/off. Changes preview live through niri's *temporary* output actions;
//! **Apply** persists the arrangement to `host.kdl` (keyed by
//! make/model/serial), **Cancel** reverts the preview.
//!
//! The geometry (fit / snap / logical size) is pure in [`canvas`]; the
//! draft→action and draft→config-update builders are pure here. Only the
//! socket / file calls touch the system, and never in tests.

use super::*;
use crate::services::compositor::niri_outputs::{
    apply_output, fetch_outputs, socket_path, OutputAction, OutputInfo, PositionSetting, ScaleSetting,
};
use crate::services::niri_cfg::{
    validate, Change, ModeSetting, OutputUpdate, Transform,
};

pub mod canvas;
use canvas::{fit, MonRect};

/// The canvas box and its padding; the snap tolerance in logical px.
const CANVAS_H: u32 = 200;
const CANVAS_PAD: u32 = 12;
const GAP: u32 = 8;
const SNAP_TOL: i32 = 24;

/// Scale choices (0 = automatic).
const SCALES: [f64; 8] = [0.0, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
const TRANSFORMS: [Transform; 8] = [
    Transform::Normal,
    Transform::Rot90,
    Transform::Rot180,
    Transform::Rot270,
    Transform::Flipped,
    Transform::Flipped90,
    Transform::Flipped180,
    Transform::Flipped270,
];
const TRANSFORM_LABELS: [&str; 8] = ["0\u{00b0}", "90\u{00b0}", "180\u{00b0}", "270\u{00b0}", "Flip", "F90\u{00b0}", "F180\u{00b0}", "F270\u{00b0}"];

/// One output's editable state. `mode` indexes its modes (None = auto);
/// `scale` 0 = auto; `x`/`y` are the logical top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draft {
    pub on: bool,
    pub mode: Option<usize>,
    pub scale: f64,
    pub transform: Transform,
    pub x: i32,
    pub y: i32,
}

/// The draft as niri currently reports it (the baseline Apply compares
/// against and Cancel restores). The scale carries the reported logical
/// scale: OutputInfo has no auto/explicit flag, so defaulting to the
/// reported value is the non-destructive choice (Apply preserves it via
/// Set; choosing Auto explicitly is what clears it).
pub fn draft_from(o: &OutputInfo) -> Draft {
    Draft {
        on: o.is_on(),
        mode: o.current_mode,
        scale: o.logical.map(|l| l.scale).unwrap_or(0.0),
        transform: o.logical.map(|l| l.transform).unwrap_or(Transform::Normal),
        x: o.logical.map(|l| l.x).unwrap_or(0),
        y: o.logical.map(|l| l.y).unwrap_or(0),
    }
}

/// The effective scale for drawing (auto falls back to the reported one).
fn eff_scale(o: &OutputInfo, d: &Draft) -> f64 {
    if d.scale > 0.0 {
        d.scale
    } else {
        o.logical.map(|l| l.scale).unwrap_or(1.0)
    }
}

/// The output's logical rect under a draft (mode + scale + transform).
pub fn mon_rect(o: &OutputInfo, d: &Draft) -> MonRect {
    let mode = d.mode.and_then(|i| o.modes.get(i)).or_else(|| o.current()).or_else(|| o.modes.first());
    let (mw, mh) = mode.map(|m| (m.width as u32, m.height as u32)).unwrap_or((0, 0));
    let (w, h) = canvas::logical_size(mw, mh, eff_scale(o, d), d.transform);
    MonRect { x: d.x, y: d.y, w: w.max(1), h: h.max(1) }
}

/// The temporary actions that move an output from `base` to `d` (preview).
pub fn preview_actions(o: &OutputInfo, base: &Draft, d: &Draft) -> Vec<OutputAction> {
    let mut v = Vec::new();
    if d.on != base.on {
        v.push(if d.on { OutputAction::On } else { OutputAction::Off });
    }
    if d.on {
        if d.mode != base.mode {
            v.push(OutputAction::Mode(match d.mode {
                Some(i) => ModeSetting::Mode(o.modes[i].to_mode()),
                None => ModeSetting::Auto,
            }));
        }
        if d.scale != base.scale {
            v.push(OutputAction::Scale(if d.scale == 0.0 { ScaleSetting::Auto } else { ScaleSetting::Specific(d.scale) }));
        }
        if d.transform != base.transform {
            v.push(OutputAction::Transform(d.transform));
        }
        if (d.x, d.y) != (base.x, base.y) {
            v.push(OutputAction::Position(PositionSetting::Specific(d.x, d.y)));
        }
    }
    v
}

/// The `host.kdl` update that persists a draft (Apply).
pub fn apply_update(o: &OutputInfo, d: &Draft) -> OutputUpdate {
    OutputUpdate {
        mode: Some(Change::Set(match d.mode {
            Some(i) => ModeSetting::Mode(o.modes[i].to_mode()),
            None => ModeSetting::Auto,
        })),
        position: Some(Change::Set((d.x, d.y))),
        scale: Some(if d.scale == 0.0 { Change::Clear } else { Change::Set(d.scale) }),
        transform: Some(Change::Set(d.transform)),
        off: Some(Change::Set(!d.on)),
        vrr: None,
    }
}

/// The page's live state (owned by AppState).
#[derive(Default)]
pub struct State {
    pub outs: Vec<OutputInfo>,
    pub draft: Vec<Draft>,
    pub sel: usize,
    pub loaded: bool,
    pub err: Option<String>,
    /// A canvas drag: output, starting position, accumulated travel, and
    /// the draw scale fixed at Start (a moving rect must not rescale the
    /// fit mid-drag, or the monitor runs away from the cursor).
    drag: Option<(usize, i32, i32, f64, f64, f32)>,
}

impl State {
    pub(super) fn view(&self) -> PageView {
        PageView { outs: self.outs.clone(), draft: self.draft.clone(), sel: self.sel, loaded: self.loaded, err: self.err.clone() }
    }
    fn rects(&self) -> Vec<MonRect> {
        self.draft.iter().zip(&self.outs).map(|(d, o)| mon_rect(o, d)).collect()
    }
}

/// The page's data as the panel shows it (a snapshot; layout stays pure).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageView {
    pub outs: Vec<OutputInfo>,
    pub draft: Vec<Draft>,
    pub sel: usize,
    pub loaded: bool,
    pub err: Option<String>,
}

impl PageView {
    /// Any output's draft differs from what niri reports (unsaved changes).
    pub fn dirty(&self) -> bool {
        self.draft.iter().zip(&self.outs).any(|(d, o)| *d != draft_from(o))
    }
}

/// The canvas box in unscrolled panel coordinates (drag maps through it).
fn canvas_box() -> Rect {
    Rect::new(SIDE_W + PAD, PAD + TITLE_H, W - SIDE_W - 2 * PAD, CANVAS_H)
}

fn content_h(pv: &PageView) -> u32 {
    let mut h = CANVAS_H + GAP + ROW_H; // canvas + header
    if pv.loaded && !pv.outs.is_empty() {
        let modes = pv.outs[pv.sel.min(pv.outs.len() - 1)].modes.len().min(254) as u32;
        h += (modes + 1) * ROW_H + 5 * ROW_H; // mode list + scale/transform(2)/on/buttons
        if pv.err.is_some() {
            h += ROW_H;
        }
    } else {
        h += 2 * ROW_H; // message + refresh
    }
    h
}

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag, capture: super::no_capture };

fn measure(v: &View, _m: &Mon) -> u32 {
    content_h(&v.monitors)
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let pv = &v.monitors;
    let scroll = c.scroll as i32;
    let box0 = canvas_box();

    // ---- the canvas: monitors proportional to logical size, draggable.
    if let Some(r) = c.vr(c.x0, c.y, c.x1 - c.x0, CANVAS_H) {
        c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::track()).radius(12.0), tag: None });
    }
    let rects: Vec<MonRect> = pv.draft.iter().zip(&pv.outs).map(|(d, o)| mon_rect(o, d)).collect();
    let f = fit(&rects, box0, CANVAS_PAD);
    for (i, r) in f.rects.iter().enumerate() {
        let ry = r.y as i32 - scroll;
        let Some(dr) = c.vr(r.x, ry, r.w, r.h) else { continue };
        let on = pv.draft.get(i).map(|d| d.on).unwrap_or(true);
        let sel = i == pv.sel;
        let bg = if !on {
            N::hover_tint()
        } else if sel {
            mix(N::menu_bg(), N::accent(), 0.18)
        } else {
            N::menu_bg()
        };
        if sel {
            // A 2px accent ring: a slightly larger panel under the fill.
            let ring = Rect::new(dr.x.saturating_sub(2), dr.y.saturating_sub(2), dr.w + 4, dr.h + 4);
            c.items.push(Item::Panel { rect: ring, style: Style::default().bg(N::accent()).radius(8.0), tag: None });
        }
        c.items.push(Item::Panel { rect: dr, style: Style::default().bg(bg).radius(6.0), tag: None });
        let name = pv.outs.get(i).map(|o| o.name.as_str()).unwrap_or("");
        let under = [N::track(), bg];
        let col = if on { N::fg_on(&under) } else { N::dim_on(&under) };
        c.text(Rect::new(dr.x, dr.y, dr.w, dr.h / 2), name, col, 12.0, 0.0, HAlign::Center);
        if let Some(o) = pv.outs.get(i) {
            let mode = pv.draft.get(i).and_then(|d| d.mode).and_then(|mi| o.modes.get(mi)).or_else(|| o.current());
            if let Some(m) = mode {
                let label = format!("{}\u{00d7}{}", m.width, m.height);
                c.text(Rect::new(dr.x, dr.y + dr.h / 2, dr.w, dr.h / 2), &label, N::dim_on(&under), 10.0, 0.0, HAlign::Center);
            }
        }
        let hr = c.hr(dr);
        c.hits.push(Hit { area: hr, track: hr, target: Act::MonDrag(i as u8).target() });
    }
    c.y += CANVAS_H as i32 + GAP as i32;

    // ---- the selected output's header.
    let y = c.y;
    if let Some(o) = pv.outs.get(pv.sel) {
        let sub = format!("{} \u{00b7} {}", o.identity(), if pv.draft.get(pv.sel).map(|d| d.on).unwrap_or(true) { "on" } else { "off" });
        c.label(y, &o.name, &sub);
    } else if pv.loaded {
        c.label(y, "No outputs", "niri reported none connected");
    } else {
        c.label(y, "Monitors", "reading niri's outputs");
    }
    c.y += ROW_I;

    if pv.loaded && !pv.outs.is_empty() {
        let oi = pv.sel.min(pv.outs.len() - 1);
        let o = &pv.outs[oi];
        let d = pv.draft.get(oi).copied().unwrap_or_else(|| draft_from(o));

        // ---- resolution + refresh: a row per mode (Auto first).
        let mode_row = |c: &mut Ctx, y: i32, label: &str, code: u8, on: bool| {
            let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H - 4) else { return };
            let t = Act::MonMode(code).target();
            let bg = if on { N::sel_tint() } else if c.hover == Some(t) { N::hover_tint() } else { [0, 0, 0, 0] };
            if bg[3] > 0 {
                c.items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius(8.0), tag: None });
            }
            c.text(Rect::new(r.x + 12, r.y, r.w - 24, r.h), label, if on { N::fg() } else { N::dim() }, 12.0, 0.0, HAlign::Left);
            let hr = c.hr(r);
            c.hits.push(Hit { area: hr, track: hr, target: t });
        };
        let y = c.y;
        mode_row(c, y, "Automatic (preferred)", 0, d.mode.is_none());
        c.y += ROW_I;
        for (mi, m) in o.modes.iter().enumerate().take(254) {
            let y = c.y;
            let label = format!("{}\u{00d7}{}  @{:.0} Hz{}", m.width, m.height, m.refresh_hz(), if m.is_preferred { "  (preferred)" } else { "" });
            mode_row(c, y, &label, (mi + 1) as u8, d.mode == Some(mi));
            c.y += ROW_I;
        }

        // ---- scale.
        let y = c.y;
        c.label(y, "Scale", "niri's output scale");
        let labels: Vec<String> = SCALES.iter().map(|s| if *s == 0.0 { "Auto".to_string() } else { format!("{s}") }).collect();
        let on = SCALES.iter().position(|s| (*s - d.scale).abs() < 0.001);
        c.seg(c.x1 - 52 * SCALES.len() as u32, c.mid(y), 52, &labels, on, &|k| Act::MonScale(k as u8));
        c.y += ROW_I;

        // ---- transform: a header row, then the full-width picker.
        let y = c.y;
        c.label(y, "Transform", "rotation / flip");
        c.y += ROW_I;
        let y = c.y;
        let labels: Vec<String> = TRANSFORM_LABELS.iter().map(|s| s.to_string()).collect();
        let on = TRANSFORMS.iter().position(|t| *t == d.transform);
        c.seg(c.x1 - 74 * TRANSFORMS.len() as u32, c.mid(y), 74, &labels, on, &|k| Act::MonTransform(k as u8));
        c.y += ROW_I;

        // ---- on / off.
        let y = c.y;
        c.label(y, "Enabled", "off disables the output");
        c.switch(c.x1 - 46, y, d.on, Act::MonOn.target());
        c.y += ROW_I;

        // ---- apply / cancel / refresh.
        let y = c.y;
        let bw = 110;
        c.button(c.x1 - 3 * bw - 20, c.mid(y), bw, SEG_H, "Apply", Act::MonApply);
        c.button(c.x1 - 2 * bw - 10, c.mid(y), bw, SEG_H, "Cancel", Act::MonCancel);
        c.button(c.x1 - bw, c.mid(y), bw, SEG_H, "Refresh", Act::MonRefresh);
        c.label(y, "Arrangement", if pv.dirty() { "unsaved changes: Apply saves, Cancel reverts" } else { "Apply saves to host.kdl; Cancel reverts" });
        c.y += ROW_I;

        if let Some(e) = &pv.err {
            let y = c.y;
            if let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) {
                c.text(r, e, N::quiet_ink(N::accent()), 11.0, 0.0, HAlign::Left);
            }
            c.y += ROW_I;
        }
    } else {
        let y = c.y;
        c.label(y, if pv.loaded { "Nothing to arrange" } else { "Reading outputs" }, "");
        c.y += ROW_I;
        let y = c.y;
        c.button(c.x1 - 110, c.mid(y), 110, SEG_H, "Refresh", Act::MonRefresh);
        c.y += ROW_I;
    }
}

// ------------------------------------------------------------------ glue --

fn niri_dir() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("."));
    home.join(".config/niri")
}

/// Re-read niri's outputs and reset the draft to them (the baseline).
pub(super) fn refresh(app: &mut AppState) {
    let st = &mut app.settings_monitors;
    match socket_path().ok_or_else(|| "NIRI_SOCKET not set".to_string()).and_then(|p| fetch_outputs(&p).map_err(|e| e.to_string())) {
        Ok(outs) => {
            let draft: Vec<Draft> = outs.iter().map(draft_from).collect();
            let sel = st.sel.min(outs.len().saturating_sub(1));
            st.outs = outs;
            st.draft = draft;
            st.sel = sel;
            st.loaded = true;
            st.err = None;
            st.drag = None;
        }
        Err(e) => {
            st.loaded = true;
            st.err = Some(format!("outputs: {e}"));
        }
    }
    app.dirty_settings();
}

/// Preview output `i`'s draft through temporary actions.
fn preview(app: &mut AppState, i: usize) {
    let st = &app.settings_monitors;
    let Some(o) = st.outs.get(i) else { return };
    let Some(d) = st.draft.get(i) else { return };
    let acts = preview_actions(o, &draft_from(o), d);
    let name = o.name.clone();
    let mut err = None;
    if let Some(path) = socket_path() {
        for a in acts {
            if let Err(e) = apply_output(&path, &name, &a) {
                err = Some(format!("preview {name}: {e}"));
                break;
            }
        }
    }
    app.settings_monitors.err = err;
    app.dirty_settings();
}

/// Persist every changed output to host.kdl in ONE locked read-modify-write
/// (the previous source is captured under the same flock, so a concurrent
/// pin-script write can't be rolled back to a stale snapshot), validate,
/// refresh on success.
fn apply(app: &mut AppState) {
    let dir = niri_dir();
    let host = dir.join("host.kdl");
    let config = dir.join("config.kdl");
    let st = &app.settings_monitors;
    let updates: Vec<(String, OutputUpdate)> = (0..st.outs.len())
        .filter(|&i| st.draft.get(i).is_some_and(|d| *d != draft_from(&st.outs[i])))
        .map(|i| (st.outs[i].identity(), apply_update(&st.outs[i], &st.draft[i])))
        .collect();
    if updates.is_empty() {
        return;
    }
    let prev = std::cell::RefCell::new(None);
    let result = crate::services::niri_cfg::edit_host(&host, |src| {
        *prev.borrow_mut() = Some(src.to_string());
        let mut text = src.to_string();
        for (key, u) in &updates {
            let doc = crate::services::niri_cfg::Doc::parse(&text).map_err(|e| e.to_string())?;
            text = crate::services::niri_cfg::upsert_output(&doc, key, u);
        }
        Ok::<_, String>(text)
    });
    if let Err(e) = result {
        app.settings_monitors.err = Some(format!("host.kdl: {e}"));
        app.dirty_settings();
        return;
    }
    if let Err(e) = validate(&config) {
        // Restore the previous host.kdl (locked) and keep the draft to retry.
        if let Some(p) = prev.into_inner() {
            let _ = crate::services::niri_cfg::edit_host(&host, |_| Ok::<_, String>(p));
        }
        app.settings_monitors.err = Some(format!("validate: {e}"));
        app.dirty_settings();
        return;
    }
    refresh(app); // niri reloaded host.kdl; re-read the new baseline
}

/// Revert the preview to the baseline (temporary actions back).
fn cancel(app: &mut AppState) {
    let st = &mut app.settings_monitors;
    let mut acts: Vec<(String, Vec<OutputAction>)> = Vec::new();
    for i in 0..st.outs.len() {
        let base = draft_from(&st.outs[i]);
        if st.draft.get(i).is_some_and(|d| *d != base) {
            acts.push((st.outs[i].name.clone(), preview_actions(&st.outs[i], &st.draft[i], &base)));
            st.draft[i] = base;
        }
    }
    st.err = None;
    st.drag = None;
    let mut err = None;
    if let Some(path) = socket_path() {
        for (name, list) in acts {
            for a in list {
                if let Err(e) = apply_output(&path, &name, &a) {
                    err = Some(format!("revert {name}: {e}"));
                }
            }
        }
    }
    st.err = err;
    app.dirty_settings();
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    let st = &mut app.settings_monitors;
    let oi = st.sel.min(st.outs.len().saturating_sub(1));
    match act {
        Act::MonMode(code) => {
            if let Some(d) = st.draft.get_mut(oi) {
                d.mode = if code == 0 { None } else { Some((code - 1) as usize) };
            }
        }
        Act::MonScale(k) => {
            if let Some(d) = st.draft.get_mut(oi) {
                d.scale = SCALES.get(k as usize).copied().unwrap_or(0.0);
            }
        }
        Act::MonTransform(k) => {
            if let Some(d) = st.draft.get_mut(oi) {
                d.transform = TRANSFORMS.get(k as usize).copied().unwrap_or(Transform::Normal);
            }
        }
        Act::MonOn => {
            if let Some(d) = st.draft.get_mut(oi) {
                d.on = !d.on;
            }
        }
        Act::MonApply => {
            apply(app);
            return true;
        }
        Act::MonCancel => {
            cancel(app);
            return true;
        }
        Act::MonRefresh => {
            refresh(app);
            return true;
        }
        _ => return false,
    }
    preview(app, oi);
    true
}

fn drag(app: &mut AppState, target: Target, phase: DragPhase) -> bool {
    let Target::Setting(k, a, _) = target else { return false };
    if k != Act::MonDrag(0).code().0 {
        return false;
    }
    let idx = a as usize;
    let st = &mut app.settings_monitors;
    match phase {
        DragPhase::Start { .. } => {
            if let Some(d) = st.draft.get(idx) {
                let s = fit(&st.rects(), canvas_box(), CANVAS_PAD).scale;
                st.drag = Some((idx, d.x, d.y, 0.0, 0.0, s));
                st.sel = idx;
                true
            } else {
                false
            }
        }
        DragPhase::Move { dx, dy } => {
            let Some((i, sx, sy, mut ax, mut ay, fs)) = st.drag else { return false };
            ax += dx;
            ay += dy;
            let s = fs as f64;
            let rects = st.rects();
            let mut r = rects.get(i).copied().unwrap_or(MonRect { x: 0, y: 0, w: 1, h: 1 });
            r.x = (sx as f64 + ax / s).round() as i32;
            r.y = (sy as f64 + ay / s).round() as i32;
            let others: Vec<MonRect> = rects.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, r)| *r).collect();
            let (nx, ny) = canvas::snap(r, &others, SNAP_TOL);
            let prev = st.draft.get(i).copied();
            if let Some(d) = st.draft.get_mut(i) {
                d.x = nx;
                d.y = ny;
            }
            st.drag = Some((i, sx, sy, ax, ay, fs));
            let moved = prev.map(|p| (p.x, p.y) != (nx, ny)).unwrap_or(false);
            // (Live preview is integration; tests exercise the math only.)
            if moved && !cfg!(test) {
                if let (Some(o), Some(path)) = (st.outs.get(i), socket_path()) {
                    let _ = apply_output(&path, &o.name, &OutputAction::Position(PositionSetting::Specific(nx, ny)));
                }
            }
            app.dirty_settings();
            true
        }
        DragPhase::End { dragged } => {
            if let Some((i, ..)) = st.drag.take() {
                if !dragged {
                    st.sel = i; // a click selects
                }
            }
            app.dirty_settings();
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> FontSet {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
    }

    fn base_view() -> View {
        View {
            mons: vec![Mon {
                name: "OUT-0".into(),
                look: 0,
                size: (1920, 1080),
                scale: 1.0,
                bar: Default::default(),
                dock_on: false,
                dock_edge: Edge::Bottom,
                dock_mode: Mode::Dodge,
                dock_reserve: false,
            }],
            here: 0,
            sel: 0,
            page: PAGE_MONITORS,
            carry: None,
            missing: Vec::new(),
            bar_look: 0,
            idle: Default::default(),
            night: Default::default(),
            niri: true,
            xic: None,
            monitors: Default::default(),
            kb: Default::default(),
            effects: Default::default(),
            layout: Default::default(),
            autostart: Default::default(),
            input: Default::default(),
        }
    }

    fn outs() -> Vec<OutputInfo> {
        let reply: serde_json::Value = serde_json::from_str(include_str!("../../services/compositor/fixtures/outputs.json")).unwrap();
        crate::services::compositor::niri_outputs::outputs_from_reply(&reply).unwrap()
    }

    #[test]
    fn draft_round_trips_the_reported_state() {
        let o = &outs()[1];
        let d = draft_from(o);
        assert!(d.on);
        assert_eq!(d.mode, o.current_mode);
        assert_eq!((d.x, d.y), (1706, -1100));
        assert_eq!(d.transform, Transform::Normal);
        // The baseline draft produces no preview actions and no dirty.
        assert!(preview_actions(o, &d, &d).is_empty());
    }

    #[test]
    fn preview_actions_cover_each_changed_field() {
        let o = &outs()[1];
        let base = draft_from(o);
        let mut d = base;
        d.x += 100;
        d.scale = 1.5;
        d.transform = Transform::Rot90;
        d.mode = Some(0);
        let acts = preview_actions(o, &base, &d);
        assert!(acts.contains(&OutputAction::Position(PositionSetting::Specific(1806, -1100))));
        assert!(acts.contains(&OutputAction::Scale(ScaleSetting::Specific(1.5))));
        assert!(acts.contains(&OutputAction::Transform(Transform::Rot90)));
        assert!(matches!(acts.iter().find(|a| matches!(a, OutputAction::Mode(_))), Some(OutputAction::Mode(ModeSetting::Mode(m))) if m.width == 2560));
        // Turning off sends Off and nothing else.
        let mut off = base;
        off.on = false;
        assert_eq!(preview_actions(o, &base, &off), vec![OutputAction::Off]);
    }

    #[test]
    fn apply_update_persists_mode_position_scale_transform_off() {
        let o = &outs()[1];
        let mut d = draft_from(o);
        d.x = 0;
        d.y = 0;
        d.scale = 2.0;
        d.transform = Transform::Rot90;
        let u = apply_update(o, &d);
        assert!(matches!(u.position, Some(Change::Set((0, 0)))));
        assert!(matches!(u.scale, Some(Change::Set(s)) if s == 2.0));
        assert!(matches!(u.transform, Some(Change::Set(Transform::Rot90))));
        assert!(matches!(u.off, Some(Change::Set(false))));
        // Auto scale clears the node; off sets it.
        d.scale = 0.0;
        d.on = false;
        let u = apply_update(o, &d);
        assert!(matches!(u.scale, Some(Change::Clear)));
        assert!(matches!(u.off, Some(Change::Set(true))));
    }

    #[test]
    fn mon_rect_follows_mode_scale_and_transform() {
        let o = &outs()[1];
        let mut d = draft_from(o);
        // current mode 2560x1600 at scale 1 normal.
        assert_eq!((mon_rect(o, &d).w, mon_rect(o, &d).h), (2560, 1600));
        d.scale = 2.0;
        assert_eq!((mon_rect(o, &d).w, mon_rect(o, &d).h), (1280, 800));
        d.transform = Transform::Rot90;
        assert_eq!((mon_rect(o, &d).w, mon_rect(o, &d).h), (800, 1280));
        d.mode = Some(2); // 640x480
        d.scale = 1.0;
        d.transform = Transform::Normal;
        assert_eq!((mon_rect(o, &d).w, mon_rect(o, &d).h), (640, 480));
    }

    #[test]
    fn content_height_matches_the_laid_out_rows() {
        let f = fonts();
        let o = outs();
        let pv = PageView { draft: o.iter().map(draft_from).collect(), sel: 1, loaded: true, outs: o, err: None };
        let v = View { monitors: pv.clone(), ..base_view() };
        let d = super::super::layout(&v, None, &f, &SetAnim::default(), 0);
        assert_eq!(measure(&v, &v.mons[0]), content_h(&pv));
        assert!(d.content_h == content_h(&pv));
        // Canvas hits exist for both monitors and sit in the canvas box.
        let drags: Vec<_> = d.hits.iter().filter(|h| matches!(h.target, Target::Setting(30, ..))).collect();
        assert_eq!(drags.len(), 2);
        for h in drags {
            assert!(h.area.y >= PAD + TITLE_H && h.area.bottom() <= PAD + TITLE_H + CANVAS_H);
        }
    }

    #[test]
    fn apply_preserves_a_reported_explicit_scale_on_a_position_edit() {
        let mut o = outs()[1].clone();
        o.logical.as_mut().unwrap().scale = 1.5;
        let base = draft_from(&o);
        assert_eq!(base.scale, 1.5, "baseline carries the reported scale, not Auto");
        let mut d = base;
        d.x += 100; // position-only edit
        let u = apply_update(&o, &d);
        assert!(matches!(u.scale, Some(Change::Set(s)) if s == 1.5), "a position edit must not Clear a configured scale");
        // The preview likewise sends no scale action for a position-only edit.
        assert!(!preview_actions(&o, &base, &d).iter().any(|a| matches!(a, OutputAction::Scale(_))));
        // Choosing Auto explicitly is what clears it.
        d.scale = 0.0;
        assert!(matches!(apply_update(&o, &d).scale, Some(Change::Clear)));
    }

    #[test]
    fn drag_uses_a_scale_fixed_at_start() {
        let mut app = AppState { runner: None, ..Default::default() };
        let o = outs();
        app.settings_monitors.outs = o.clone();
        app.settings_monitors.draft = o.iter().map(draft_from).collect();
        app.settings_monitors.loaded = true;
        let t = Act::MonDrag(1).target();
        assert!(drag(&mut app, t, DragPhase::Start { x: 0.0, y: 0.0 }));
        let s0 = app.settings_monitors.drag.unwrap().5;
        let mut xs = Vec::new();
        for _ in 0..3 {
            assert!(drag(&mut app, t, DragPhase::Move { dx: 100.0, dy: 0.0 }));
            xs.push(app.settings_monitors.draft[1].x);
            assert_eq!(app.settings_monitors.drag.unwrap().5, s0, "the draw scale stays fixed mid-drag");
        }
        let (d1, d2) = (xs[1] - xs[0], xs[2] - xs[1]);
        assert!(d1 > 0 && (d1 - d2).abs() <= 1, "linear travel, no runaway: {d1} vs {d2}");
    }

    /// `XIQ_PREVIEW=/path.ppm cargo test monitors_preview -- --ignored`
    /// Renders the Monitors page with the captured live outputs.
    #[test]
    #[ignore]
    fn monitors_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let sc = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
        let scroll = std::env::var("XIQ_SCROLL").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        let f = fonts();
        let o = outs();
        let pv = PageView { draft: o.iter().map(draft_from).collect(), sel: 1, loaded: true, outs: o, err: None };
        let v = View { monitors: pv, ..base_view() };
        let d = super::super::layout(&v, None, &f, &SetAnim::default(), scroll);
        let h = super::super::height(&v);
        let (w, hh) = (up(W, sc), up(h, sc));
        let mut fb = crate::ui::render::fb::Framebuf::new(w, hh);
        fb.view().fill(0xFF_44_50_60);
        let mut b = fb.view().with_scale(sc);
        let r = crate::ui::scene::CpuRenderer::new(&f);
        let full = Rect::new(0, 0, W, h);
        r.render(&d.items[..d.page_start], &mut b.clipped(full));
        r.render(&d.items[d.page_start..], &mut b.clipped(full).clipped(Rect::new(SIDE_W, PAD + TITLE_H, W - SIDE_W, h - 2 * PAD - TITLE_H)));
        let mut out = format!("P6 {w} {hh} 255\n").into_bytes();
        for y in 0..hh {
            for x in 0..w {
                let p = fb.pixel(x, y);
                out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        std::fs::write(path, out).unwrap();
    }
}
