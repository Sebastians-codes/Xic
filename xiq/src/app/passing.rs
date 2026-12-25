//! Applets coming and going: one that is put on the desktop fades in where it
//! is, one that is taken off rises back towards the bar as it fades out. All
//! of it is the compositor's to draw, from the picture it has.

use super::*;
use crate::ui::anim::Tween;

const PASS_S: f32 = 0.24;
/// How far one rises as it goes.
const RISE: f32 = 18.0;

pub(super) struct Passing {
    kind: Kind,
    out: usize,
    going: bool,
    /// How much of it shows.
    much: Tween,
    /// Where one that goes was.
    from: (i32, i32),
}

impl AppState {
    fn passing(&self, i: usize, wk: Kind) -> Option<usize> {
        self.passing.iter().position(|p| (p.kind, p.out) == (wk, i))
    }

    /// How strongly applet `wk` on output `i`, which belongs there, shows now;
    /// one not yet seen begins to.
    pub(super) fn applet_shows(&mut self, i: usize, wk: Kind) -> f32 {
        let seen = self.outs[i].drop(wk).drawn_h.is_some();
        let at = match self.passing(i, wk) {
            None if seen => return 1.0,
            None => {
                self.passing.push(Passing { kind: wk, out: i, going: false, much: Tween::out_cubic(0.0, PASS_S), from: (0, 0) });
                self.passing.len() - 1
            }
            Some(at) => at,
        };
        let p = &mut self.passing[at];
        // (Back before it was gone: from as far as it is.)
        p.going = false;
        p.much.to(1.0);
        p.much.value()
    }

    /// Shows what is left on output `i` of applet `wk`, which was taken away;
    /// false once nothing is.
    pub(super) fn applet_goes(&mut self, i: usize, wk: Kind, qh: &QueueHandle<AppState>) -> bool {
        let (d, there) = (self.outs[i].drop(wk), !self.outs[i].gone && self.outs[i].screen_w > 0);
        let on = d.drawn_h.and(d.geom).zip(d.pos);
        let at = self.passing(i, wk);
        let (Some((g, pos)), true, Some(comp), Some(by)) = (on, there, self.comp.clone(), self.fade_mgr.clone()) else {
            at.map(|at| self.passing.swap_remove(at));
            return false;
        };
        let at = at.unwrap_or_else(|| {
            self.passing.push(Passing { kind: wk, out: i, going: false, much: Tween::out_cubic(1.0, PASS_S), from: pos });
            self.passing.len() - 1
        });
        let p = &mut self.passing[at];
        if !p.going {
            (p.going, p.from) = (true, pos);
            p.much.to(0.0);
        }
        if !p.much.is_active() {
            self.passing.swap_remove(at);
            return false;
        }
        let (much, from) = (p.much.value(), p.from);
        let on_top = self.outs[i].drop(wk).on_top;
        let d = self.outs[i].drop_mut(wk);
        d.hits.clear();
        d.surf.let_through(&comp, qh);
        d.surf.veil(Some(&by), qh, much);
        self.place_widget(i, wk, g, (from.0, from.1 - (RISE * (1.0 - much)).round() as i32), on_top, qh);
        self.outs[i].drop_mut(wk).surf.recommit(qh, sid(i, wk));
        true
    }

    /// Per frame.
    pub(super) fn step_passing(&mut self, dt: f32) -> bool {
        let moved = !self.passing.is_empty();
        for p in &mut self.passing {
            p.much.step(dt);
            if let Some(o) = self.outs.get_mut(p.out) {
                o.drop_mut(p.kind).surf.change = Change::Full;
            }
        }
        // (One that went is let go of as its surface is.)
        let outs = &self.outs;
        self.passing.retain(|p| p.much.is_active() || p.going && outs.get(p.out).is_some_and(|o| !o.gone));
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::W;

    const CLOCK: Kind = Kind::W(W::Clock);

    fn app() -> AppState {
        let mut app = AppState { runner: None, ..Default::default() };
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        app.outs.push(Out::new(<wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade())));
        app
    }

    #[test]
    fn an_applet_fades_in_once_and_is_then_there() {
        let mut app = app();
        assert_eq!(app.applet_shows(0, CLOCK), 0.0);
        app.outs[0].drop_mut(CLOCK).drawn_h = Some(100);
        let mut last = 0.0;
        for _ in 0..200 {
            if !app.step_passing(1.0 / 165.0) {
                break;
            }
            let now = app.applet_shows(0, CLOCK);
            assert!(now >= last, "{now} after {last}");
            last = now;
        }
        assert_eq!(last, 1.0);
        assert!(app.passing.is_empty(), "nothing is left to wake for");
        assert_eq!(app.applet_shows(0, CLOCK), 1.0);
        assert!(app.passing.is_empty());
    }

    #[test]
    fn one_put_back_as_it_goes_comes_back_from_as_far_as_it_is() {
        let mut app = app();
        app.outs[0].drop_mut(CLOCK).drawn_h = Some(100);
        app.passing.push(Passing { kind: CLOCK, out: 0, going: true, much: Tween::out_cubic(1.0, PASS_S), from: (0, 0) });
        app.passing[0].much.to(0.0);
        app.step_passing(0.05);
        let left = app.passing[0].much.value();
        assert!(left > 0.0 && left < 1.0);
        assert_eq!(app.applet_shows(0, CLOCK), left);
        app.step_passing(0.05);
        assert!(app.applet_shows(0, CLOCK) > left);
    }

    #[test]
    fn without_the_compositors_fading_one_is_gone_at_once() {
        let app = app();
        assert!(app.fade_mgr.is_none());
        let d = app.outs[0].drop(CLOCK);
        assert!(d.drawn_h.is_none() && app.passing(0, CLOCK).is_none());
    }
}
