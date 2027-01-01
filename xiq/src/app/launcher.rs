//! Driving the launcher: opening it on the focused output, keyboard and
//! pointer input, carrying out what it launches, and drawing its panel.
//!
//! The launcher's logic lives in `crate::launcher` (pure); this is the glue
//! to surfaces, animation, processes and the compositor.

use std::process::{Command, Stdio};

use super::*;
use crate::launcher::{view, Effect, Key, Mode};
use crate::services::defaults::Places;

/// Delay before focusing a chosen window: releasing the launcher's keyboard
/// focus hands focus back to the previous window, which would undo an
/// immediate switch (as the QML launcher found).
const FOCUS_DELAY: Duration = Duration::from_millis(120);

impl AppState {
    /// `xiq launcher <toggle|open|close|power|windows>`.
    pub fn launcher_cmd(&mut self, open: Option<Mode>, toggle: bool) {
        match open {
            None => self.launcher_close(),
            Some(mode) if self.launcher.open => {
                if toggle || self.launcher.mode == mode {
                    self.launcher_close();
                } else {
                    self.launcher.mode = mode;
                    self.launcher.rebuild();
                    self.dirty_launcher();
                }
            }
            Some(mode) => self.launcher_open(mode, self.focused_out()),
        }
    }

    /// The bar's icon on monitor `out`: opens it there, or closes it.
    pub(super) fn launcher_from(&mut self, out: usize) {
        match self.launcher.open {
            true => self.launcher_close(),
            false => self.launcher_open(Mode::Apps, out),
        }
    }

    fn launcher_open(&mut self, mode: Mode, out: usize) {
        if out >= self.outs.len() {
            return;
        }
        if self.l_out.is_some_and(|o| o != out) {
            // Still rolling up on another output: finish that instantly.
            self.dirty_launcher();
            self.l_ext.set(0.0);
        }
        let comp = self.backend.as_ref().map_or("", |b| b.name());
        self.launcher.open(mode, self.model.comp.windows.clone(), comp);
        self.l_out = Some(out);
        self.l_ext.to(1.0);
        // (How much there is room for goes by how many of the pinned apps are
        // installed, which it knows by now.)
        self.launcher_geom(out).fit(&mut self.launcher);
        self.launcher.rebuild();
        // Open at the right height for the results (no initial resize).
        self.l_body.set(self.launcher_geom(out).body_h(&self.launcher));
        self.l_sel.set(0.0);
        self.dirty_launcher();
    }

    /// How far out it is on monitor `i`: nowhere but on the one it was opened
    /// on last, or one it was still leaving would keep a piece of it.
    fn launcher_out(&self, i: usize) -> f32 {
        if self.l_out == Some(i) { self.l_ext.value() } else { 0.0 }
    }

    /// Where it stands on monitor `i`, and how it shows what it has.
    fn launcher_geom(&self, i: usize) -> view::Geom {
        view::Geom::for_screen(self.outs[i].screen(), &self.panels, self.launcher.pinned())
    }

    /// Where on the screen the pointer is over it.
    pub(super) fn over_launcher(&self) -> Option<(f64, f64)> {
        let p = self.pointer.filter(|p| p.kind == Kind::Launcher)?;
        let o = self.outs.get(p.out)?;
        let at = o.launcher_geom?.stand.origin((o.screen_w as i32, o.screen().1 as i32));
        Some((at.0 as f64 + p.x, at.1 as f64 + p.y))
    }

    /// Whether the pointer is elsewhere on the screen than it last was. (Where
    /// the compositor puts it can be a pixel off.)
    pub(super) fn launcher_ptr_moved(&mut self) -> bool {
        let now = self.over_launcher();
        if let (Some(was), Some(now)) = (self.l_ptr, now) {
            if (was.0 - now.0).abs() < 1.5 && (was.1 - now.1).abs() < 1.5 {
                return false;
            }
        }
        self.l_ptr = now;
        true
    }

    /// Pins an app to the launcher's shelf, or unpins it.
    pub(super) fn launcher_pin_toggle(&mut self, id: &str) {
        self.launcher.pins.toggle(id);
        if let Some(o) = self.l_out.filter(|_| self.launcher.open) {
            self.launcher_geom(o).fit(&mut self.launcher);
            self.launcher.refresh();
            self.l_sel.set(self.launcher.sel as f32);
            self.dirty_launcher();
        }
    }

    pub(super) fn launcher_close(&mut self) {
        self.power_sure = None;
        self.launcher.close();
        self.l_ext.to(0.0);
        self.dirty_launcher();
    }

    pub(super) fn dirty_launcher(&mut self) {
        if let Some(o) = self.l_out.and_then(|i| self.outs.get_mut(i)) {
            o.drop_mut(Kind::Launcher).surf.change = Change::Full;
        }
    }

    /// A key from the keyboard layer (only meaningful while open).
    pub fn on_key(&mut self, k: Key) {
        if self.xlip_has_keys() {
            return self.xlip_key(k);
        }
        if self.xsboard_has_keys() {
            return self.xsboard_key(k);
        }
        if self.sys_has_keys() {
            return self.sys_key(k);
        }
        if self.settings.is_some() && !self.launcher.open {
            return self.settings_key(k);
        }
        if self.carousel.is_some() {
            return self.carousel_key(k);
        }
        if !self.launcher.open {
            return;
        }
        // An app's menu goes before anything else, and Escape is for it alone.
        if self.menu.is_some() {
            self.close_menu();
            if k == Key::Escape {
                return;
            }
        }
        if k == Key::Pin {
            if let Some(id) = self.launcher.selected_app_id() {
                self.dock_pin_toggle(&id);
                if let Some(o) = self.l_out.filter(|o| !self.dock_on(*o)) {
                    self.set_dock_on(o, true);
                }
            }
            return;
        }
        if k == Key::Shelve {
            if let Some(id) = self.launcher.selected_app_id() {
                self.launcher_pin_toggle(&id);
            }
            return;
        }
        let before = (self.launcher.query.clone(), self.launcher.mode);
        if let Some(e) = self.launcher.key(k) {
            self.perform(e);
        }
        if (self.launcher.query.clone(), self.launcher.mode) != before {
            // New results: the highlight jumps to the top, no glide.
            self.l_sel.set(self.launcher.sel as f32);
        }
        if !self.launcher.open {
            self.launcher_close();
        }
        self.dirty_launcher();
    }

    /// Activate launcher row `i` (click).
    pub(super) fn launcher_activate(&mut self, i: usize) {
        if let Some(e) = self.launcher.activate(i) {
            self.perform(e);
        }
        if !self.launcher.open {
            self.launcher_close();
        }
    }

    /// Carry out what the launcher decided.
    pub(super) fn perform(&mut self, e: Effect) {
        let prep = self.launcher.wants_prep(&e).then_some(N::NIRI_LAUNCH_PREP);
        match e {
            Effect::Spawn(argv) => match prep {
                // Run the prep alongside, then exec the app with its argv untouched.
                // Never wait for it: it can sleep (autofull's 5 s undo check).
                Some(p) => {
                    let mut v = vec!["sh".into(), "-c".into(), format!("{p} >/dev/null 2>&1 & exec \"$@\""), "sh".into()];
                    v.extend(argv);
                    self.spawn_detached(&v);
                }
                None => self.spawn_detached(&argv),
            },
            Effect::Shell(cmd) => {
                let cmd = match prep {
                    Some(p) => format!("{p} >/dev/null 2>&1 & {cmd}"),
                    None => cmd,
                };
                self.spawn_detached(&["sh".into(), "-c".into(), cmd]);
            }
            Effect::FocusWindow(id) => self.pending_focus = Some((id, Instant::now() + FOCUS_DELAY)),
            Effect::Copy(text) => self.spawn_detached(&["wl-copy".into(), "--".into(), text]),
            Effect::Internal(cmd) => self.spawn_detached(&["sh".into(), "-c".into(), cmd]),
            Effect::Session(act) => {
                if let Some(b) = self.backend.as_ref() {
                    b.session(act);
                }
            }
        }
    }

    /// Start a program in its own session (it outlives xiq), stdio closed,
    /// from $HOME. The child is reaped on the tick.
    pub(super) fn spawn_detached(&mut self, argv: &[String]) {
        // (A test only notes it: it would else be the user's clipboard and
        // notifications.)
        #[cfg(test)]
        self.started.push(argv.to_vec());
        if !cfg!(test) {
            self.spawn(argv);
        }
    }

    fn spawn(&mut self, argv: &[String]) {
        let Some((prog, args)) = argv.split_first() else { return };
        let mut cmd = Command::new(prog);
        // For what opens a terminal by itself: the one chosen now, not the one
        // there was as the session began.
        if let Some(terminal) = Places::here().terminal(self.dock_apps()) {
            cmd.env("TERMINAL", &terminal.argv[0]);
        }
        cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Some(home) = std::env::var_os("HOME") {
            cmd.current_dir(home);
        }
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        match cmd.spawn() {
            Ok(child) => self.children.push(child),
            Err(e) => eprintln!("xiq: launch {prog}: {e}"),
        }
    }

    /// Reap exited launches (no zombies).
    pub(super) fn reap(&mut self) {
        self.children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
    }

    /// Per-frame launcher work; true if it moved (redraw).
    pub(super) fn step_launcher(&mut self, dt: f32) -> bool {
        for k in self.keyboard.due(Instant::now()) {
            self.on_key(k);
        }
        if self.launcher.poll_index() {
            self.dirty_launcher();
        }
        if self.pending_focus.as_ref().is_some_and(|(_, t)| Instant::now() >= *t) {
            if let (Some((id, _)), Some(b)) = (self.pending_focus.take(), self.backend.as_ref()) {
                b.go_to_window(&id);
            }
        }
        if let Some(i) = self.l_out.filter(|i| *i < self.outs.len()) {
            self.l_body.to(self.launcher_geom(i).body_h(&self.launcher));
        }
        let sel = self.launcher.sel as f32;
        if (sel - self.l_sel.target()).abs() > 1.5 {
            self.l_sel.set(sel); // wraps / page jumps: no long glide
        } else {
            self.l_sel.to(sel);
        }
        // A dock at its edge dives first; the launcher comes once it's gone.
        let wait = self.l_ext.target() > 0.5
            && self.l_ext.value() < 0.001
            && self.l_out.zip(self.panels.place(stand::Which::Launcher).edge()).is_some_and(|(o, edge)| self.dock_in_the_way(o, edge));
        let ext = !wait && self.l_ext.step(dt);
        let moved = [ext, self.l_body.step(dt), self.l_sel.step(dt)].contains(&true) || wait;
        if moved {
            self.dirty_launcher();
        }
        moved
    }

    pub(super) fn launcher_active(&self) -> bool {
        self.l_ext.is_active()
            || self.l_body.is_active()
            || self.l_sel.is_active()
            || self.keyboard.repeating()
            || self.launcher.indexing()
            || self.pending_focus.is_some()
    }

    /// The icon worker has finished icons.
    pub fn on_icons_readable(&mut self) {
        if self.icons.as_mut().is_some_and(|i| i.take()) {
            self.dirty_launcher();
            self.dirty_drop(Kind::Sys); // tray icons
            self.dirty(); // (in a classic bar too)
            self.relayout_notes(); // notification app icons
            for o in &mut self.outs {
                o.drop_mut(Kind::W(W::Ws)).surf.change = Change::Full; // its app icons
            }
            self.dirty_dock();
            self.dirty_titles();
            self.dirty_titlebars();
        }
    }

    /// Create (or resize) the launcher surface on output `i`: an overlay where
    /// it is to stand.
    fn place_launcher(&mut self, i: usize, g: view::Geom, qh: &QueueHandle<AppState>) {
        let (Some(comp), Some(shell)) = (self.comp.clone(), self.layer_shell.clone()) else { return };
        if self.outs[i].gone { return; }
        let output = self.outs[i].output.clone();
        let o = &mut self.outs[i];
        let d = &mut o.drops[Kind::Launcher.drop_idx()];
        if d.surf.surface.is_none() {
            let id = sid(i, Kind::Launcher);
            let surface = comp.create_surface(qh, id);
            let layer = shell.get_layer_surface(&surface, Some(&output), Layer::Overlay, "xiq-launcher".into(), qh, id);
            surface.set_buffer_scale(1);
            d.surf.surface = Some(surface);
            d.surf.layer = Some(layer);
        }
        // (Re)send all layer state when unknown: on creation, resize, and
        // after an unmap (which resets anchor/size/keyboard mode).
        if o.launcher_geom != Some(g) {
            if let (Some(layer), Some(surface)) = (&d.surf.layer, &d.surf.surface) {
                // The layer too: niri resets an unmapped surface's layer to
                // Background, which put the reopened launcher behind windows.
                g.stand.put(layer, d.surf.sc());
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                if d.drawn_h.is_none() {
                    surface.commit(); // unmapped: ask for a Configure now
                }
            }
            o.launcher_geom = Some(g);
            o.launcher_kb = false;
            d.surf.change = Change::Full;
        }
    }

    pub(super) fn render_launcher(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        let sw = self.outs[i].screen_w;
        if sw == 0 {
            self.outs[i].drop_mut(Kind::Launcher).surf.change = Change::Nothing;
            return;
        }
        let g = self.launcher_geom(i);
        self.place_launcher(i, g, qh);
        let (rolled, shows) = g.stand.comes(self.launcher_out(i), self.fade_mgr.is_some());
        let anim = view::Anim { ext: rolled, body_h: self.l_body.value(), sel: self.l_sel.value() };
        let seen = anim.seen(&g);
        let ext = seen.w.min(seen.h);
        let want_kb = self.launcher.open && self.l_out == Some(i);
        let (blur, frost_theme) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, shm, comp, launcher, icons, trim_due, fade_mgr, drop_hover_target, power_sure, .. } = self;
        let (fonts, shm, comp) = (fonts.as_ref().unwrap(), shm.as_ref().unwrap(), comp.as_ref().unwrap());
        let o = &mut outs[i];
        let kb_change = o.launcher_kb != want_kb;
        let d = &mut o.drops[Kind::Launcher.drop_idx()];
        if ext == 0 && d.drawn_h.is_none_or(|h| h == 0) && !kb_change {
            // Rolled away and the blank frame is on screen: free the buffers
            // (4.6 MB for a 1080p-wide launcher) until it's opened again.
            if d.drawn_h == Some(0) {
                d.surf.unmap();
                d.drawn_h = None;
                // Unmapped = reset to just-created: re-send everything.
                o.launcher_geom = None;
                o.launcher_kb = false;
                *trim_due = true;
            }
            d.surf.change = Change::Nothing;
            return;
        }
        if kb_change {
            if let Some(layer) = &d.surf.layer {
                // Exclusive while open: typing goes straight to the search.
                layer.set_keyboard_interactivity(if want_kb {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::None
                });
            }
        }
        if d.surf.request_map() {
            return; // (re)opening: the keyboard mode rides on this commit
        }
        let veiled = d.surf.veil(fade_mgr.as_ref(), qh, shows);
        // Icons at the pixels they'll take (crisp at any UI scale).
        let icon_px = crate::app::up(g.icon(launcher), d.surf.sc());
        let (mut items, mut hits) = view::items(&g, launcher, &anim, fonts, |name| icons.as_mut().and_then(|ic| ic.get_px(name, icon_px)));
        let (power, its) = view::power(&g, launcher, &anim, fonts, *drop_hover_target, *power_sure);
        items.extend(power);
        hits.extend(its);
        d.hits = hits;
        let input = if anim.ext > 0.05 { g.stand.input(anim.body_h.round() as u32, anim.ext) } else { vec![] };
        let changed = if d.drawn_h.is_none() {
            None
        } else {
            match crate::ui::scene::damage(&d.surf.prev_items, &items, fonts) {
                Some(r) => Some(r),
                None if d.surf.input.as_ref() == Some(&input) => {
                    match veiled || kb_change {
                        true => d.surf.recommit(qh, sid(i, Kind::Launcher)),
                        false => d.surf.change = Change::Nothing,
                    }
                    o.launcher_kb = want_kb;
                    return;
                }
                None => None,
            }
        };
        // Frosted with the bar's look: blur behind the risen body.
        let frost = d.surf.frost(frost_theme, &items[..1.min(items.len())], fonts);
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        // Outline / shadow (Settings → Theme); the shadow goes under the panel.
        let deco = N::chrome_deco();
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, comp, qh, sid(i, Kind::Launcher), input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            dc.under(&mut b.clipped(clip), &items[..1.min(items.len())], deco, g.stand.open(), fonts);
            view::draw_content(b, &items, seen, clip, fonts);
            dc.over(&mut b.clipped(clip), deco);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(ext);
            d.surf.prev_items = items;
            o.launcher_kb = want_kb;
            if ext == 0 {
                d.surf.change = Change::Full; // come back to unmap
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    fn opened() -> AppState {
        let mut app = crate::app::input::tests::two_monitors(STYLE_FULL, 0);
        for o in &mut app.outs {
            (o.screen_w, o.geom_w, o.geom_h) = (1920, 1920, 1080);
        }
        app.launcher_open(Mode::Apps, 0);
        (0..60).for_each(|_| _ = app.step_launcher(FRAME));
        assert_eq!((app.launcher_out(0), app.launcher_out(1)), (1.0, 0.0));
        app
    }

    fn take_change(app: &mut AppState, out: usize) -> bool {
        std::mem::replace(&mut app.outs[out].drop_mut(Kind::Launcher).surf.change, Change::Nothing) != Change::Nothing
    }

    #[test]
    fn a_closed_launcher_is_drawn_until_nothing_of_it_is_left() {
        let mut app = opened();
        app.launcher_close();
        let mut drawn = 1.0;
        for _ in 0..60 {
            app.step_launcher(FRAME);
            if take_change(&mut app, 0) {
                drawn = app.launcher_out(0);
            }
        }
        assert_eq!(drawn, 0.0);
    }

    #[test]
    fn one_opened_on_another_monitor_leaves_nothing_on_the_first() {
        let mut app = opened();
        app.launcher_close();
        (0..5).for_each(|_| _ = app.step_launcher(FRAME));
        assert!(app.launcher_out(0) > 0.1, "it is still on its way");
        take_change(&mut app, 0);
        app.launcher_open(Mode::Apps, 1);
        app.step_launcher(FRAME);
        assert!(take_change(&mut app, 0), "drawn once more");
        assert_eq!(app.launcher_out(0), 0.0);
        assert!(app.launcher_out(1) > 0.0);
    }

    /// A monitor that is let go leaves its slot behind, under its name: what
    /// is asked for on it afterwards has to land on the slot that is there.
    #[test]
    fn a_monitor_added_again_under_its_name_is_the_one_found() {
        let mut app = AppState { runner: None, ..Default::default() };
        let (sock, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        let output = <wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade());
        let add = |app: &mut AppState, name: &str, global: u32| {
            let mut o = Out::new(output.clone());
            (o.name, o.global, o.screen_w) = (name.into(), global, 1920);
            app.outs.push(o);
        };
        add(&mut app, "A", 1);
        add(&mut app, "B", 2);
        app.model.comp.focused_output = "B".into();
        for (gone, next) in [(2, 3), (3, 4)] {
            app.on_output_removed(gone);
            add(&mut app, "B", next);
            let there = app.outs.len() - 1;
            assert_eq!(app.focused_out(), there);
            app.launcher_cmd(Some(Mode::Apps), false);
            assert_eq!(app.l_out, Some(there));
            app.launcher_cmd(None, false);
        }
        // Nor is the gone one what is fallen back to.
        app.on_output_removed(1);
        app.model.comp.focused_output = "nowhere".into();
        assert_eq!(app.focused_out(), 3);
    }
}
