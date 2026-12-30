//! The Screens page on xic: every screen where it stands, to be dragged beside
//! another, and of the one that is chosen whether it is the primary one, how
//! large everything is on it, its size and rate, and which workspaces it has,
//! unless they belong to no screen.
//! xic is told at once, and again whenever it starts. ([`super::monitors`] is
//! niri's.)

use super::monitors::canvas::{fit, MonRect};
use super::*;
use crate::services::compositor::ScreenMode;
use place::Named;
use std::sync::Arc;
use std::time::Instant;

mod modes;
pub mod place;
pub(in crate::app) mod trial;

/// xic's settings that are this page's.
const OURS: [&str; 5] = ["screens", "modes", "primary", "workspaces", "free-workspaces"];

const CANVAS: Rect = Rect { x: 0, y: 0, w: X1 - X0, h: 250 };
const CANVAS_PAD: u32 = 16;
/// How near to in line is in line, in the canvas's pixels.
const NEAR: f32 = 9.0;
const WS_W: u32 = 30;
const WS_GAP: u32 = 4;

/// One of the screens.
#[derive(Clone, Debug, PartialEq)]
pub struct One {
    pub named: Named,
    pub px: (u32, u32),
    /// Refreshes a second, in thousandths.
    pub rate: i32,
    /// Where it stands among all, as large as what is on it takes it to be.
    pub at: MonRect,
    /// In 120ths.
    pub scale: u32,
    pub primary: bool,
    /// What sizes and rates it offers; none if it can have no other.
    pub modes: Vec<ScreenMode>,
    pub shot: Option<Arc<Vec<u32>>>,
}

/// What the page shows; the screens are the panel's own `mons`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageView {
    pub outs: Vec<One>,
    /// This xic can be told all that.
    pub able: bool,
    /// And what size and rate a screen is to have.
    pub moded: bool,
    pub trial: Option<modes::Tried>,
    /// Something here was changed for good.
    pub changed: bool,
    /// Workspaces belong to no screen: they open on the one the user is on.
    /// None if this xic knows nothing of that.
    pub free: Option<bool>,
    /// Each workspace's name, and the screen it is on.
    pub workspaces: Vec<(String, Option<usize>)>,
    /// The screen that is dragged: where it is now, and where it would stand.
    pub held: Option<(usize, MonRect, MonRect)>,
}

#[derive(Default)]
pub struct State {
    /// The screen that is dragged, where from, how far, and how large the
    /// canvas draws them.
    drag: Option<(usize, MonRect, (f64, f64), f64)>,
    /// Where they were put, until xic says so too.
    put: Option<Vec<MonRect>>,
    /// Their wallpapers, small.
    shots: Vec<(String, Arc<Vec<u32>>)>,
}

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag, capture: super::no_capture };

/// What a rate is called: 165 Hz, 59.94 Hz.
fn hertz(rate: i32) -> String {
    let hz = f64::from(rate) / 1000.0;
    if (hz - hz.round()).abs() < 0.05 { format!("{} Hz", hz.round()) } else { format!("{hz:.2} Hz") }
}

/// The key of side `k` of screen `i`'s picture; 4 and up are of where it would
/// stand.
fn key(i: usize, k: usize) -> u32 {
    8 << 24 | (i as u32) << 8 | k as u32
}

fn layout(c: &mut Ctx, v: &View, m: &Mon) {
    let pv = &v.screens;
    if !pv.able {
        c.label(c.y, "This needs the newer xic", "it is there after you log out and in again");
        c.y += ROW_I;
        return;
    }
    c.group("Where they stand");
    canvas(c, v);
    let more = pv.outs.len() > 1;
    let (name, sub) = if more {
        ("Drag a screen to where it stands", "the pointer goes from one to the next where they touch")
    } else {
        ("One screen", "another one is here as soon as it is plugged in")
    };
    c.label(c.y, name, sub);
    c.also("arrange monitors position displays order left right");
    if pv.changed {
        c.button(c.x1 - 110, c.mid(c.y), 110, SEG_H, "Undo all", Act::ScreensReset);
    }
    c.y += ROW_I;

    let Some(one) = pv.outs.get(v.sel) else { return };
    c.group(&m.called);
    let y = c.y;
    let free = pv.free == Some(true);
    c.label(y, "Primary screen", if free { "you start here" } else { "you start here, and workspaces without a screen come here" });
    c.also("main monitor default first");
    if one.primary {
        let w = c.fonts.measure(Family::Sans, "This is it", 13.0, 0.0) + 4;
        let x = c.x1 - w;
        c.beside(x - 22, y, ROW_H);
        if let Some(r) = c.vr(x, y, w, ROW_H) {
            c.items.push(Item::Icon { rect: Rect::new(x - 22, r.y + (ROW_H - 15) / 2, 15, 15), icon: Icon::Star, color: N::accent() });
            c.text(r, "This is it", N::fg(), 13.0, 0.0, HAlign::Right);
        }
    } else {
        c.button(c.x1 - 130, c.mid(y), 130, SEG_H, "Make it that", Act::ScreenPrimary);
    }
    c.y += ROW_I;

    let sizes = place::SCALES.map(|s| format!("{}%", s * 100 / 120));
    let sizes: Vec<&str> = sizes.iter().map(String::as_str).collect();
    let on = place::SCALES.iter().position(|s| *s == one.scale);
    c.choose("Size of everything", "100 and 200% are the sharpest", &sizes, on, &|k| Act::ScreenScale(k as u8));
    c.also("scale zoom larger smaller resolution");

    modes::rows(c, pv, v.sel);

    workspaces(c, pv, v.sel, &m.called);
}

/// Where an empty workspace opens. If that is on a screen of its own, also which
/// one each has: those of the chosen screen are lit.
fn workspaces(c: &mut Ctx, pv: &PageView, sel: usize, called: &str) {
    let n = pv.workspaces.len() as u32;
    if n == 0 {
        return;
    }
    c.group("Workspaces");
    if let Some(free) = pv.free {
        let names = ["On its own screen", "On the screen you are on"];
        c.choose("An empty workspace opens", "one with windows stays where it is", &names, Some(free as usize), &|k| Act::ScreenWsFree(k as u8));
        c.also("free workspaces monitor locked fixed hyprland follow");
        if free {
            return;
        }
    }
    let y = c.y;
    let says = if pv.outs.len() > 1 { format!("press one to bring it to {called}") } else { "all of them are here".into() };
    c.label(y, "Workspaces of this screen", &says);
    let x = c.x1 - n * WS_W - (n - 1) * WS_GAP;
    c.beside(x, y, ROW_H);
    for (k, (name, on)) in pv.workspaces.iter().enumerate() {
        let t = Act::ScreenWs(k as u8).target();
        let lit = c.anim.get(key_switch(t), (*on == Some(sel)) as u8 as f32);
        let Some(r) = c.vr(x + k as u32 * (WS_W + WS_GAP), c.mid(y), WS_W, SEG_H) else { continue };
        let rest = if c.hover == Some(t) { N::sel_tint() } else { N::track() };
        c.items.push(Item::Panel { rect: r, style: Style::default().bg(mix(rest, N::accent(), lit)).radius(10.0), tag: None });
        c.text(r, name, mix(N::dim_on(&[N::track()]), N::on_accent(), lit), 13.0, 0.0, HAlign::Center);
        c.hit(r, t);
    }
    c.y += ROW_I;
}

/// The screens as they stand, gliding to where they are put.
fn canvas(c: &mut Ctx, v: &View) {
    let pv = &v.screens;
    let top = c.y + CARD_PAD;
    if let Some(r) = c.vr(c.x0, top, CANVAS.w, CANVAS.h) {
        c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::track()).radius(12.0), tag: None });
    }
    let all: Vec<MonRect> = pv.outs.iter().map(|o| o.at).collect();
    let f = fit(&all, CANVAS, CANVAS_PAD);
    let drawn = |m: &MonRect| {
        let (k, x, y) = (f.scale, f.offset.0 + m.x as f32 * f.scale, f.offset.1 + m.y as f32 * f.scale);
        [x, y, m.w as f32 * k, m.h as f32 * k]
    };
    let rect = |[x, y, w, h]: [f32; 4]| {
        // (Its edges are rounded, not its size: neighbours stay neighbours.)
        let edge = |v: f32, most: u32| v.round().clamp(0.0, most as f32) as u32;
        let (l, t) = (edge(x, CANVAS.w), edge(y, CANVAS.h));
        (l, t, edge(x + w, CANVAS.w).saturating_sub(l).max(1), edge(y + h, CANVAS.h).saturating_sub(t).max(1))
    };
    let held = pv.held.map(|(i, ..)| i);
    if let Some((i, _, to)) = &pv.held {
        // Where it would stand, if it were let go.
        let to = drawn(to);
        let (x, y, w, h) = rect(std::array::from_fn(|k| c.anim.get(key(*i, 4 + k), to[k])));
        if let Some(r) = c.vr(c.x0 + x, top + y as i32, w, h) {
            c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::accent()).radius(10.0), tag: None });
            let inner = Rect::new(r.x + 2, r.y + 2, r.w.saturating_sub(4), r.h.saturating_sub(4));
            c.items.push(Item::Panel { rect: inner, style: Style::default().bg(mix(N::menu_bg(), N::accent(), 0.25)).radius(8.0), tag: None });
        }
    }
    // The one that is dragged lies over the others.
    let order = (0..pv.outs.len()).filter(|i| Some(*i) != held).chain(held);
    for i in order {
        let at = match &pv.held {
            Some((k, now, _)) if *k == i => drawn(now).iter().enumerate().map(|(k, to)| c.anim.hold(key(i, k), *to)).collect::<Vec<_>>(),
            _ => drawn(&pv.outs[i].at).iter().enumerate().map(|(k, to)| c.anim.get(key(i, k), *to)).collect(),
        };
        let (x, y, w, h) = rect([at[0], at[1], at[2], at[3]]);
        if let Some(r) = c.vr(c.x0 + x, top + y as i32, w, h) {
            screen(c, v, i, r);
        }
    }
    c.y = top + CANVAS.h as i32 + CARD_PAD;
}

fn screen(c: &mut Ctx, v: &View, i: usize, r: Rect) {
    let one = &v.screens.outs[i];
    let t = Act::ScreenDrag(i as u8).target();
    let plain = |r, bg, radius| Item::Panel { rect: r, style: Style::default().bg(bg).radius(radius), tag: None };
    let lit = c.anim.get(key(i, 8), if i == v.sel { 1.0 } else if c.hover == Some(t) { 0.4 } else { 0.0 });
    c.items.push(plain(r, mix(N::menu_bg(), N::accent(), lit), 10.0));
    let inner = Rect::new(r.x + 3, r.y + 3, r.w.saturating_sub(6), r.h.saturating_sub(6));
    let (ink, quiet) = match &one.shot {
        Some(px) => {
            let (sw, sh) = (crate::services::wallpaper::THUMB_W, crate::services::wallpaper::THUMB_H);
            c.items.push(Item::Cover { rect: inner, radius: 7.0, sw, sh, px: px.clone(), dim: 0.5, there: 1.0, fade: None });
            ([255; 4], [255, 255, 255, 200])
        }
        None => {
            c.items.push(plain(inner, N::menu_bg(), 7.0));
            (N::fg(), N::dim())
        }
    };
    let mid = inner.y + inner.h / 2;
    let w = inner.w.saturating_sub(12);
    if inner.h >= 44 {
        c.text(Rect::new(inner.x + 6, mid - 20, w, 20), &v.mons[i].called, ink, 14.0, 0.0, HAlign::Center);
        c.text(Rect::new(inner.x + 6, mid, w, 18), &format!("{} \u{00d7} {}", one.px.0, one.px.1), quiet, 12.0, 0.0, HAlign::Center);
    }
    if one.primary && inner.h >= 80 {
        c.items.push(Item::Icon { rect: Rect::new(inner.x + (inner.w - 16) / 2, mid - 42, 16, 16), icon: Icon::Star, color: if one.shot.is_some() { ink } else { N::accent() } });
    }
    c.hit(r, t);
}

/// What the page shows of these screens, the panel's own in its order.
pub(super) fn view(app: &AppState, named: &[usize]) -> PageView {
    let Some(backend) = app.backend.as_ref().filter(|b| b.name() == "xic") else { return PageView::default() };
    let value = |name: &str| backend.settings().iter().find(|s| s.name == name).map(|s| s.value.as_str());
    let (Some(_), Some(primary)) = (value("screens"), value("primary")) else { return PageView::default() };
    let st = &app.settings_screens;
    let ids: Vec<(&str, &str)> = named.iter().map(|&i| (app.outs[i].name.as_str(), app.outs[i].identity.as_str())).collect();
    let names = place::named(&ids);
    // (xic does not say which one it is if it was never chosen: it is the
    // laptop's own, or the first.)
    let first = || ids.iter().position(|(connector, _)| connector.starts_with("eDP")).unwrap_or(0);
    let primary = names.iter().position(|n| place::names(primary, n)).unwrap_or_else(first);
    let mut outs: Vec<One> = named
        .iter()
        .zip(names)
        .enumerate()
        .map(|(k, (&i, named))| {
            let o = &app.outs[i];
            let (w, h) = if o.logical.0 > 0 { o.logical } else { (o.geom_w.max(1), o.geom_h.max(1)) };
            let scale = (o.geom_w * 120 + w / 2) / w.max(1);
            let shot = st.shots.iter().find(|(name, _)| *name == o.name).map(|(_, px)| px.clone());
            let (px, at) = ((o.geom_w, o.geom_h), MonRect { x: o.lies.0, y: o.lies.1, w, h });
            One { named, px, rate: o.rate, at, scale, primary: k == primary, modes: backend.modes(&o.name).to_vec(), shot }
        })
        .collect();
    if let Some(put) = st.put.as_ref().filter(|put| put.len() == outs.len()) {
        outs.iter_mut().zip(put).for_each(|(o, at)| o.at = *at);
    }
    let held = st.drag.and_then(|(i, from, by, k)| {
        let moved = MonRect { x: from.x + (by.0 / k).round() as i32, y: from.y + (by.1 / k).round() as i32, ..from };
        let others: Vec<MonRect> = outs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o.at).collect();
        (i < outs.len()).then(|| (i, moved, place::land(moved, &others, (f64::from(NEAR) / k) as i32)))
    });
    let on = |output: &str| named.iter().position(|&i| app.outs[i].name == output);
    let mut all: Vec<_> = app.model.comp.workspaces.iter().collect();
    all.sort_by_key(|w| w.id);
    PageView {
        able: true,
        moded: value("modes").is_some(),
        trial: app.screen_trial.as_ref().and_then(|t| t.tried(&outs)),
        changed: OURS.iter().any(|name| backend.keeps(name)),
        free: value("free-workspaces").map(|v| v == "on"),
        workspaces: all.into_iter().take(12).map(|w| (w.name.clone(), on(&w.output))).collect(),
        outs,
        held,
    }
}

/// The page is opened: how the screens look now.
pub(super) fn opened(app: &mut AppState) {
    let of = |o: &Out| Some((o.name.clone(), crate::services::wallpaper::small(o.wall.picture()?)?));
    let shots = app.outs.iter().filter(|o| !o.gone).filter_map(of).collect();
    app.settings_screens = State { shots, ..Default::default() };
}

impl AppState {
    /// The compositor says where a screen lies.
    pub(crate) fn screen_lies(&mut self, i: usize, at: Option<(i32, i32)>, size: Option<(u32, u32)>) {
        let Some(o) = self.outs.get_mut(i) else { return };
        (o.lies, o.logical) = (at.unwrap_or(o.lies), size.unwrap_or(o.logical));
        o.is_large(size.unwrap_or((0, 0)));
        self.settings_screens.put = None;
        self.dirty_settings();
    }
}

/// Has xic put them there, each at its scale.
fn put(app: &mut AppState, outs: &[One]) {
    let all: Vec<_> = outs.iter().map(|o| (&o.named, o.at, o.scale)).collect();
    keep(app, "screens", |was| place::placed(was, &all));
    app.settings_screens.put = Some(outs.iter().map(|o| o.at).collect());
}

/// Changes one of xic's settings, for good.
fn keep(app: &mut AppState, name: &str, to: impl Fn(&str) -> String) {
    let Some(backend) = app.backend.as_mut() else { return };
    let was = backend.settings().iter().find(|s| s.name == name).map_or("auto", |s| s.value.as_str());
    let value = to(was);
    backend.keep_setting(name, &value);
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    let v = app.settings_view(app.settings.unwrap_or(0));
    let (mut outs, sel, chosen) = (v.screens.outs.clone(), v.sel, modes::chosen(&v.screens, v.sel));
    let Some(named) = outs.get(sel).map(|o| o.named.clone()) else { return false };
    match act {
        Act::ScreenPrimary => keep(app, "primary", |_| named.key.clone()),
        Act::ScreenScale(k) => {
            let Some(&scale) = place::SCALES.get(k as usize) else { return false };
            let one = &mut outs[sel];
            let size = |px: u32| (px * 120 + scale / 2) / scale;
            (one.scale, one.at.w, one.at.h) = (scale, size(one.px.0), size(one.px.1));
            let mut at: Vec<MonRect> = outs.iter().map(|o| o.at).collect();
            place::gather(&mut at, sel);
            outs.iter_mut().zip(at).for_each(|(o, at)| o.at = at);
            put(app, &outs);
        }
        Act::ScreenWs(k) => {
            let Some((name, _)) = v.screens.workspaces.get(k as usize).filter(|(_, on)| *on != Some(sel)) else { return false };
            keep(app, "workspaces", |was| place::brought(was, name, &named));
        }
        Act::ScreenWsFree(on) => keep(app, "free-workspaces", |_| if on == 1 { "on" } else { "off" }.into()),
        Act::ScreenSize(k) => {
            let all = &outs[sel].modes;
            let rate = chosen.map_or(0, |(_, rate)| rate);
            let Some(to) = modes::sizes(all).get(k as usize).and_then(|size| modes::at_size(all, *size, rate)) else { return false };
            trial::begin(app, &named, to, Instant::now());
        }
        Act::ScreenRate(k) => {
            let Some((size, _)) = chosen else { return false };
            let Some(&to) = modes::rates(&outs[sel].modes, size).get(k as usize) else { return false };
            trial::begin(app, &named, to, Instant::now());
        }
        Act::ScreenKeep => trial::keep(app, &outs),
        Act::ScreenBack => app.trial_over(),
        Act::ScreensReset => {
            app.screen_trial = None;
            let Some(backend) = app.backend.as_mut() else { return false };
            OURS.iter().for_each(|name| backend.forget_setting(name));
            app.settings_screens.put = None;
        }
        _ => return false,
    }
    true
}

fn drag(app: &mut AppState, target: Target, phase: DragPhase) -> bool {
    let Target::Setting(k, a, b) = target else { return false };
    let Some(Act::ScreenDrag(i)) = Act::from_code((k, a, b)) else { return false };
    match phase {
        DragPhase::Start { .. } => {
            let outs = app.settings_view(app.settings.unwrap_or(0)).screens.outs;
            let all: Vec<MonRect> = outs.iter().map(|o| o.at).collect();
            let Some(&from) = all.get(i as usize) else { return false };
            app.settings_tab = Some(i as usize);
            if all.len() > 1 {
                let k = f64::from(fit(&all, CANVAS, CANVAS_PAD).scale);
                app.settings_screens.drag = Some((i as usize, from, (0.0, 0.0), k));
                for side in 4..8 {
                    app.settings_anim.forget(key(i as usize, side), 0.0);
                }
            }
            app.dirty_settings();
        }
        DragPhase::Move { dx, dy } => {
            if let Some((_, _, by, _)) = &mut app.settings_screens.drag {
                *by = (by.0 + dx, by.1 + dy);
            }
        }
        DragPhase::End { dragged } => {
            let v = app.settings_view(app.settings.unwrap_or(0)).screens;
            app.settings_screens.drag = None;
            if let Some((i, _, to)) = v.held.filter(|_| dragged) {
                let mut outs = v.outs;
                let mut at: Vec<MonRect> = outs.iter().map(|o| o.at).collect();
                at[i] = to;
                place::gather(&mut at, i);
                outs.iter_mut().zip(at).for_each(|(o, at)| o.at = at);
                put(app, &outs);
            }
        }
    }
    true
}

#[cfg(test)]
pub(super) mod tests;
