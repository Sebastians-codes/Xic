//! Control requests from the IPC socket (`xiq volume up`, ...).

use super::*;

impl AppState {
    /// Set the volume from a command (keybind): like the slider, but the
    /// mute state is left alone (a volume key shouldn't unmute).
    pub(super) fn set_volume_cmd(&mut self, frac: f32) {
        let frac = frac.clamp(0.0, 1.0);
        if let Some(r) = self.runner.as_ref() {
            crate::services::set_volume(r, frac);
        }
        self.hold_until = Some(Instant::now() + POLL_HOLD);
        self.resync_pending = true;
        let muted = self.model.muted;
        if self.model.set_volume(frac, muted) {
            self.dirty();
        }
    }

    /// Run a control request from the IPC socket; the reply text says what
    /// it did (or why not).
    pub fn handle_ipc(&mut self, cmd: Result<crate::ipc::Cmd, String>) -> Result<String, String> {
        use crate::ipc::{Cmd, Media};
        let pct = |f: f32| (f * 100.0).round() as i32;
        match cmd? {
            Cmd::VolumeStep(d) => {
                self.set_volume_cmd(self.model.vol.min(1.0) + d as f32 / 100.0);
                Ok(format!("volume {}", pct(self.model.vol)))
            }
            Cmd::VolumeSet(n) => {
                self.set_volume_cmd(n as f32 / 100.0);
                Ok(format!("volume {}", pct(self.model.vol)))
            }
            Cmd::Mute(m) => {
                let muted = m.unwrap_or(!self.model.muted);
                if let Some(r) = self.runner.as_ref() {
                    crate::services::set_muted(r, muted);
                }
                self.hold_until = Some(Instant::now() + POLL_HOLD);
                self.resync_pending = true;
                let v = self.model.vol;
                if self.model.set_volume(v, muted) {
                    self.dirty();
                }
                Ok(if muted { "muted" } else { "unmuted" }.into())
            }
            Cmd::BrightnessStep(_) | Cmd::BrightnessSet(_) if !self.model.has_backlight => {
                Err("no backlight on this machine".into())
            }
            Cmd::BrightnessStep(d) => {
                self.set_level(Target::Brightness, crate::ipc::brightness_step(self.model.bright, d));
                Ok(format!("brightness {}", pct(self.model.bright)))
            }
            Cmd::BrightnessSet(n) => {
                self.set_level(Target::Brightness, n as f32 / 100.0);
                Ok(format!("brightness {}", pct(self.model.bright)))
            }
            Cmd::Media(m) => {
                let player = self.model.np.player.clone();
                if player.is_empty() {
                    return Err("no media player".into());
                }
                let Some(mp) = self.mpris.as_mut() else { return Err("no session bus".into()) };
                match m {
                    Media::PlayPause => mp.call(&player, "PlayPause"),
                    Media::Play => mp.call(&player, "Play"),
                    Media::Pause => mp.call(&player, "Pause"),
                    Media::Next => mp.call(&player, "Next"),
                    Media::Previous => mp.call(&player, "Previous"),
                    Media::Seek { secs, relative } => {
                        let to = if relative { mp.position(&player) + secs } else { secs };
                        mp.seek(&player, to);
                        self.refresh_position();
                    }
                }
                Ok(player)
            }
            Cmd::Bar(b) => {
                self.pinned = b.unwrap_or(!self.pinned);
                self.update_open();
                Ok(if self.pinned { "open" } else { "released" }.into())
            }
            Cmd::Launcher { mode, toggle } => {
                self.launcher_cmd(mode, toggle);
                Ok(if self.launcher.open { "open" } else { "closed" }.into())
            }
            Cmd::Night(on) => {
                let cur = self.night.as_ref().is_some_and(|n| n.enabled);
                if on.unwrap_or(!cur) != cur {
                    self.toggle_night();
                }
                Ok(if on.unwrap_or(!cur) { "on" } else { "off" }.into())
            }
            Cmd::Wallpaper(w) => self.wallpaper_cmd(w),
            Cmd::Xlip => {
                self.toggle_xlip(self.focused_out());
                Ok(if self.xlip.is_open() { "open" } else { "closed" }.into())
            }
            Cmd::Xsboard(None) => {
                self.toggle_xsboard(self.focused_out());
                Ok(if self.xsboard.is_open() { "open" } else { "closed" }.into())
            }
            Cmd::Xsboard(Some(cmd)) => self.xsboard_cmd(cmd),
            Cmd::Dock(on) => {
                let on = match on {
                    Some(v) => {
                        let i = self.focused_out();
                        self.set_dock_on(i, v);
                        v
                    }
                    None => self.toggle_dock(),
                };
                Ok(if on { "on" } else { "off" }.into())
            }
            Cmd::DockPin(q) => self.dock_pin_named(&q),
            Cmd::Applet(a) => {
                let out = self.focused_out();
                match a.as_str() {
                    "workspaces" => {
                        if self.add_workspaces(out) { Ok("added".into()) } else { Err("already on this monitor".into()) }
                    }
                    "backdrop" => {
                        if self.add_backdrop(out) { Ok("added".into()) } else { Err("three backdrops already on this monitor".into()) }
                    }
                    _ => Err(format!("no applet called {a} (workspaces, backdrop)")),
                }
            }
            Cmd::Heart(said) => {
                self.heart_hears(said);
                Ok(String::new())
            }
            Cmd::Pulse => {
                self.heart_press();
                Ok(String::new())
            }
            Cmd::Window(number) => self.go_to_numbered(number),
            Cmd::Settings => {
                self.toggle_settings();
                Ok(if self.settings.is_some() { "open" } else { "closed" }.into())
            }
            Cmd::Scale(s) => {
                let i = self.focused_out();
                self.set_ui_scale(i, s);
                Ok(format!("{}%", (s.clamp(0.5, 3.0) * 100.0).round()))
            }
            Cmd::Backdrop => {
                let out = self.outs.iter().position(|o| o.name == self.model.comp.focused_output).unwrap_or(0);
                if self.add_backdrop(out) { Ok("added".into()) } else { Err("three backdrops already on this monitor".into()) }
            }
            Cmd::Accent(c) => {
                self.apply_color(crate::config::Role::Primary, c);
                super::picker::save_theme();
                Ok(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))
            }
            Cmd::Status => Ok(serde_json::json!({
                "volume": pct(self.model.vol),
                "muted": self.model.muted,
                "brightness": self.model.has_backlight.then(|| pct(self.model.bright)),
                "player": self.model.np.player,
                "playing": self.model.np.playing,
                "title": self.model.np.title,
                "artist": self.model.np.artist,
                "bar_open": self.reveal.target() > 0.5,
                "night": self.night.as_ref().map(|n| serde_json::json!({ "enabled": n.enabled, "temp": n.temp })),
            })
            .to_string()),
        }
    }
}
