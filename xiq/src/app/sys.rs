//! Driving the popups (`app::popups` says which one is open): feeding them
//! data, carrying out their actions, and drawing them. The layout lives in
//! `crate::bar::syspanel` (pure), the data sources in `crate::services::sys`.

use super::pairing::Adding;
use super::password::Password;
use super::dock::Edge;
use super::popups::Keys;
use super::*;
use crate::bar::parts::{Part, Popup};
use crate::bar::syspanel::{self, View};
use crate::services::nightlight::{NightLight, Told};
use crate::services::sys::{SysAction, Topics, Wanted};

/// The surface height is the panel height rounded up to this, so a list
/// growing by a row doesn't resize (reallocate) the surface every time.
const SURF_STEP: u32 = 96;

/// What a popup shows of the worker's snapshot.
fn topics(popup: Popup) -> Topics {
    match popup {
        Popup::Net => Topics::NET,
        Popup::Bluetooth => Topics::BLUETOOTH,
        Popup::Sound => Topics::SOUND,
        Popup::Battery => Topics::POWER,
        Popup::System => Topics::POWER | Topics::FEDUP,
    }
}

impl AppState {
    /// The visible tray items, in order (`Target::Tray(i)` indexes this).
    fn tray_visible(&self) -> impl Iterator<Item = &crate::services::tray::TrayItem> {
        self.tray_items.iter().filter(|t| t.visible())
    }

    /// Tray icons as the panel draws them (theme icons via the launcher's
    /// icon loader, which fetches them in the background).
    pub(super) fn tray_icons(&mut self) -> Vec<syspanel::TrayIcon> {
        let items: Vec<_> = self.tray_visible().cloned().collect();
        items
            .into_iter()
            .map(|t| {
                let px = t.px.clone().or_else(|| {
                    let ic = self.icons.as_mut()?.get(&t.icon_name)?;
                    (ic.len() == (crate::services::tray::ICON * crate::services::tray::ICON) as usize).then_some(ic)
                });
                let title = if t.title.is_empty() { t.id.clone() } else { t.title.clone() };
                syspanel::TrayIcon { px, title }
            })
            .collect()
    }

    /// The tray worker has news: items changed, or a menu arrived.
    pub fn on_tray_readable(&mut self) {
        let Some(t) = self.tray.as_ref() else { return };
        for ev in t.take() {
            match ev {
                crate::services::tray::Event::Items(items) => {
                    self.tray_items = items;
                    self.dirty_drop(Kind::Sys);
                    self.dirty(); // (a classic bar shows them too)
                }
                crate::services::tray::Event::Menu { key, entries } => self.open_tray_menu(key, entries),
                crate::services::tray::Event::Offers { key, entries, games } => self.on_offers(key, entries, games),
            }
        }
    }

    /// A click on tray icon `i` on output `out` at point (px, py) of the
    /// sys panel or (a classic bar's) bar.
    pub(super) fn tray_press(&mut self, i: u8, left: bool, out: usize, kind: Kind, px: f64, py: f64) {
        let Some(key) = self.tray_visible().nth(i as usize).map(|t| t.key.clone()) else { return };
        // Screen point: the panel hangs at its margin under the bar; the
        // bar spans the screen (its menu opens just under it).
        // (The notch's surface is narrower, and centred.)
        let Some(o) = self.outs.get(out) else { return };
        let (x, y) = if kind == Kind::Sys {
            let (x, y) = o.drop(Kind::Sys).geom.map_or((0, 0), |g| o.panel_from(&g));
            (x + px as i32, y + py as i32)
        } else {
            let ((x, y), (sw, sh)) = (o.bar_from(), o.screen());
            let (x, y, off) = (x + px as i32, y + py as i32, o.bar_h() as i32 + super::menu::NUDGE);
            match o.bar_edge {
                Edge::Top => (x, off),
                Edge::Bottom => (x, sh as i32 - off),
                Edge::Left => (off, y),
                Edge::Right => (sw as i32 - off, y),
            }
        };
        self.tray_click = Some((out, x as f64, y as f64));
        if let Some(t) = self.tray.as_ref() {
            use crate::services::tray::Cmd;
            t.send(if left { Cmd::Activate { key, x, y } } else { Cmd::Menu { key, x, y } });
        }
    }

    pub(super) fn tray_scroll(&mut self, i: u8, delta: i32) {
        let Some(key) = self.tray_visible().nth(i as usize).map(|t| t.key.clone()) else { return };
        if let Some(t) = self.tray.as_ref() {
            t.send(crate::services::tray::Cmd::Scroll { key, delta });
        }
    }

    /// Showing, opening or rolling up.
    fn sys_visible(&self) -> bool {
        self.sys_ext.target() > 0.0 || self.sys_ext.value() > 0.001
    }

    /// Panel height for the current data (layout height doesn't depend on
    /// the width: rows are fixed-height, only text is elided).
    fn sys_panel_h(&mut self) -> u32 {
        let tray = self.tray_icons();
        let (Some(fonts), Some(night)) = (self.fonts.as_ref(), self.night.as_ref()) else { return 0 };
        let (asking, adding) = (self.password.as_ref().map(Password::shown), self.adding.as_ref().map(Adding::shown));
        let (popup, vol, muted) = (self.popups.shown(), self.vol_disp.value(), self.model.muted);
        let (battery, battery_apart) = (self.battery_more, self.battery_apart());
        let v = View { popup, vol, muted, stats: &self.sys_stats, battery, battery_apart, snap: &self.sys_snap, night, hover: None, tray: &tray, page: self.net_page, asking, adding, sure: None, eq: self.eq.view() };
        syspanel::panel_h(syspanel::layout(400, &v, fonts).content_h)
    }

    /// Surface height for placing the panel (see [`SURF_STEP`]).
    pub(super) fn sys_surf_h(&self) -> u32 {
        let h = self.sys_body.target().max(self.sys_body.value()).ceil() as u32;
        h.div_ceil(SURF_STEP).max(1) * SURF_STEP
    }

    /// A bar that shows its parts: a classic one, or the notch while it is
    /// open.
    pub(super) fn bar_shows(&self, i: usize) -> bool {
        let there = self.outs.get(i).is_some_and(|o| !o.gone);
        there && (self.bar_style(i) != STYLE_NOTCH || i == self.active_out && self.bar_wants)
    }

    /// What the icons on the bars tell of the worker's snapshot.
    pub(super) fn bar_topics(&self) -> Topics {
        let shows = |part| (0..self.outs.len()).any(|i| self.bar_shows(i) && self.bar_prefs.of(&self.outs[i].name).arranged().shows(part));
        let of = |part, topics| if shows(part) { topics } else { Topics::NONE };
        of(Part::Net, Topics::NET) | of(Part::Bluetooth, Topics::BLUETOOTH)
    }

    /// Whether the bar with the popups has an icon of the battery's.
    fn battery_apart(&self) -> bool {
        let shows = |o: &Out| self.bar_prefs.of(&o.name).arranged().shows(Part::Battery);
        self.sys_stats.battery.is_some() && self.outs.get(self.active_out).is_some_and(shows)
    }

    /// A closer look at the battery, while its popup shows.
    pub(super) fn look_at_battery(&mut self) {
        let more = if self.popups.shown() == Popup::Battery { crate::services::sys::battery::more() } else { None };
        if more != self.battery_more {
            self.battery_more = more;
            self.dirty_drop(Kind::Sys);
        }
    }

    /// The machine's stats anew, unless they are only just taken: the load is
    /// that since the last time.
    pub(super) fn fresh_stats(&mut self) {
        let now = Instant::now();
        if self.sampled_at.is_none_or(|at| now.duration_since(at) > Duration::from_secs(1)) {
            self.sampled_at = Some(now);
            self.sys_stats = self.sampler.sample();
            self.heart_follows();
            self.dirty();
        }
    }

    /// Per-frame: data only flows while it's open; the height eases to fit.
    pub(super) fn step_sys(&mut self, dt: f32) -> bool {
        let open = self.sys_ext.target() > 0.0;
        // Widgets and icons showing network / Bluetooth / audio / power keep
        // it on.
        let shown = self.widget_needs().snapshot | self.bar_topics();
        if let Some(w) = self.sys_worker.as_ref() {
            // (Of what the system bus tells of, the worker knows itself.)
            let heard = if self.vol_events.is_some() { Topics::SOUND } else { Topics::NONE };
            let popup = if open { topics(self.popups.shown()) } else { Topics::NONE };
            w.want(Wanted::of(popup, shown, self.model.comp.fullscreen, heard));
        }
        if open && self.sys_ext.value() < 0.001 && self.sys_body.target() == 0.0 {
            // Opening: fresh stats, the nearest networks, and start at the
            // right height.
            self.net_page = 0;
            self.fresh_stats();
            let h = self.sys_panel_h() as f32;
            self.sys_body.set(h);
        }
        let eq_moved = self.step_eq(dt);
        if self.sys_visible() {
            let h = self.sys_panel_h() as f32;
            if self.sys_ext.value() < 0.001 {
                self.sys_body.set(h);
            } else {
                self.sys_body.to(h);
            }
        } else {
            // Nobody sees what is found.
            self.stop_search();
            if self.sys_body.target() != 0.0 {
                self.sys_body.set(0.0);
            }
        }
        if let Some(n) = self.night.as_mut() {
            n.tick(); // a debounced apply that's due (sys_active keeps us awake)
        }
        let moved = [self.sys_ext.step(dt), self.sys_body.step(dt), eq_moved].contains(&true);
        if moved {
            self.dirty_drop(Kind::Sys);
        }
        // The panel's surface is sized where the bar is drawn: a new height
        // (lists arrived after opening) needs that pass too, else the panel
        // stays cut off at its old size until the bar happens to redraw.
        let surf_h = (self.sys_body.target() > 0.0).then(|| self.sys_surf_h());
        let placed = self.outs.get(self.active_out).and_then(|o| o.drop(Kind::Sys).geom).map(|g| g.h);
        if surf_h.is_some() && placed.is_some() && surf_h != placed {
            self.dirty();
        }
        moved
    }

    pub(super) fn sys_active(&self) -> bool {
        self.sys_ext.is_active() || self.sys_body.is_active() || self.eq.is_active() || self.night.as_ref().is_some_and(|n| n.pending())
    }

    /// 1 Hz: machine stats every 2 s while the panel is open or a widget
    /// graphs them.
    pub(super) fn sys_tick(&mut self) {
        self.eq.save();
        if self.sys_ext.target() > 0.0 && self.ticks.is_multiple_of(2) {
            self.look_at_battery();
        }
        let graphs = self.widget_needs().samples;
        // (The bar shows the battery and network: every 5 s.)
        let bar = (0..self.outs.len()).any(|i| self.bar_shows(i)) && self.ticks.is_multiple_of(5);
        if ((self.sys_ext.target() > 0.0 || graphs) && self.ticks.is_multiple_of(2)) || bar {
            let s = self.sampler.sample();
            if s.battery != self.sys_stats.battery || s.route != self.sys_stats.route {
                self.dirty();
            }
            if graphs {
                self.wdata.push_sample(&s);
                self.dirty_sys_widgets();
            }
            if s != self.sys_stats {
                self.sys_stats = s;
                self.heart_follows();
                self.dirty_drop(Kind::Sys);
            }
        }
    }

    /// The worker has a fresh snapshot.
    pub fn on_sys_readable(&mut self) {
        if let Some(mut snap) = self.sys_worker.as_ref().and_then(|w| w.take()) {
            snap.found = self.settle_found(snap.found);
            if snap != self.sys_snap {
                self.sys_snap = snap;
                self.dirty_drop(Kind::Sys);
                self.dirty(); // (the bar's icons)
            }
            let joined = self.sys_snap.joined.and_then(|(attempt, end)| self.password_joined(attempt, end));
            for (from, note) in [("Wi-Fi", joined), ("Bluetooth", self.pairing_told())] {
                if let Some(note) = note {
                    self.spawn_detached(&["notify-send".into(), "-a".into(), from.into(), "--".into(), note]);
                }
            }
        }
    }

    /// Whether the panel is to have the keyboard: something is typed into it.
    pub(super) fn sys_wants_keys(&self) -> bool {
        self.pairing_wants_keys() || self.password_wants_keys() || self.eq.naming()
    }

    pub(super) fn sys_has_keys(&self) -> bool {
        self.popup_keys() != Keys::None && self.keys_on.is_some_and(|id| unsid(id).1 == Kind::Sys)
    }

    pub(super) fn sys_key(&mut self, k: crate::launcher::Key) {
        if self.pairing_wants_keys() {
            self.pairing_key(k);
        } else if self.password_wants_keys() {
            self.password_key(k);
        } else if self.eq.editing() {
            self.eq_key(k);
        } else if k == crate::launcher::Key::Escape {
            self.close_popup();
        }
    }

    /// The keyboard went elsewhere, with what was typed unfinished.
    pub(super) fn sys_keys_left(&mut self) {
        if self.pairing_wants_keys() {
            self.leave_pairing();
        }
        self.password_left(true);
        self.eq_named();
    }

    fn sys_act(&mut self, a: SysAction) {
        if let Some(w) = self.sys_worker.as_ref() {
            w.act(a);
        }
        self.dirty_drop(Kind::Sys);
    }

    /// A left press on a sys panel target. State flips optimistically; the
    /// worker's refresh right after the action confirms (or reverts) it.
    pub(super) fn sys_press(&mut self, t: Target, track: Rect, x: f64) {
        let snap = &mut self.sys_snap;
        match t {
            Target::SysUpdates => {
                let cmd = "fedup update; exec \"$SHELL\"".to_string();
                let terminal = crate::launcher::desktop::terminal(self.dock_apps());
                self.spawn_detached(&terminal.running(vec!["sh".into(), "-c".into(), cmd]));
            }
            Target::SysWifi => {
                snap.wifi_on = !snap.wifi_on;
                let on = snap.wifi_on;
                self.drop_password();
                self.sys_act(SysAction::WifiPower(on));
            }
            Target::SysNet(i) => {
                let Some(n) = snap.nets.get(i as usize).filter(|n| !n.connected).cloned() else { return };
                let out = self.pointer.map_or(self.active_out, |p| p.out);
                if self.ask_password(i as usize, &n, out) {
                    self.dirty_drop(Kind::Sys);
                } else {
                    self.sys_act(SysAction::WifiConnect(n.ssid));
                }
            }
            Target::SysMoreNets => {
                self.net_page = (self.net_page + 1) % syspanel::pages(snap.nets.len());
                self.dirty_drop(Kind::Sys);
            }
            Target::SysNetBack => self.drop_password(),
            Target::SysNetJoin => self.join_network(),
            Target::SysVpn(i) => {
                if let Some(v) = snap.vpns.get_mut(i as usize) {
                    v.active = !v.active;
                    let a = SysAction::Vpn(v.name.clone(), v.active);
                    self.sys_act(a);
                }
            }
            Target::SysBt => {
                if let Some(on) = snap.bt_on.as_mut() {
                    *on = !*on;
                    let a = SysAction::BtPower(*on);
                    self.stop_search();
                    self.sys_act(a);
                }
            }
            Target::SysBtDev(i) => {
                if let Some(d) = snap.bt.get(i as usize) {
                    let a = SysAction::Bt(d.mac.clone(), !d.connected);
                    self.sys_act(a);
                }
            }
            Target::SysBtSearch => self.toggle_search(),
            Target::SysBtFound(i) => self.begin_pairing(i as usize),
            Target::SysBtMore => self.more_found(),
            Target::SysBtBack => self.leave_pairing(),
            Target::SysBtYes => self.answer_code(true),
            Target::SysBtNo => self.answer_code(false),
            Target::SysVolume => {
                self.drag = Some(Drag { target: t, track, press_x: x, dragged: true, left: true });
                self.set_level(Target::Volume, slider_frac(track, x));
            }
            Target::SysMute => self.toggle_mute(),
            Target::Eq(act) => self.eq_press(act, track, x),
            Target::SysSink(i) => {
                if let Some(d) = snap.sinks.get(i as usize) {
                    snap.sink = d.name.clone();
                    let a = SysAction::DefaultSink(d.name.clone());
                    self.sys_act(a);
                }
            }
            Target::SysSource(i) => {
                if let Some(d) = snap.sources.get(i as usize) {
                    snap.source = d.name.clone();
                    let a = SysAction::DefaultSource(d.name.clone());
                    self.sys_act(a);
                }
            }
            Target::SysProfile(i) => {
                if let Some((id, _)) = syspanel::PROFILES.get(i as usize) {
                    snap.profile = id.to_string();
                    self.sys_act(SysAction::Profile(id.to_string()));
                }
            }
            Target::SysPower(i) => self.power_press(i, Kind::Sys),
            Target::SysNight => self.toggle_night(),
            Target::SysNightSlider => {
                self.drag = Some(Drag { target: t, track, press_x: x, dragged: true, left: true });
                self.set_night_temp(syspanel::slider_temp(track, x));
            }
            _ => {}
        }
    }

    /// A click on a power icon, in the popup or in the launcher. What ends the
    /// session takes two: it is a small thing beside others, and what is not
    /// saved would be gone.
    pub(super) fn power_press(&mut self, i: u8, on: Kind) {
        let Some(action) = N::POWER.get(i as usize) else { return };
        if action.ends && self.power_sure.replace(i) != Some(i) {
            return if on == Kind::Launcher { self.dirty_launcher() } else { self.dirty_drop(Kind::Sys) };
        }
        match on {
            Kind::Launcher => self.launcher_close(),
            _ => self.close_popup(),
        }
        // (The launcher knows the compositor only once it was opened.)
        let comp = self.backend.as_ref().map_or("", |b| b.name());
        self.perform(crate::launcher::Launcher::power(i as usize, comp));
    }

    pub(super) fn toggle_night(&mut self) {
        self.change_night(|n| n.toggle());
    }

    pub(super) fn set_night_temp(&mut self, t: u32) {
        self.change_night(|n| n.set_temp(t));
    }

    /// The compositor is known: xic warms the colours itself.
    pub fn start_night(&mut self) {
        let on_xic = self.backend.as_ref().is_some_and(|b| b.name() == "xic");
        if let Some(n) = self.night.as_mut() {
            n.start(on_xic);
        }
        // Told already, as the monitors came.
        self.hear_night(Told::First);
    }

    /// Changes the night light, and has xic follow.
    pub(super) fn change_night(&mut self, how: impl FnOnce(&mut NightLight) -> Vec<(&'static str, String)>) {
        let ask = self.night.as_mut().map(how).unwrap_or_default();
        self.ask_night(&ask);
        self.dirty_night();
    }

    /// xic told of its settings.
    pub(super) fn hear_night(&mut self, how: Told) {
        let (Some(b), Some(n)) = (self.backend.as_ref(), self.night.as_mut()) else { return };
        let mut ask = Vec::new();
        let changed = !b.settings().is_empty() && n.hear(b.settings(), how, &mut ask);
        self.ask_night(&ask);
        if changed {
            self.dirty_night();
        }
    }

    fn ask_night(&self, ask: &[(&'static str, String)]) {
        let Some(b) = self.backend.as_ref() else { return };
        for (name, value) in ask {
            b.set_setting(name, value);
        }
    }

    fn dirty_night(&mut self) {
        self.dirty();
        self.dirty_drop(Kind::Sys);
        self.dirty_sys_widgets();
        self.dirty_settings();
    }

    pub(super) fn render_sys(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let tray = self.tray_icons();
        let ext = if i == self.active_out { self.sys_ext.value() } else { 0.0 };
        let body = self.sys_body.value();
        let (blur, frost_theme) = (self.blur(), AppState::frost_theme());
        let keys = if i == self.active_out { self.popup_keys() } else { Keys::None };
        let has_keys = self.keys_on == Some(sid(i, Kind::Sys));
        let (battery, battery_apart) = (self.battery_more, self.battery_apart());
        let AppState { fonts, outs, shm, comp, drop_hover_target, trim_due, sys_stats, sys_snap, night, net_page, password, adding, power_sure, eq, sys_gives_keys, popups, vol_disp, model, .. } = self;
        let (Some(fonts), Some(shm), Some(comp), Some(night)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref(), night.as_ref())
        else {
            return;
        };
        let at = outs[i].bar_edge.side();
        let d = outs[i].drop_mut(Kind::Sys);
        let Some(g) = d.geom else {
            d.surf.change = Change::Nothing;
            return;
        };
        let high = (body.round() as u32).min(g.h);
        let shown = g.shown(at, high, ext);
        // (How far out it is: 0 is all in.)
        let ext_h = if at.upright() { shown.w } else { shown.h };
        if ext_h == 0 && d.drawn_h.is_none_or(|h| h == 0) {
            if d.drawn_h == Some(0) {
                d.surf.unmap();
                d.drawn_h = None;
                d.geom = None; // unmapped = reset: re-send everything
                *trim_due = true;
            }
            d.surf.change = Change::Nothing;
            return;
        }
        if d.surf.request_map() {
            return;
        }
        let keys_change = d.keys != keys;
        if let Some(layer) = d.surf.layer.as_ref().filter(|_| keys_change) {
            super::render::keyboard(layer, keys);
        }
        let hover = drop_hover_target.filter(|_| ext >= 0.99);
        let (asking, adding) = (password.as_ref().map(Password::shown), adding.as_ref().map(Adding::shown));
        let (popup, vol, muted) = (popups.shown(), vol_disp.value(), model.muted);
        let view = View { popup, vol, muted, stats: sys_stats, battery, battery_apart, snap: sys_snap, night, hover, tray: &tray, page: *net_page, asking, adding, sure: *power_sure, eq: eq.view() };
        let lay = syspanel::layout(g.body_w, &view, fonts);
        let mut items = syspanel::items(&g, &lay, ext_h);
        d.hits = lay.hits;
        let sunk = g.sunk(at, high);
        crate::ui::scene::translate_items(&mut items, 0, sunk);
        d.hits.iter_mut().for_each(|h| (h.area.y, h.track.y) = (h.area.y + sunk, h.track.y + sunk));
        // (The background is drawn — and frosted — by the bar.)
        super::render::cut(&mut items, shown);
        let input = if ext > 0.05 { vec![[shown.x as i32, shown.y as i32, shown.w as i32, shown.h as i32]] } else { vec![] };
        let changed = match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
            _ if keys_change => None, // (it rides on this commit)
            Some(r) => Some(r),
            None if d.surf.input.as_ref() == Some(&input) && d.drawn_h.is_some() => {
                d.surf.change = Change::Nothing;
                return;
            }
            None => None,
        };
        let _ = frost_theme;
        let frost: Option<Vec<[i32; 4]>> = None;
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        let committed = d.surf.present(shm, comp, qh, sid(i, Kind::Sys), input, changed, |b, clip| {
            crate::bar::nowplaying::draw(b, &items, shown, clip, fonts);
        });
        if committed {
            d.drawn_h = Some(ext_h);
            d.keys = keys;
            *sys_gives_keys |= keys_change && keys == Keys::None && has_keys;
            d.surf.prev_items = items;
            if ext_h == 0 {
                d.surf.change = Change::Full;
            }
        }
    }
}
