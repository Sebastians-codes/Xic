//! Pointer input and the hover state machine (Notch.qml): what opens and
//! closes as the pointer moves, presses, drags and scrolls.

use super::*;
use crate::bar::parts::Part;

/// A laid-out pointer target: `area` receives input (generous); `track` is
/// the drawn element (the slider/seek track, or the icon box).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub area: Rect,
    pub track: Rect,
    pub target: Target,
}

/// An in-progress press on a slider (levels or seek).
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub target: Target,
    pub track: Rect,
    /// Where it was pressed, along the track.
    pub press_x: f64,
    /// Moved past the threshold: it's a drag, not a click.
    pub dragged: bool,
    pub left: bool,
}

/// Where the pointer is: which output, which surface, surface coordinates.
#[derive(Clone, Copy, Debug)]
pub struct Ptr {
    pub out: usize,
    pub kind: Kind,
    pub x: f64,
    pub y: f64,
}

use crate::config::{DRAG_THRESHOLD, SCROLL_STEP};
/// Notch.qml `npGrace`/`calGrace`: a droplet panel stays open this long
/// after the pointer leaves both its trigger (song text / date) and it.
pub(super) const NP_GRACE: Duration = Duration::from_millis(N::GRACE_MS);
/// Notch.qml `latchT`: the bar stays open this long after the pointer leaves
/// it, so crossing between the bar and the panel can't flicker it shut.
pub(super) const LATCH: Duration = Duration::from_millis(N::LATCH_MS);

/// Slider position under `x` as 0..=1 of `track`.
pub fn slider_frac(track: Rect, x: f64) -> f32 {
    if track.w == 0 {
        return 0.0;
    }
    ((x - track.x as f64) / track.w as f64).clamp(0.0, 1.0) as f32
}

/// Where on a level (x, y) is, along it: it goes up the screen where it stands.
fn along(track: Rect, x: f64, y: f64) -> f64 {
    if track.h > track.w { y } else { x }
}

/// What a level is at there, as [`slider_frac`] has it.
fn level_at(track: Rect, x: f64, y: f64) -> f32 {
    if track.h > track.w { 1.0 - slider_frac(Rect::new(track.y, 0, track.h, 1), y) } else { slider_frac(track, x) }
}

impl AppState {
    pub(super) fn hit_at(&self) -> Option<Hit> {
        let p = self.pointer?;
        let out = self.outs.get(p.out)?;
        let (x, y) = (p.x.max(0.0) as u32, p.y.max(0.0) as u32);
        let hits = match p.kind {
            Kind::Bar => &out.hits,
            k => &out.drop(k).hits,
        };
        hits.iter()
            .copied()
            .find(|h| x >= h.area.x && x < h.area.right() && y >= h.area.y && y < h.area.bottom())
    }

    /// Pointer over the now-playing text in the open bar (Notch.qml
    /// `dropZone`, enabled only when the droplet is out and the bar open).
    pub(super) fn np_zone_hover(&self) -> bool {
        let Some(p) = self.pointer.filter(|p| p.kind == Kind::Bar) else { return false };
        if self.ptr_reveal() < 0.99 || self.drop_reveal.value() < 0.5 {
            return false;
        }
        let Some(z) = self.outs.get(p.out).and_then(|o| o.np_zone) else { return false };
        let (x, y) = (p.x, p.y);
        x >= z.x as f64 && x < z.right() as f64 && y >= z.y as f64 && y < z.bottom() as f64
    }

    /// The date in the open bar (Notch.qml `dateMa`), or a classic one's clock,
    /// if the pointer is over it.
    pub(super) fn date_hover(&self) -> Option<Target> {
        self.pointer.filter(|p| p.kind == Kind::Bar && self.ptr_reveal() >= 0.99)?;
        self.hit_at().map(|h| h.target).filter(|t| [Target::Date, Target::Time].contains(t))
    }

    /// One droplet's hover source with its grace timer: open while `src`,
    /// and for `NP_GRACE` after it ends. Returns whether it is open.
    pub(super) fn grace(src: bool, was: &mut bool, until: &mut Option<Instant>, now: Instant) -> bool {
        if src {
            *until = None;
        } else if *was {
            *until = Some(now + NP_GRACE);
        }
        *was = src;
        src || until.is_some_and(|t| now < t)
    }

    /// The hover state machine from Notch.qml: what is open follows where
    /// the pointer is, with grace timers so crossing gaps doesn't flicker.
    ///
    /// - np panel: open while hovering the song text or the panel, and for
    ///   `NP_GRACE` after leaving both. Calendar: same, with the date.
    /// - hovering one droplet's trigger drops the other's grace hold, so only
    ///   one panel lingers (Notch.qml clears `sysHoldOpen`/`calHoldOpen`).
    /// - bar: open while hovering the bar or a panel, for `LATCH` after, while
    ///   a panel is open, and until every panel has fully rolled back up.
    pub(super) fn update_open(&mut self) {
        let now = Instant::now();
        self.follow_pointer_output();
        // Only the active output's surfaces open things (the pointer can be
        // on another output while this one's panels roll up).
        let on_active = self.pointer.is_none_or(|p| !p.kind.follows_bar() || p.out == self.active_out);
        // The bar's own menu keeps it open, and has the place of its panels.
        let menu = self.menu.is_some_and(|m| m.widget == Kind::Bar && m.out == self.active_out);
        if menu {
            (self.np_hold_until, self.cal_hold_until, self.sys_hold_until) = (None, None, None);
            (self.np_src_was, self.cal_src_was, self.sys_src_was) = (false, false, false);
        }
        let sys_src = self.popup_wanted() && on_active && !menu;
        let free = |app: &Self, kind| on_active && !menu && !app.popup_in_the_way(kind);
        let np_src = (self.np_zone_hover() || self.hover[Kind::Np.code()]) && free(self, Kind::Np);
        let date = self.date_hover();
        self.cal_from = date.or(self.cal_from);
        let cal_src = (date.is_some() || self.hover[Kind::Cal.code()]) && free(self, Kind::Cal);
        // Hovering one droplet's trigger drops the others' grace holds.
        if np_src || cal_src || sys_src {
            if !np_src {
                self.np_hold_until = None;
            }
            if !cal_src {
                self.cal_hold_until = None;
            }
            if !sys_src {
                self.sys_hold_until = None;
            }
        }
        let np_open = Self::grace(np_src, &mut self.np_src_was, &mut self.np_hold_until, now);
        let cal_open = Self::grace(cal_src, &mut self.cal_src_was, &mut self.cal_hold_until, now);
        let sys_open = Self::grace(sys_src, &mut self.sys_src_was, &mut self.sys_hold_until, now) || self.popup_held();

        // The launcher (bottom edge) doesn't hold the bar open.
        // The closed bar opens from the clock pill's tip only (its last 30%):
        // the rest of it — and the strip a tucked pill leaves — just shows
        // the pill. Once open, anywhere on the bar keeps it open.
        let bar_opens = self.hover[Kind::Bar.code()] && self.bar_hover_opens();
        let any = menu || on_active && (bar_opens || [Kind::Np, Kind::Cal, Kind::Sys].iter().any(|k| self.hover[k.code()]));
        if any {
            self.latch_until = None;
        } else if self.any_was {
            self.latch_until = Some(now + LATCH);
        }
        self.any_was = any;
        let latch = self.latch_until.is_some_and(|t| now < t);

        let expanded = any || latch || np_open || cal_open || sys_open || self.pinned;
        let retracted = |t: &crate::ui::anim::Tween| t.value() < 0.001 && t.target() == 0.0;
        let panels_retracted = retracted(&self.np_ext) && retracted(&self.cal_ext) && retracted(&self.sys_ext);
        let had = std::mem::replace(&mut self.bar_wants, expanded || !panels_retracted);
        if self.bar_wants && !had {
            self.fresh_stats(); // the bar tells of the battery and the network
        }
        self.reveal.to(if self.bar_wants { 1.0 } else { 0.0 });

        let show_bar = expanded || self.reveal_of(self.active_out) > 0.001;
        // A widget detached on this monitor replaces its panel here.
        let active = self.outs.get(self.active_out).map(|o| o.name.clone()).unwrap_or_default();
        let np_target =
            if np_open && show_bar && !self.model.np.player.is_empty() && self.bar_prefs.np(&active) { 1.0 } else { 0.0 };
        let cal_open = cal_open && !self.widgets.has_on(W::Cal, &active);
        if np_target > 0.0 && self.np_ext.target() == 0.0 {
            self.refresh_position(); // fresh position as it opens
        }
        self.np_ext.to(np_target);
        if cal_open && show_bar && self.cal_ext.target() == 0.0 {
            // A fresh open always starts on the current month.
            if self.cal_offset != 0 && self.cal_ext.value() < 0.001 {
                self.cal_offset = 0;
                self.dirty_drop(Kind::Cal);
            }
        }
        self.cal_ext.to(if cal_open && show_bar { 1.0 } else { 0.0 });
        self.sys_ext.to(if sys_open && show_bar { 1.0 } else { 0.0 });
    }

    /// Is the pointer on the bar somewhere that opens (or holds) it?
    fn bar_hover_opens(&self) -> bool {
        let Some(p) = self.pointer.filter(|p| p.kind == Kind::Bar) else { return false };
        if self.reveal_of(p.out) > 0.3 {
            return true; // open (or opening): the whole bar holds it
        }
        let Some(name) = self.outs.get(p.out).map(|o| o.name.as_str()) else { return true };
        if !self.clock_shown(name) {
            return true; // no pill: the hover area opens it, as before
        }
        tip_opens(p.y, self.tuck_of(p.out))
    }

    /// Reveal of output `i`'s bar: the active output's, a previous one
    /// still collapsing, or closed.
    pub(super) fn reveal_of(&self, i: usize) -> f32 {
        if self.bar_style(i) != STYLE_NOTCH {
            return 1.0; // a classic bar is always there
        }
        if i == self.active_out {
            self.reveal.value()
        } else {
            self.fading.filter(|(o, _)| *o == i).map_or(0.0, |(_, a)| a.value())
        }
    }

    /// Reveal of the bar under the pointer.
    pub(super) fn ptr_reveal(&self) -> f32 {
        self.pointer.map_or(0.0, |p| self.reveal_of(p.out))
    }

    /// The bar and its panels live on one output at a time: the one the
    /// pointer uses. Moving to another output's bar or panel lets go of the
    /// old one (its holds drop, its panels roll up); once they're up, the
    /// active output switches and the old bar collapses on its own.
    fn follow_pointer_output(&mut self) {
        if let Some(p) = self.pointer.filter(|p| p.kind.follows_bar()) {
            self.bar_to(p.out);
        }
    }

    /// The bar opens on output `po` from now on.
    pub(super) fn bar_to(&mut self, po: usize) {
        if po == self.active_out {
            return;
        }
        self.unpin_popup();
        self.np_hold_until = None;
        self.cal_hold_until = None;
        self.sys_hold_until = None;
        self.latch_until = None;
        (self.np_src_was, self.cal_src_was, self.sys_src_was, self.any_was) = (false, false, false, false);
        let up = |t: &crate::ui::anim::Tween| t.value() < 0.001;
        if !(up(&self.np_ext) && up(&self.cal_ext) && up(&self.sys_ext)) {
            return; // update_open retracts them; switch once they're up
        }
        let resume = self.fading.take().filter(|(o, _)| *o == po).map(|(_, a)| a);
        let fresh = crate::ui::anim::Anim::spring(0.0, N::REVEAL_K, 1.0);
        let mut old = std::mem::replace(&mut self.reveal, resume.unwrap_or(fresh));
        old.to(0.0);
        self.fading = Some((self.active_out, old));
        self.active_out = po;
        self.dirty();
    }

    /// Timers still pending (the loop must keep waking to expire them).
    pub(super) fn timers_pending(&self) -> bool {
        let now = Instant::now();
        [self.np_hold_until, self.cal_hold_until, self.sys_hold_until, self.latch_until].iter().any(|t| t.is_some_and(|t| now < t))
    }

    /// Pointer entered one of our surfaces.
    /// UI scale of the surface `kind` on output `out` (pointer coordinates
    /// arrive in pixels; layout works unscaled).
    fn ptr_scale(&self, out: usize, kind: Kind) -> f64 {
        if kind == Kind::Wall {
            return 1.0;
        }
        self.outs.get(out).map_or(1.0, |o| o.ui_scale() as f64)
    }

    /// A surface position as the widget there has it: its surface starts left
    /// of and above it, by the shadow's room.
    fn on_widget(&self, out: usize, kind: Kind, x: f64, y: f64) -> (f64, f64) {
        let drop = self.outs.get(out).filter(|_| matches!(kind, Kind::W(_))).map(|o| o.drop(kind));
        let (dx, dy) = drop.and_then(|d| Some(d.room.inset(d.applied?))).unwrap_or_default();
        (x - dx as f64, y - dy as f64)
    }

    pub fn on_enter(&mut self, id: u32, x: f64, y: f64) {
        let (out, kind) = unsid(id);
        let s = self.ptr_scale(out, kind);
        let (x, y) = self.on_widget(out, kind, x / s, y / s);
        self.pointer = Some(Ptr { out, kind, x, y });
        self.hover[kind.code()] = true;
        if kind == Kind::Launcher {
            self.l_ptr = self.over_launcher();
        }
        if kind == Kind::Dock {
            self.dirty_dock();
        }
        if kind == Kind::Xlip {
            self.xlip_refresh();
        }
        self.update_open();
    }

    /// The keyboard is on the surface `id` of ours.
    pub fn keyboard_entered(&mut self, id: Option<u32>) {
        self.keys_on = id;
        self.sys_gives_keys = false;
        if self.xlip_has_keys() {
            self.xlip_refresh();
        }
    }

    pub fn keyboard_left(&mut self) {
        self.keyboard.leave();
        self.xlip_left();
        self.xsboard_left();
        let from = self.keys_on.take().map(|id| unsid(id).1);
        if from == Some(Kind::Sys) && !std::mem::take(&mut self.sys_gives_keys) {
            self.sys_keys_left();
        }
    }

    /// Pointer left one of our surfaces.
    pub fn on_leave(&mut self, id: Option<u32>) {
        let kind = id.map(|i| unsid(i).1);
        if kind.is_none_or(|k| k == Kind::Dock) {
            self.dirty_dock();
        }
        match kind {
            Some(k) => self.hover[k.code()] = false,
            None => self.hover = [false; KINDS],
        }
        // Enter for the new surface may already have arrived; only clear the
        // pointer if it still refers to the surface being left.
        if self.pointer.is_some_and(|p| kind.is_none_or(|k| p.kind == k)) {
            self.pointer = None;
        }
        let picking = self.drag.is_some_and(|d| matches!(d.target, Target::PickWheel | Target::PickValue | Target::PickAlpha));
        if kind == Some(Kind::Menu) && self.w_drag.is_none() && !picking && self.menu_up() {
            self.close_menu(); // moved off the menu
        }
        self.scroll_acc = 0.0;
        self.ws_hover = None;
        self.set_drop_hover_target(None);
        // (What takes no keys only says something, on a widget's click too.)
        if kind.is_none_or(|k| k == Kind::Sys) || !self.password_wants_keys() {
            self.password_left(false);
        }
        self.update_open();
    }

    pub(super) fn set_drop_hover_target(&mut self, t: Option<Target>) {
        if self.drop_hover_target != t {
            self.drop_hover_target = t;
            self.power_sure = None;
            self.eq.pointed_at(t);
            self.dirty_drop(Kind::Np);
            self.dirty_drop(Kind::Cal);
            self.dirty_drop(Kind::Sys);
            self.dirty_dock();
            self.dirty_previews();
            self.dirty_settings();
            self.dirty_notes();
            self.glance();
            self.skim_left();
            self.dirty_xlip();
            self.dirty_xsboard();
            if self.launcher.open {
                self.dirty_launcher();
            }
            if let Some(m) = self.menu {
                self.outs[m.out].drop_mut(Kind::Menu).surf.change = Change::Full;
            }
        }
    }

    /// Show the calendar `delta` months away (‹ / › / scroll).
    pub(super) fn cal_shift(&mut self, delta: i32) {
        self.cal_offset += delta;
        self.dirty_drop(Kind::Cal);
    }

    /// Button pressed. Bar: workspace dots focus on left press; level
    /// sliders start a press that becomes a drag or a click on release.
    /// Now-playing: seek on press (and drag), transport on left press.
    /// Calendar: ‹ / › change month. Each only while its surface is fully
    /// open (Notch.qml `barFullyOpen`).
    pub fn on_press(&mut self, left: bool) {
        let Some(p) = self.pointer else { return };
        let open = match p.kind {
            Kind::Bar => self.ptr_reveal(),
            Kind::Np => self.np_ext.value(),
            Kind::Cal => self.cal_ext.value(),
            Kind::Launcher => self.l_ext.value(),
            Kind::Sys => self.sys_ext.value(),
            Kind::W(_) | Kind::Menu | Kind::Notifs | Kind::Wall | Kind::Carousel | Kind::Dock | Kind::Settings | Kind::Titles | Kind::Titlebars | Kind::Xlip | Kind::Xsboard | Kind::Previews => 1.0,
        } >= 0.99;
        // Before the bar has slid open too: its dot is what was aimed at.
        if left && p.kind == Kind::Bar && self.hit_at().is_some_and(|h| h.target == Target::Recording) {
            self.record();
            return;
        }
        if !open {
            return;
        }
        // The widget menu: a choice, or any click elsewhere dismisses it.
        if p.kind == Kind::Menu {
            match self.hit_at() {
                Some(Hit { target: Target::MenuRow(i), .. }) => self.menu_choose(i),
                Some(Hit { target: t @ (Target::PickWheel | Target::PickValue | Target::PickAlpha), track, .. }) => {
                    self.drag = Some(Drag { target: t, track, press_x: p.x, dragged: true, left });
                    self.pick(t, track, p.x, p.y);
                }
                Some(Hit { target: Target::PickWall(k), .. }) => self.pick_wall_accent(p.out, k as usize),
                Some(Hit { target: t @ (Target::PickSwatch(_) | Target::PickRole(_)), track, .. }) => {
                    self.pick(t, track, p.x, p.y);
                    picker::save_theme();
                }
                _ => {}
            }
            return;
        }
        self.close_menu();
        if p.kind == Kind::Carousel {
            if let Some(t) = self.hit_at().map(|h| h.target) {
                self.carousel_press(t);
            }
            return;
        }
        if p.kind == Kind::Xlip {
            if let Some(h) = self.hit_at().filter(|_| left) {
                self.xlip_press(h, p.x, p.y);
            }
            return;
        }
        if p.kind == Kind::Xsboard {
            if let Some(h) = self.hit_at().filter(|_| left) {
                self.xsboard_press(h, p.x);
            }
            return;
        }
        if p.kind == Kind::Settings {
            if let Some(h) = self.hit_at() {
                self.settings_pointer_press(h, p.x, p.y, left);
            }
            return;
        }
        if p.kind == Kind::Previews {
            if let Some(h) = self.hit_at().filter(|_| left) {
                self.preview_press(h.target);
            }
            return;
        }
        if p.kind == Kind::Dock {
            match self.hit_at().map(|h| h.target) {
                Some(Target::DockItem(k)) => self.dock_press(p.out, k as usize, left),
                // Right-click on the dock's background: its settings.
                _ if !left => self.open_dock_menu_at(p.out, None, p.x, p.y),
                _ => {}
            }
            return;
        }
        // A notification card: it and everything below it roll away.
        if p.kind == Kind::Notifs {
            match self.hit_at().map(|h| h.target) {
                Some(Target::NotifAction(k, b)) => self.note_action(p.out, k as usize, b as usize),
                Some(Target::Notif(k)) => self.pop_note(p.out, k as usize),
                _ => {}
            }
            return;
        }
        // Right-click on the bar (not on its levels): the bar's menu.
        if !left && p.kind == Kind::Bar && !self.hit_at().is_some_and(|h| matches!(h.target, Target::Volume | Target::Brightness | Target::Tray(_))) {
            self.open_bar_menu(p.out, p.x, p.y);
            return;
        }
        let control = self.hit_at().is_some_and(|h| widget::is_control(h.target));
        if p.kind.is_widget() && !control {
            if !left {
                self.open_menu(p.kind, p.out, p.x, p.y);
            } else if self.widgets.get(p.kind, &self.outs[p.out].name).is_some_and(|w| !w.locked) {
                self.start_drag(p.kind, p.out, p.x, p.y);
            }
            return;
        }
        // Clicking a panel's background detaches it onto the desktop.
        if left && matches!(p.kind, Kind::Np | Kind::Cal) && !control {
            self.detach(p.kind, p.out);
            return;
        }
        if let Some(Hit { target: Target::SysSection(w), area, .. }) = self.hit_at().filter(|_| left && p.kind == Kind::Sys) {
            self.detach_section(w, p.out, area);
            return;
        }
        let Some(hit) = self.hit_at() else { return };
        let player = self.model.np.player.clone();
        match hit.target {
            Target::Workspace(id) if left => {
                if let Some(b) = self.backend.as_ref() {
                    b.focus_workspace(id);
                }
            }
            t @ (Target::Volume | Target::Brightness) => {
                self.drag = Some(Drag { target: t, track: hit.track, press_x: along(hit.track, p.x, p.y), dragged: false, left });
            }
            Target::Seek if left => {
                self.drag = Some(Drag { target: Target::Seek, track: hit.track, press_x: p.x, dragged: true, left });
                self.seek_to(slider_frac(hit.track, p.x));
            }
            Target::Prev if left => self.mpris.iter().for_each(|m| m.previous(&player)),
            Target::Next if left => self.mpris.iter().for_each(|m| m.next(&player)),
            Target::PlayPause if left => self.mpris.iter().for_each(|m| m.play_pause(&player)),
            Target::LauncherRow(i) if left => self.launcher_activate(i as usize),
            Target::LauncherRow(i) => self.ask_launcher_menu(p.out, i as usize, (p.x, p.y)),
            Target::SysPower(i) if left && p.kind == Kind::Launcher => self.power_press(i, Kind::Launcher),
            Target::Clock if left && p.kind == Kind::Bar => self.detach_clock(p.out),
            Target::Open(part) if left => self.popup_press(part),
            Target::NewWindows if left => {
                let output = self.outs[p.out].name.clone();
                self.toggle_new_windows(&output);
            }
            Target::Launcher if left => self.launcher_from(p.out),
            Target::Pulse if left => self.heart_press(),
            Target::CalPrev if left => self.cal_shift(-1),
            Target::CalNext if left => self.cal_shift(1),
            Target::Tray(i) if matches!(p.kind, Kind::Sys | Kind::Bar) => self.tray_press(i, left, p.out, p.kind, p.x, p.y),
            t if left && matches!(p.kind, Kind::Sys | Kind::W(_)) => self.sys_press(t, hit.track, p.x),
            Target::Eq(crate::model::EqAct::Graph) if p.kind == Kind::Sys => self.eq_flatten(hit.track),
            _ => {}
        }
    }

    /// Pointer moved: drag the active slider (left button, past threshold),
    /// and track hover inside the panel.
    pub fn on_motion(&mut self, x: f64, y: f64) {
        if self.settings_drag.is_some() {
            return self.settings_drag_motion(x, y);
        }
        let s = self.pointer.map_or(1.0, |p| self.ptr_scale(p.out, p.kind));
        let (mut x, mut y) = (x / s, y / s);
        if let Some(p) = self.pointer {
            (x, y) = self.on_widget(p.out, p.kind, x, y);
        }
        if let Some(p) = self.pointer.as_mut() {
            p.x = x;
            p.y = y;
        }
        if self.xlip_motion(x, y) || self.xsboard_motion(x) {
            return;
        }
        if let Some(d) = self.w_drag {
            self.drag_widget(d, x, y);
            return;
        }
        if self.dock_drag.is_some() {
            return self.dock_drag_motion();
        }
        let target = self.hit_at().map(|h| h.target);
        let on_panel = self.pointer.is_some_and(|p| {
            matches!(p.kind, Kind::Np | Kind::Cal | Kind::Sys | Kind::W(_) | Kind::Menu | Kind::Dock | Kind::Settings | Kind::Notifs | Kind::Xlip | Kind::Xsboard | Kind::Previews)
        });
        // (Of the launcher only its power icons light up: a row is selected.)
        let on_launcher = self.pointer.is_some_and(|p| p.kind == Kind::Launcher);
        self.set_drop_hover_target(target.filter(|t| on_panel || on_launcher && matches!(t, Target::SysPower(_))));
        // Moving over a launcher row selects it: the launcher growing under a
        // pointer that rests does not.
        let moved = on_launcher && self.launcher_ptr_moved();
        if let Some(Target::LauncherRow(i)) = target.filter(|_| moved) {
            if self.launcher.sel != i as usize {
                self.launcher.hover(i as usize);
                self.dirty_launcher();
            }
        }
        // Workspace hover tint in the bar (only while it is open).
        self.ws_hover = match target {
            Some(Target::Workspace(id)) if !on_panel && self.ptr_reveal() >= 0.99 => Some(id),
            _ => None,
        };
        self.update_open();
        self.eq_over();

        let Some(mut d) = self.drag else { return };
        if !d.left {
            return;
        }
        if d.target == Target::Seek {
            self.seek_to(slider_frac(d.track, x));
            return;
        }
        if matches!(d.target, Target::PickWheel | Target::PickValue | Target::PickAlpha) {
            self.pick(d.target, d.track, x, y);
            return;
        }
        if let Target::Eq(act) = d.target {
            return self.eq_drag(act, d.track, (x, y));
        }
        if d.target == Target::SysNightSlider {
            self.set_night_temp(crate::bar::syspanel::slider_temp(d.track, x));
            return;
        }
        if !d.dragged && (along(d.track, x, y) - d.press_x).abs() < DRAG_THRESHOLD {
            return;
        }
        d.dragged = true;
        self.drag = Some(d);
        let level = if d.target == Target::SysVolume { Target::Volume } else { d.target };
        self.set_level(level, level_at(d.track, x, y));
    }

    /// Button released: a press that never became a drag is a click —
    /// volume toggles mute, brightness toggles the night light (any button).
    pub fn on_release(&mut self) {
        if self.xlip_release() || self.xsboard_release() {
            return;
        }
        if self.w_drag.is_some() {
            self.end_drag();
            return;
        }
        if self.dock_drag.is_some() {
            return self.dock_release();
        }
        if self.settings_drag.is_some() {
            return self.settings_drag_release();
        }
        if let Some(p) = self.pointer.filter(|p| p.kind.is_widget()) {
            self.release_focus(p.kind, p.out);
        }
        let Some(d) = self.drag.take() else { return };
        if matches!(d.target, Target::PickWheel | Target::PickValue | Target::PickAlpha) {
            picker::save_theme(); // the theme, once you let go
            return;
        }
        if matches!(d.target, Target::Eq(_)) {
            return self.eq.let_go();
        }
        if d.dragged {
            return;
        }
        match d.target {
            Target::Volume => self.toggle_mute(),
            Target::Brightness => self.toggle_night(),
            _ => {}
        }
    }

    /// Scrolled to the side (`value` > 0 = right), which means something only
    /// on what is wider than it is shown.
    pub fn on_scroll_sideways(&mut self, value: f64) {
        if self.pointer.is_some_and(|p| p.kind == Kind::Xlip) {
            self.xlip_scroll(value, true);
        }
    }

    /// Vertical scroll (`value` > 0 = down): nudge the level under the
    /// pointer by 5% per step. Touchpad deltas accumulate into steps.
    /// Over the open calendar, scrolling flips months instead.
    pub fn on_scroll(&mut self, value: f64) {
        if let Some(Target::DockItem(k)) = self.hit_at().map(|h| h.target).filter(|_| self.pointer.is_some_and(|p| p.kind == Kind::Dock)) {
            self.scroll_acc += value;
            let steps = (self.scroll_acc / SCROLL_STEP).trunc();
            if steps != 0.0 {
                self.scroll_acc -= steps * SCROLL_STEP;
                self.dock_scroll(k as usize, steps as i32);
            }
            return;
        }
        if self.pointer.is_some_and(|p| p.kind == Kind::Carousel) {
            self.scroll_acc += value;
            let steps = (self.scroll_acc / SCROLL_STEP).trunc();
            if steps != 0.0 {
                self.scroll_acc -= steps * SCROLL_STEP;
                self.carousel_wheel(steps as i32);
            }
            return;
        }
        if self.pointer.is_some_and(|p| p.kind == Kind::Xlip) {
            return self.xlip_scroll(value, false);
        }
        if self.pointer.is_some_and(|p| p.kind == Kind::Xsboard) {
            self.scroll_acc += value;
            let steps = (self.scroll_acc / SCROLL_STEP).trunc();
            self.scroll_acc -= steps * SCROLL_STEP;
            if steps != 0.0 {
                self.xsboard_wheel(steps as i32);
            }
            return;
        }
        // Over the settings panel: scroll the page's rows.
        if self.pointer.is_some_and(|p| p.kind == Kind::Settings) {
            self.scroll_acc += value;
            let steps = (self.scroll_acc / SCROLL_STEP).trunc();
            if steps != 0.0 {
                self.scroll_acc -= steps * SCROLL_STEP;
                self.settings_scroll_by(steps as i32);
            }
            return;
        }
        // Over a tray icon: the app's own scroll action (e.g. its volume).
        if let Some(Target::Tray(i)) = self.hit_at().map(|h| h.target).filter(|_| self.pointer.is_some_and(|p| matches!(p.kind, Kind::Sys | Kind::Bar))) {
            self.scroll_acc += value;
            let steps = (self.scroll_acc / SCROLL_STEP).trunc();
            if steps != 0.0 {
                self.scroll_acc -= steps * SCROLL_STEP;
                self.tray_scroll(i, -(steps as i32) * 120);
            }
            return;
        }
        if self.pointer.is_some_and(|p| p.kind == Kind::Launcher) {
            self.scroll_acc += value;
            let steps = (self.scroll_acc / SCROLL_STEP).trunc();
            if steps != 0.0 {
                self.scroll_acc -= steps * SCROLL_STEP;
                self.launcher.scroll_by(steps as isize);
                self.dirty_launcher();
            }
            return;
        }
        // A band of the equalizer: how wide it is.
        if self.eq.editing() && self.pointer.is_some_and(|p| p.kind == Kind::Sys) && matches!(self.hit_at().map(|h| h.target), Some(Target::Eq(_))) {
            self.scroll_acc += value;
            let steps = (self.scroll_acc / SCROLL_STEP).trunc();
            self.scroll_acc -= steps * SCROLL_STEP;
            return self.eq_wheel(steps as i32);
        }
        let on_cal = self.pointer.is_some_and(|p| {
            (p.kind == Kind::Cal && self.cal_ext.value() >= 0.99) || p.kind == Kind::W(W::Cal)
        });
        if on_cal {
            self.scroll_acc += value;
            let steps = (self.scroll_acc / SCROLL_STEP).trunc();
            if steps != 0.0 {
                self.scroll_acc -= steps * SCROLL_STEP;
                self.cal_shift(steps as i32);
            }
            return;
        }
        let Some((p, hit)) = self.pointer.zip(self.hit_at()) else { return };
        let level = match (p.kind, hit.target) {
            (Kind::Bar, Target::Volume | Target::Open(Part::Sound)) => Target::Volume,
            (Kind::Bar, Target::Brightness) => Target::Brightness,
            (Kind::Sys, Target::SysVolume | Target::SysMute) => Target::Volume,
            _ => return,
        };
        if p.kind == Kind::Bar && self.ptr_reveal() < 0.99 {
            return;
        }
        self.scroll_acc += value;
        let steps = (self.scroll_acc / SCROLL_STEP).trunc();
        if steps == 0.0 {
            return;
        }
        self.scroll_acc -= steps * SCROLL_STEP;
        let cur = if level == Target::Volume { self.model.vol.min(1.0) } else { self.model.bright };
        self.set_level(level, (cur - steps as f32 * 0.05).clamp(0.0, 1.0));
    }
}

/// How far the clock pill has slid up at `tuck` (0..1): past its own height,
/// so that its shadow is gone too.
pub(super) fn pill_rise(tuck: f32) -> f32 {
    tuck * crate::ui::render::deco::tucked_away(N::BUMP_H, N::shadows()) as f32
}

/// The closed bar's clock pill shows y ∈ [0, BUMP_H − its rise); only its
/// tip — the last 30% — opens the bar (and not while it's mostly tucked).
fn tip_opens(y: f64, tuck: f32) -> bool {
    let shown = N::BUMP_H as f64 - pill_rise(tuck) as f64;
    shown > N::BUMP_H as f64 * 0.5 && y >= shown * 0.7
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn a_pass_with_the_same_windows_looks_no_app_up_again() {
        use crate::launcher::{desktop::App, MATCHED};
        use crate::services::compositor::Window;
        let mut app = two_monitors(STYLE_FULL, 0);
        app.dock.enabled = true;
        app.dock_apps = vec![App { id: "foot.desktop".into(), ..Default::default() }];
        // Old enough that a window of no known app would have it scan again.
        app.dock_scan = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(60));
        app.model.comp.windows.push(Window { app_id: "foot".into(), floating: true, ..Default::default() });
        app.step_dock(0.0);
        let looked = MATCHED.get();
        for x in 0..3 {
            // As a drag does: only where the window is changes.
            app.model.comp.windows[0].rect = Some([x, 0, 400, 300]);
            app.step_dock(0.0);
        }
        assert_eq!(MATCHED.get(), looked);
    }

    #[test]
    pub(super) fn slider_frac_maps_and_clamps() {
        let t = Rect::new(100, 0, 56, 6);
        assert_eq!(slider_frac(t, 100.0), 0.0);
        assert_eq!(slider_frac(t, 128.0), 0.5);
        assert_eq!(slider_frac(t, 90.0), 0.0, "left of track clamps to 0");
        assert_eq!(slider_frac(t, 400.0), 1.0, "right of track clamps to 1");
    }

    /// A level on a bar at the side fills from below.
    #[test]
    fn a_level_that_stands_is_set_by_how_high_the_pointer_is() {
        let t = Rect::new(15, 100, 6, 56);
        assert_eq!([156.0, 128.0, 100.0, 90.0].map(|y| level_at(t, 0.0, y)), [0.0, 0.5, 1.0, 1.0]);
        let mut app = AppState { runner: None, ..Default::default() };
        app.reveal.set(1.0);
        app.drag = Some(Drag { target: Target::Volume, track: t, press_x: 150.0, dragged: false, left: true });
        app.on_motion(40.0, 150.0);
        assert!(!app.drag.unwrap().dragged, "to the side is no way along it");
        app.on_motion(18.0, 114.0);
        assert!(app.drag.unwrap().dragged);
    }

    #[test]
    pub(super) fn click_toggles_mute_drag_sets_volume() {
        let mut app = AppState { runner: None, ..Default::default() };
        app.reveal.set(1.0);
        let track = Rect::new(100, 19, 56, 6);
        // Click (no movement) -> mute toggles.
        app.drag = Some(Drag { target: Target::Volume, track, press_x: 120.0, dragged: false, left: true });
        app.on_release();
        assert!(app.model.muted);
        // Small jitter below the threshold is still a click.
        app.drag = Some(Drag { target: Target::Volume, track, press_x: 120.0, dragged: false, left: true });
        app.on_motion(122.0, 20.0);
        app.on_release();
        assert!(!app.model.muted, "second click unmutes");
    }

    #[test]
    pub(super) fn panel_grace_and_bar_hold() {
        let mut app = AppState { runner: None, ..Default::default() };
        app.model.np.player = "xiq-test-no-such-player".into();
        // Hovering the panel opens it and holds the bar open.
        app.on_enter(sid(0, Kind::Np), 30.0, 30.0);
        assert_eq!(app.np_ext.target(), 1.0);
        assert_eq!(app.reveal.target(), 1.0);
        // Leaving: the grace timer keeps it open.
        app.on_leave(Some(sid(0, Kind::Np)));
        assert_eq!(app.np_ext.target(), 1.0, "800 ms grace");
        // Grace + latch expired: the panel rolls up first...
        app.np_hold_until = Some(Instant::now() - Duration::from_millis(1));
        app.latch_until = Some(Instant::now() - Duration::from_millis(1));
        app.np_ext = crate::ui::anim::Tween::new(1.0, 0.32);
        app.update_open();
        assert_eq!(app.np_ext.target(), 0.0);
        assert_eq!(app.reveal.target(), 1.0, "bar waits for the panel to retract");
        // ...and only once it is fully up does the bar collapse.
        for _ in 0..20 {
            app.np_ext.step(0.05);
        }
        app.update_open();
        assert_eq!(app.reveal.target(), 0.0);
    }

    #[test]
    fn only_the_clock_tip_opens_the_closed_bar() {
        let h = N::BUMP_H as f64;
        assert!(!tip_opens(5.0, 0.0), "the pill's top just shows it");
        assert!(tip_opens(h - 2.0, 0.0), "its tip opens the bar");
        assert!(!tip_opens(2.0, 1.0), "tucked away: the edge strip only peeks it out");
    }

    #[test]
    fn bar_opens_only_on_the_hovered_output() {
        let mut app = AppState { runner: None, ..Default::default() };
        let tip = N::BUMP_H as f64 - 2.0; // the clock pill's tip opens the bar
        app.on_enter(sid(1, Kind::Bar), 10.0, tip);
        assert_eq!(app.active_out, 1);
        assert_eq!(app.reveal.target(), 1.0);
        for _ in 0..40 {
            app.step(1.0 / 60.0);
        }
        assert!(app.reveal_of(1) > 0.99 && app.reveal_of(0) == 0.0, "other output stays closed");
        // Moving to output 0's bar: it opens there, output 1 collapses.
        app.on_leave(Some(sid(1, Kind::Bar)));
        app.on_enter(sid(0, Kind::Bar), 10.0, tip);
        assert_eq!(app.active_out, 0);
        assert_eq!(app.reveal.target(), 1.0);
        for _ in 0..60 {
            app.step(1.0 / 60.0);
        }
        assert!(app.reveal_of(0) > 0.99 && app.reveal_of(1) < 0.01);
        assert!(app.fading.is_none(), "collapsed bar is let go");
    }

    /// An app with monitors "A" (a classic bar of `style`, behaving as
    /// `mode`: always / autohide / dodge) and "B" (the notch), on inert
    /// output objects (a socket pair, no server).
    pub(in crate::app) fn two_monitors(style: u8, mode: u8) -> AppState {
        let mut app = AppState { runner: None, ..Default::default() };
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        for name in ["A", "B"] {
            let wl = <WlOutput as wayland_client::Proxy>::inert(backend.downgrade());
            let mut o = Out::new(wl);
            o.name = name.into();
            o.screen_w = 1920;
            app.outs.push(o);
        }
        // (Straight into the map: `edit` would save to the real bar.json.)
        app.bar_prefs.monitors.insert("A".into(), super::super::scale::BarMon { style, clock_mode: mode, ..Default::default() });
        app.bar_prefs.fallback.style = STYLE_NOTCH;
        app
    }

    #[test]
    fn classic_bar_autohides_but_not_with_a_panel_open() {
        let mut app = two_monitors(STYLE_FLOAT, 1);
        assert!(app.clock_tucked(0), "autohide: away");
        app.sys_ext.to(1.0);
        assert!(!app.clock_tucked(0), "its system panel is open: it stays");
        let app = two_monitors(STYLE_FULL, 0);
        assert!(!app.clock_tucked(0), "always visible");
    }

    #[test]
    fn a_dodging_bar_makes_way_only_for_a_float_that_reaches_it() {
        use crate::services::compositor::{Window, Workspace};
        for style in [STYLE_NOTCH, STYLE_FLOAT] {
            let mut app = two_monitors(style, 2);
            app.model.comp.workspaces.push(Workspace { id: 1, idx: 1, name: String::new(), output: "A".into(), active: true, urgent: false });
            let float = Window { ws_id: Some(1), floating: true, rect: Some([760, 400, 400, 300]), ..Default::default() };
            app.model.comp.windows.push(float);
            assert!(!app.clock_tucked(0), "clear of it: {style}");
            app.model.comp.windows[0].rect = Some([760, 10, 400, 300]);
            assert!(app.clock_tucked(0), "under it: {style}");
        }
    }

    /// A float shaken by a pixel at the edge of what made way for it leaves
    /// it away: it comes back once the float is some way clear.
    #[test]
    fn a_float_shaking_at_the_edge_does_not_slide_bar_or_dock_to_and_fro() {
        use crate::services::compositor::{Window, Workspace};
        for style in [STYLE_NOTCH, STYLE_FLOAT] {
            let mut app = two_monitors(style, 2);
            app.model.comp.workspaces.push(Workspace { id: 1, idx: 1, name: String::new(), output: "A".into(), active: true, urgent: false });
            app.model.comp.windows.push(Window { ws_id: Some(1), floating: true, ..Default::default() });
            let at = |app: &mut AppState, y: u32| {
                app.model.comp.windows[0].rect = Some([760, y as i32, 400, 300]);
                app.step_tuck(0.0);
                app.outs[0].tuck.as_ref().map(|t| t.target())
            };
            assert_eq!(at(&mut app, N::BAR_H), Some(0.0), "ending where it begins is clear: {style}");
            for y in [N::BAR_H - 1, N::BAR_H, N::BAR_H - 1, N::BAR_H + 1] {
                assert_eq!(at(&mut app, y), Some(1.0), "{y}: {style}");
            }
            assert_eq!(at(&mut app, N::BAR_H + 20), Some(0.0), "well clear: {style}");
        }
        let mut app = two_monitors(STYLE_FULL, 0);
        (app.outs[0].geom_w, app.outs[0].geom_h) = (1920, 1080);
        app.dock.enabled = true;
        app.dock.mode = crate::app::dock::Mode::Dodge;
        app.dock.look = crate::app::dock::DockLook::Droplet;
        app.model.comp.workspaces.push(Workspace { id: 1, idx: 1, name: String::new(), output: "A".into(), active: true, urgent: false });
        app.model.comp.windows.push(Window { ws_id: Some(1), app_id: "foot".into(), floating: true, ..Default::default() });
        let at = |app: &mut AppState, bottom: i32| {
            app.model.comp.windows[0].rect = Some([760, bottom - 300, 400, 300]);
            app.step_dock(0.0);
            app.outs[0].dock.ext.as_ref().map(|t| t.target())
        };
        let top = 1080 - app.dock_plan(0, 1).deep() as i32;
        assert_eq!(at(&mut app, top), Some(1.0), "ending where it begins is clear");
        for bottom in [top + 1, top, top + 1, top - 1] {
            assert_eq!(at(&mut app, bottom), Some(0.0), "{bottom}");
        }
        assert_eq!(at(&mut app, top - 20), Some(1.0), "well clear");
        // The launcher takes the dock's edge for a while: a float near it,
        // which never reached it, does not keep it away afterwards.
        assert_eq!(at(&mut app, top - 4), Some(1.0));
        app.panels.spots[crate::app::stand::Which::Launcher as usize] = crate::app::stand::Place::Bottom.into();
        (app.l_out, app.launcher.open) = (Some(0), true);
        assert_eq!(at(&mut app, top - 4), Some(0.0), "the launcher's");
        app.launcher.open = false;
        assert_eq!(at(&mut app, top - 4), Some(1.0), "back");
    }

    #[test]
    fn a_pill_on_its_way_out_keeps_the_loop_stepping() {
        let mut app = two_monitors(STYLE_FLOAT, 0);
        app.step_tuck(0.0);
        assert!(!app.any_active(), "showing: nothing to do");
        // Autohide from now on, as a window covering it would with dodge:
        // the wake-up that notices comes with no time passed.
        app.bar_prefs.fallback.clock_mode = 1;
        app.step_tuck(0.0);
        assert!(app.any_active(), "under way");
        for _ in 0..100 {
            app.step_tuck(0.016);
        }
        assert_eq!(app.tuck_of(1), 1.0);
        assert!(!app.any_active(), "away: idle again");
        app.outs[1].tuck_hold = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        assert!(app.any_active(), "peeking after the pointer left: the hold has to end");
        app.outs[1].tuck_hold = Some(std::time::Instant::now());
        app.step_tuck(0.0);
        assert!(app.outs[1].tuck_hold.is_none(), "run out");
    }

    /// A pointer resting on the bar holds the pill out without one redraw,
    /// and the hold after it counts from when it leaves.
    #[test]
    fn a_resting_pointer_costs_nothing_and_the_hold_starts_as_it_leaves() {
        let mut app = two_monitors(STYLE_FLOAT, 0);
        app.bar_prefs.fallback.clock_mode = 1;
        app.step_tuck(0.0);
        for _ in 0..100 {
            app.step_tuck(0.016);
        }
        assert_eq!(app.tuck_of(1), 1.0, "autohide: away");
        app.pointer = Some(Ptr { out: 1, kind: Kind::Bar, x: 960.0, y: 1.0 });
        app.step_tuck(0.0);
        for _ in 0..100 {
            app.step_tuck(0.016);
        }
        assert_eq!(app.tuck_of(1), 0.0, "peeked out");
        assert!(!app.step_tuck(0.016), "settled: nothing to redraw");
        assert!(!app.any_active(), "settled: nothing to wake for");
        // It rests far longer than the hold, asleep, and then leaves.
        std::thread::sleep(std::time::Duration::from_millis(700));
        app.pointer = None;
        app.step_tuck(0.0);
        app.step_tuck(0.016);
        assert_eq!(app.tuck_of(1), 0.0, "still held out");
        assert!(app.any_active(), "the hold has to end");
    }

    /// Once a resting pointer is on a floating bar that tucks (the strip at
    /// the screen edge, its gap, itself), the bar it brings out keeps it: one
    /// left behind would tuck it again, and so on without end.
    #[test]
    fn a_pointer_resting_by_a_floating_bar_is_never_left_behind() {
        let w = 1920;
        let mut app = two_monitors(STYLE_FLOAT, 1);
        let away = crate::ui::render::deco::tucked_away(N::BAR_H, N::shadows());
        let holds = |app: &AppState, x: i32, y: i32| {
            let shift = (app.tuck_of(0) * away as f32).round() as u32;
            let (bar, _) = crate::bar::full::frame(STYLE_FLOAT, w, Default::default());
            let holds = super::super::fullbar::classic_input(&[bar], w, shift, true);
            holds.iter().any(|[rx, ry, rw, rh]| x >= *rx && x < rx + rw && y >= *ry && y < ry + rh)
        };
        for x in [0, 2, 40, 960, 1917, 1919] {
            for y in 0..N::BAR_H as i32 + 4 {
                (app.pointer, app.outs[0].tuck, app.outs[0].tuck_hold, app.outs[0].peeked) = (None, None, None, false);
                app.step_tuck(0.0);
                assert_eq!(app.tuck_of(0), 1.0, "autohide: away");
                if !holds(&app, x, y) {
                    continue; // below the strip: the pointer never gets there
                }
                app.pointer = Some(Ptr { out: 0, kind: Kind::Bar, x: x.into(), y: y.into() });
                for _ in 0..100 {
                    app.step_tuck(0.016);
                    assert!(holds(&app, x, y), "dropped at {x},{y}, tuck {}", app.tuck_of(0));
                }
                assert_eq!(app.tuck_of(0), 0.0, "out");
                assert!(!app.step_tuck(0.016), "settled at {x},{y}");
            }
        }
    }

    /// Between the pieces of a bar in pieces one can click on what is under it.
    #[test]
    fn a_bar_in_pieces_takes_the_pointer_on_them_alone() {
        use super::super::fullbar::classic_input;
        let pieces = [Rect::new(6, 6, 300, 38), Rect::new(800, 6, 200, 38)];
        assert_eq!(classic_input(&pieces, 1920, 0, false), [[6, 6, 300, 38], [800, 6, 200, 38]]);
        assert_eq!(classic_input(&pieces, 1920, 10, false), [[6, 0, 300, 34], [800, 0, 200, 34]]);
        assert_eq!(classic_input(&pieces, 1920, 60, false), [[0, 0, 1920, 4]], "away: the strip that calls it out");
        assert_eq!(classic_input(&pieces, 1920, 0, true), [[0, 0, 1920, 44]]);
    }

    /// The same for the notch's clock pill: the strip is its bump's, which
    /// comes out over it.
    #[test]
    fn a_pill_coming_out_keeps_the_strip_that_called_it() {
        let (w, bar_w, bump_w) = (1920, 900, 220);
        let at = |shift| super::super::render::notch_input(w, bar_w, N::BAR_H, bump_w, shift);
        let most = N::BAR_H + pill_rise(1.0) as u32;
        let [_, [sx, sy, sw, sh]] = at(most);
        assert_eq!((sy, sh), (0, 4), "tucked away: the strip");
        for shift in 0..=most {
            for (x, y) in [(sx, sy), (sx + sw - 1, sy), (sx, sy + sh - 1), (sx + sw - 1, sy + sh - 1)] {
                let held = at(shift).iter().any(|&[rx, ry, rw, rh]| x >= rx && x < rx + rw && y >= ry && y < ry + rh);
                assert!(held, "dropped at {x},{y}, slid up {shift}");
            }
        }
    }

    #[test]
    fn an_always_visible_bar_is_idle_once_the_pointer_has_left() {
        let mut app = two_monitors(STYLE_FLOAT, 0);
        app.step_tuck(0.0);
        app.pointer = Some(Ptr { out: 0, kind: Kind::Bar, x: 960.0, y: 1.0 });
        app.step_tuck(0.016);
        app.pointer = None;
        assert!(!app.step_tuck(0.016), "nothing to redraw");
        assert!(!app.any_active(), "nothing to wait for");
    }

    #[test]
    fn classic_bar_is_open_and_its_dot_opens_the_system_popup() {
        let mut app = two_monitors(STYLE_FULL, 0);
        assert_eq!(app.reveal_of(0), 1.0, "a classic bar is always there");
        assert_eq!(app.reveal_of(1), 0.0, "the notch on the other monitor stays closed");
        let dot = Rect::new(1800, 0, 20, N::BAR_H);
        app.outs[0].hits = vec![Hit { area: dot, track: dot, target: Target::Open(Part::System) }];
        app.on_enter(sid(0, Kind::Bar), 1805.0, 20.0);
        assert_eq!(app.sys_ext.target(), 1.0, "hovering its dot opens the system panel");
    }

    #[test]
    pub(super) fn crossing_bar_to_panel_keeps_bar_open() {
        let mut app = AppState { runner: None, ..Default::default() };
        app.on_enter(sid(0, Kind::Bar), 10.0, N::BUMP_H as f64 - 2.0);
        app.on_leave(Some(sid(0, Kind::Bar)));
        assert_eq!(app.reveal.target(), 1.0, "latch holds the bar during the gap");
        app.on_enter(sid(0, Kind::Np), 10.0, 10.0);
        assert_eq!(app.reveal.target(), 1.0);
    }

    #[test]
    pub(super) fn calendar_opens_holds_and_hands_off() {
        let mut app = AppState { runner: None, ..Default::default() };
        // Hovering the calendar panel opens it and holds the bar open.
        app.on_enter(sid(0, Kind::Cal), 40.0, 40.0);
        assert_eq!(app.cal_ext.target(), 1.0);
        assert_eq!(app.reveal.target(), 1.0);
        // Leave: 800 ms grace keeps it open...
        app.on_leave(Some(sid(0, Kind::Cal)));
        assert_eq!(app.cal_ext.target(), 1.0, "grace");
        // ...unless the other droplet's trigger is hovered: only one lingers.
        app.model.np.player = "xiq-test-no-such-player".into();
        app.on_enter(sid(0, Kind::Np), 10.0, 10.0);
        assert_eq!(app.cal_ext.target(), 0.0, "np hover drops the calendar's hold");
        assert_eq!(app.np_ext.target(), 1.0);
    }

    #[test]
    pub(super) fn calendar_month_resets_on_a_fresh_open() {
        let mut app = AppState { runner: None, ..Default::default() };
        app.cal_offset = 3;
        app.on_enter(sid(0, Kind::Cal), 40.0, 40.0);
        assert_eq!(app.cal_offset, 0, "opens on the current month");
        app.cal_shift(2);
        app.update_open();
        assert_eq!(app.cal_offset, 2, "navigation sticks while it stays open");
    }
}
