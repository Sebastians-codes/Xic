//! The services' descriptors in the main loop: which to wait on, and who
//! reads each. A service that has ended leaves a descriptor `poll()` reports
//! for good, so it is dropped: the bar goes on without it.

use std::os::fd::RawFd;

use super::AppState;
use crate::services::hung_up;

/// Everything the main loop waits on, one `poll()` for all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    Wayland,
    Xlip,
    Xsboard,
    Tick,
    Compositor,
    Mpris,
    Art,
    Volume,
    Backlight,
    Control,
    Icons,
    Sys,
    Peak,
    Tray,
    Notify,
    Wall,
}

impl AppState {
    /// The services that exist right now (each can end at runtime), with
    /// what to wait for on each.
    pub fn service_sources(&self) -> Vec<(Src, RawFd, i16)> {
        let readable = [
            (Src::Compositor, self.backend.as_ref().map(|b| b.fd())),
            (Src::Mpris, self.mpris.as_ref().map(|m| m.fd())),
            (Src::Art, self.art_loader.as_ref().map(|a| a.fd())),
            (Src::Volume, self.vol_events.as_ref().map(|v| v.fd())),
            (Src::Icons, self.icons.as_ref().map(|i| i.fd())),
            (Src::Sys, self.sys_worker.as_ref().map(|w| w.fd())),
            (Src::Peak, self.peak_fd()),
            (Src::Tray, self.tray.as_ref().map(|t| t.fd())),
            (Src::Notify, self.notifier.as_ref().map(|n| n.fd())),
            (Src::Wall, self.wall_fd()),
            (Src::Xlip, self.xlip.fd()),
            (Src::Xsboard, self.xsboard.fd()),
        ];
        let mut sources: Vec<_> = readable.into_iter().filter_map(|(s, fd)| Some((s, fd?, libc::POLLIN))).collect();
        if let Some(watch) = &self.backlight_watch {
            // sysfs change notifications arrive as POLLPRI.
            sources.push((Src::Backlight, watch.fd(), libc::POLLPRI));
        }
        sources
    }

    /// Reads each service `poll()` reported (its `revents`), then drops
    /// those that ended. Other sources are the main loop's own.
    pub fn serve_sources(&mut self, polled: &[(Src, i16)]) {
        for &(src, _) in polled.iter().filter(|(_, revents)| *revents != 0) {
            match src {
                Src::Compositor => self.on_backend_readable(),
                Src::Mpris => self.on_mpris_readable(),
                Src::Art => self.on_art_readable(),
                Src::Volume => self.on_volume_event(),
                Src::Backlight => self.on_backlight_event(),
                Src::Icons => self.on_icons_readable(),
                Src::Sys => self.on_sys_readable(),
                Src::Peak => self.on_peak_readable(),
                Src::Tray => self.on_tray_readable(),
                Src::Notify => self.on_notify_readable(),
                Src::Wall => self.on_wall_readable(),
                Src::Xlip => self.on_xlip_readable(),
                Src::Xsboard => self.on_xsboard_readable(),
                Src::Wayland | Src::Tick | Src::Control => {}
            }
        }
        // Only now: what one said before it ended has been read.
        for &(src, revents) in polled {
            if ended(src, revents) {
                self.drop_service(src);
            }
        }
    }

    /// Goes on without a service. Whatever ended one has said why.
    fn drop_service(&mut self, src: Src) {
        match src {
            Src::Compositor => self.backend = None,
            Src::Mpris => self.mpris = None,
            Src::Art => self.art_loader = None,
            Src::Volume => self.vol_events = None,
            Src::Backlight => self.backlight_watch = None,
            Src::Icons => self.icons = None,
            Src::Sys => self.sys_worker = None,
            Src::Peak => self.capture_ended(),
            Src::Tray => self.drop_tray(),
            Src::Notify => self.notifier = None,
            Src::Wall => self.wall_loader = None,
            Src::Xlip => self.xlip.drop_worker(),
            Src::Xsboard => self.xsboard.drop_worker(),
            Src::Wayland | Src::Tick | Src::Control => {}
        }
    }

    /// Its icons and menu would no longer answer a click.
    fn drop_tray(&mut self) {
        if self.tray.take().is_some() {
            self.tray_items.clear();
            self.tray_menu = None;
            self.dirty_drop(super::Kind::Sys);
            self.dirty();
        }
    }
}

/// Whether `src` is gone for good, from what `poll()` said of it.
fn ended(src: Src, revents: i16) -> bool {
    match src {
        // sysfs reports a change as an error beside POLLPRI.
        Src::Backlight => revents & (libc::POLLHUP | libc::POLLNVAL) != 0,
        Src::Wayland | Src::Tick | Src::Control => false,
        _ => hung_up(revents),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::services::notify::Notifier;
    use crate::ui::render::font::{FontSet, Painter};

    fn app() -> AppState {
        let p = || Painter::new(crate::config::MONO_FONTS[0]).unwrap();
        AppState { runner: None, fonts: Some(FontSet::new(p(), p())), ..Default::default() }
    }

    /// The main loop's turns until nothing wakes it for half a second.
    fn passes(app: &mut AppState) -> usize {
        for pass in 1..20 {
            let sources = app.service_sources();
            let mut fds: Vec<_> = sources.iter().map(|&(_, fd, events)| libc::pollfd { fd, events, revents: 0 }).collect();
            // SAFETY: `fds` lives across the call and its length is passed.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as u64, 500) } == 0 {
                return pass;
            }
            let polled: Vec<_> = sources.iter().zip(&fds).map(|(s, p)| (s.0, p.revents)).collect();
            app.serve_sources(&polled);
        }
        20
    }

    #[test]
    fn accepts_a_changed_backlight_that_reads_as_an_error_as_still_there() {
        assert!(!ended(Src::Backlight, libc::POLLPRI | libc::POLLERR));
        assert!(!ended(Src::Notify, libc::POLLIN));
    }

    #[test]
    fn rejects_whatever_hung_up_or_is_no_descriptor_any_more() {
        assert!(ended(Src::Notify, libc::POLLIN | libc::POLLHUP));
        assert!(ended(Src::Compositor, libc::POLLERR));
        assert!(ended(Src::Backlight, libc::POLLNVAL));
    }

    #[test]
    fn rejects_a_new_capture_right_after_one_ended() {
        let mut a = app();
        let now = Instant::now();
        assert!(a.wdata.may_capture(now), "none has ended");
        a.capture_ended();
        assert!(!a.wdata.may_capture(Instant::now()));
        assert!(a.wdata.may_capture(Instant::now() + super::super::wdata::CAPTURE_RETRY));
    }

    #[test]
    fn accepts_a_running_service_and_keeps_waiting_on_it() {
        let mut a = app();
        a.notifier = Notifier::spawn_with(|_cmd, commands, _events, _wake| {
            let _ = commands.recv();
            Ok(())
        });
        assert_eq!(passes(&mut a), 1);
        assert!(a.notifier.is_some());
    }

    #[test]
    fn rejects_a_service_that_ended_so_that_the_loop_does_not_spin() {
        let mut a = app();
        a.notifier = Notifier::spawn_with(|_cmd, _commands, _events, _wake| Err("the name is taken".into()));
        assert_eq!(passes(&mut a), 2, "woken once by its end, then never");
        assert!(a.notifier.is_none());
    }
}
