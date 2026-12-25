//! Cutting: the picture under the pointer, parts split where one looks, and
//! going from the edge of one to the next.

use super::*;

/// The place on the timeline the pointer is over, which is looked at without
/// going there.
#[derive(Default)]
pub struct Skim {
    /// In seconds of the clip.
    at: Option<f64>,
    /// The picture asked for last: whose turn it is, of where, and since when
    /// it is waited for.
    asked: Option<(u64, f64)>,
    waits: Option<Instant>,
    /// The one that came last.
    frame: Option<(Pixels, (u32, u32))>,
}

impl Skim {
    pub fn at(&self) -> Option<f64> {
        self.at
    }

    /// What is seen there, once something is.
    pub fn frame(&self) -> Option<&(Pixels, (u32, u32))> {
        self.frame.as_ref().filter(|_| self.at.is_some())
    }

    /// The pointer is over `at`, or no longer over any place; whether that is
    /// new.
    fn to(&mut self, at: Option<f64>) -> bool {
        let new = self.at != at;
        self.at = at;
        if at.is_none() {
            (self.asked, self.waits, self.frame) = (None, None, None);
        }
        new
    }

    /// It is somewhere else now that is gone to or played.
    pub fn leave(&mut self) {
        self.to(None);
    }

    #[cfg(test)]
    pub fn look(&mut self, at: f64) {
        self.to(Some(at));
    }

    /// Where a picture is wanted of.
    fn due(&self) -> Option<f64> {
        self.at.filter(|at| self.asked.is_none_or(|(_, of)| (of - at).abs() > FRAME / 2.0))
    }

    pub fn is_due(&self) -> bool {
        self.due().is_some()
    }

    /// A picture came; true if it is the one waited for.
    pub fn put(&mut self, turn: u64, px: Pixels, size: (u32, u32)) -> bool {
        let ours = self.asked.is_some_and(|a| a.0 == turn);
        if ours {
            (self.waits, self.frame) = (None, Some((px, size)));
        }
        ours
    }
}

impl Panel {
    /// The place whose picture is shown: what is done to it is done there.
    pub fn looked_at(&self) -> f64 {
        self.skim.at.unwrap_or(self.place())
    }
}

impl AppState {
    /// The pointer moved to `x` and holds nothing.
    pub(super) fn skim(&mut self, x: f64) {
        let over = self.hit_at().and_then(|h| if let Target::Clip(act) = h.target { Some((act, h.track)) } else { None });
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let on_it = over.filter(|o| nav::is_timeline(o.0) && !matches!(o.0, Act::Roll | Act::RollEnd(_)));
        let at = on_it.filter(|_| !p.playing && !p.listens() && p.ext.target() > 0.0).map(|(_, track)| p.second(track, x));
        if p.skim.to(at) {
            self.dirty_xlip();
        }
    }

    /// The pointer is over something else now, or left.
    pub(in crate::app) fn skim_left(&mut self) {
        let on_it = matches!(self.drop_hover_target, Some(Target::Clip(act)) if nav::is_timeline(act));
        if let Some(p) = self.xlip.panel.as_mut().filter(|_| !on_it) {
            p.skim.leave();
        }
    }

    /// Per frame: asks for the picture under the pointer, one at a time, and
    /// never while another is waited for.
    pub(super) fn skim_on(&mut self) {
        let (Some(p), Some(w)) = (self.xlip.panel.as_mut(), self.xlip.worker.as_ref()) else { return };
        let waits = [p.seeking, p.skim.waits].into_iter().flatten().any(|asked| asked.elapsed() <= SEEK_WAIT);
        let Some(at) = p.skim.due().filter(|_| p.seek.is_none() && !waits) else { return };
        let Some(what) = p.to_play(at) else { return };
        let turn = w.play(what, true);
        (p.skim.asked, p.skim.waits) = (Some((turn, at)), Some(Instant::now()));
    }

    /// Two parts of one at the picture shown, or one again.
    pub(super) fn split_here(&mut self) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let Some(of) = p.source() else { return };
        let edit = p.edit(&of);
        let at = p.on_beat(&edit, p.looked_at());
        if matches!(p.pick, Pick::Part(..) | Pick::Parts(_) | Pick::Cut(_)) {
            p.pick = Pick::Nothing;
        }
        match edit.split_at(at) {
            Some(k) => {
                p.change(|e, _| {
                    e.cuts.remove(k);
                });
                // Its sides may have faded into each other.
                self.replay();
            }
            None => p.change(|e, _| {
                e.split(at);
            }),
        }
        if self.xlip.panel.as_ref().is_some_and(|p| p.edit(&of) == edit) {
            self.xlip_note("There is nothing to split here");
        }
    }

    /// What plays goes on as the clip is to be now.
    pub(super) fn replay(&mut self) {
        if self.xlip.panel.as_ref().is_some_and(|p| p.playing) {
            self.play();
        }
    }

    /// Takes out what is picked on the timeline.
    pub(super) fn take_away(&mut self) {
        let Some(p) = self.xlip.panel.as_ref() else { return };
        let split = |k: usize| p.source().is_some_and(|of| p.edit(&of).cuts.get(k).is_some_and(|c| c.is_split()));
        match p.pick {
            Pick::Block(..) => self.xlip_act(Act::BlockGone),
            Pick::Part(..) | Pick::Parts(_) => self.xlip_act(Act::CutOut),
            Pick::Cut(k) if split(k) => self.xlip_act(Act::PutBack(k as u8)),
            Pick::Cut(_) => self.xlip_note("That is cut out already"),
            _ => self.xlip_note("Click a part first, or drag over one"),
        }
    }

    /// Goes to the next edge of a part, or the one before.
    pub(super) fn go_to_edge(&mut self, next: bool) {
        let Some(p) = self.xlip.panel.as_ref() else { return };
        let Some(of) = p.source() else { return };
        let edit = p.edit(&of);
        let (at, mut edges) = (p.place(), edit.edges());
        edges.extend(Sort::ALL.into_iter().flat_map(|s| s.spans(&edit)).flat_map(|(a, b)| [a, b]));
        edges.sort_by(f64::total_cmp);
        let there = match next {
            true => edges.into_iter().find(|e| *e > at + FRAME / 2.0),
            false => edges.into_iter().rev().find(|e| *e < at - FRAME / 2.0),
        };
        if let Some(at) = there {
            self.go_to(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, drawn, edit_of, hit, OF};
    use super::*;

    fn editing() -> AppState {
        let mut app = app(1);
        app.xlip_act(Tab::Edit.act());
        app
    }

    /// The same on a monitor, and with something that plays.
    fn on_a_monitor() -> AppState {
        let mut app = editing();
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        app.outs.push(Out::new(<wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade())));
        app.xlip.worker = Worker::spawn();
        app
    }

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    fn key(app: &mut AppState, name: &str) {
        app.xlip_key(Key::Text(name.into()));
    }

    /// The pointer comes to a share of what `act` is on.
    fn point(app: &mut AppState, act: Act, share: f64) {
        let on = hit(app, act);
        let (out, kind) = (0, Kind::Xlip);
        let (x, y) = (on.track.x as f64 + on.track.w as f64 * share, on.area.y as f64 + 1.0);
        app.outs[0].drop_mut(Kind::Xlip).hits = drawn(app, 1600);
        app.pointer = Some(Ptr { out, kind, x, y });
        app.on_motion(x, y);
    }

    #[test]
    fn a_clip_is_split_and_a_part_of_it_goes_with_a_click_and_a_key() {
        let mut app = editing();
        for at in [10.0, 20.0] {
            panel(&mut app).at = at;
            key(&mut app, "b");
        }
        let strip = hit(&app, Act::Strip);
        let x = |t: f64| strip.track.x as f64 + strip.track.w as f64 * t / OF.length;
        app.xlip_press(strip, x(15.0), 5.0);
        app.xlip_release();
        assert_eq!(panel(&mut app).mark(), Some((10.0, 20.0)));
        app.xlip_key(Key::Delete);
        assert_eq!(edit_of(&app).kept(), [(0.0, 10.0), (20.0, 30.0)]);
        // Pressed again it asks for nothing, least of all for the file.
        app.xlip_key(Key::Delete);
        app.xlip_key(Key::Escape);
        app.xlip_key(Key::Delete);
        assert!(panel(&mut app).ask.is_none() && edit_of(&app).cuts.len() == 1);
        app.xlip_key(Key::Undo);
        assert_eq!((edit_of(&app).cuts.len(), edit_of(&app).length()), (2, OF.length));
    }

    #[test]
    fn split_twice_at_one_place_it_is_one_part_again() {
        let mut app = editing();
        panel(&mut app).at = 10.0;
        app.xlip_act(Act::Split);
        assert_eq!(edit_of(&app).cuts.len(), 1);
        app.xlip_act(Act::Split);
        assert_eq!(edit_of(&app), Edit::none(&OF));
        panel(&mut app).at = 0.0;
        app.xlip_act(Act::Split);
        assert_eq!(panel(&mut app).note, "There is nothing to split here");
    }

    #[test]
    fn a_split_is_picked_and_its_sides_fade_into_each_other() {
        let mut app = editing();
        panel(&mut app).at = 10.0;
        key(&mut app, "b");
        let split = hit(&app, Act::Seam(0));
        app.xlip_press(split, split.area.x as f64 + 5.0, 5.0);
        app.xlip_release();
        app.xlip_act(Act::Way(1));
        assert!((edit_of(&app).length() - 29.5).abs() < 1e-9);
        app.xlip_key(Key::Delete);
        assert_eq!(edit_of(&app), Edit::none(&OF));
    }

    #[test]
    fn up_and_down_go_from_edge_to_edge() {
        let mut app = editing();
        panel(&mut app).change(|e, of| {
            e.cut(10.0, 12.0);
            e.set_end(28.0, of);
        });
        let mut at = |key| {
            app.xlip_key(key);
            panel(&mut app).at
        };
        assert_eq!([Key::Down, Key::Down, Key::Down, Key::Down].map(&mut at), [10.0, 12.0, 28.0, 28.0]);
        assert_eq!([Key::Up, Key::Up, Key::Up, Key::Up].map(&mut at), [12.0, 10.0, 0.0, 0.0]);
    }

    #[test]
    fn the_picture_under_the_pointer_is_looked_at_without_going_there() {
        let mut app = on_a_monitor();
        panel(&mut app).seek = None;
        point(&mut app, Act::Strip, 0.5);
        app.skim_on();
        let p = panel(&mut app);
        let (turn, there) = p.skim.asked.unwrap();
        assert!((there - 15.0).abs() < 0.05 && p.at == 0.0 && p.skim.frame().is_none());
        // One at a time: the next is asked for once that has come.
        point(&mut app, Act::Strip, 0.6);
        app.skim_on();
        assert_eq!(panel(&mut app).skim.asked.unwrap().0, turn);
        let px: Pixels = Arc::new(vec![0; 4]);
        app.on_shown(Done::Frame { turn, at: 15.0, px: px.clone() });
        assert!(panel(&mut app).skim.frame().is_some() && panel(&mut app).frame.is_none());
        app.skim_on();
        assert!(panel(&mut app).skim.asked.unwrap().0 > turn);
        // What is done is done to what is seen.
        key(&mut app, "b");
        assert!((edit_of(&app).cuts[0].from - 18.0).abs() < 0.05);
        app.xlip_key(Key::Right);
        assert!(panel(&mut app).skim.at().is_none() && panel(&mut app).at < 0.02);
    }

    #[test]
    fn beside_the_timeline_and_while_it_plays_nothing_is_looked_at() {
        let mut app = on_a_monitor();
        point(&mut app, Act::Strip, 0.5);
        assert!(panel(&mut app).skim.at().is_some());
        point(&mut app, Act::Player, 0.5);
        assert!(panel(&mut app).skim.at().is_none());
        point(&mut app, Act::Strip, 0.5);
        app.set_drop_hover_target(None);
        assert!(panel(&mut app).skim.at().is_none());
        app.play();
        point(&mut app, Act::Strip, 0.5);
        assert!(panel(&mut app).skim.at().is_none());
    }

    /// The player is one: a picture would end the song.
    #[test]
    fn while_a_song_is_listened_to_nothing_is_looked_at() {
        let mut app = on_a_monitor();
        app.xlip_act(Act::AddMusic);
        let turn = panel(&mut app).turn;
        panel(&mut app).choosing.as_mut().unwrap().listened("/m/a.mp3", turn);
        assert!(panel(&mut app).listens());
        point(&mut app, Act::Strip, 0.5);
        assert!(panel(&mut app).skim.at().is_none());
        // Something else is played or shown since.
        panel(&mut app).turn += 1;
        point(&mut app, Act::Strip, 0.6);
        assert!(!panel(&mut app).listens() && panel(&mut app).skim.at().is_some());
    }
}
