//! What is picked in the editor: one thing at a time, wherever on the timeline
//! it is. The column beside the player says what can be done to it.

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Pick {
    /// Nothing: what is done is done to all of the clip.
    #[default]
    Nothing,
    /// From there to there of the clip.
    Part(f64, f64),
    /// What was cut out, or where two parts meet.
    Cut(usize),
    /// One of those on a lane.
    Block(Sort, usize),
    /// A part of a track's lane, or all of the track.
    Sound(Picked),
    Track(usize),
    /// What of the picture is seen.
    Frame,
}

impl Panel {
    pub(super) fn mark(&self) -> Option<(f64, f64)> {
        if let Pick::Part(a, b) = self.pick { Some((a, b)) } else { None }
    }

    /// Whether it is that part which is picked.
    pub(super) fn marks(&self, (a, b): (f64, f64)) -> bool {
        self.mark().is_some_and(|m| (m.0 - a).abs() < 1e-6 && (m.1 - b).abs() < 1e-6)
    }

    pub(super) fn cut(&self) -> Option<usize> {
        if let Pick::Cut(k) = self.pick { Some(k) } else { None }
    }

    /// The one of `sort` that is picked.
    pub(super) fn block(&self, sort: Sort) -> Option<usize> {
        match self.pick {
            Pick::Block(of, k) if of == sort => Some(k),
            _ => None,
        }
    }

    pub(super) fn part(&self) -> Option<Picked> {
        if let Pick::Sound(q) = self.pick { Some(q) } else { None }
    }

    /// The track the keys are for: they mix while one is picked.
    pub(super) fn track(&self) -> Option<usize> {
        match self.pick {
            Pick::Track(k) => Some(k),
            Pick::Sound(q) => Some(q.track),
            _ => None,
        }
    }

    /// The track is switched or its slider pulled: that one is picked from
    /// then on, or still a part of it, so that the keys go on with it.
    pub(super) fn touch_track(&mut self, k: u8) {
        if self.tab == Tab::Edit && self.track() != Some(k as usize) {
            self.pick = Pick::Track(k as usize);
        }
    }

    /// Whether what is picked is heard: the arrow keys are how loud it is.
    pub(super) fn mixes(&self) -> bool {
        self.tab == Tab::Edit && !self.large && (self.track().is_some() || self.block(Sort::Songs).is_some())
    }

    /// All of the picture is shown, with the frame on it.
    pub(super) fn frames(&self) -> bool {
        self.tab == Tab::Edit && !self.large && matches!(self.pick, Pick::Frame | Pick::Block(Sort::Zooms, _))
    }
}

impl AppState {
    /// The end of whatever the user did. What is picked may have changed: with
    /// the frame on it the player shows other pictures.
    pub(super) fn picked(&mut self) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        p.keep_works();
        if p.framing != p.frames() {
            p.framing = !p.framing;
            self.fit_player();
        }
    }
}

/// Whether that is about something on the timeline or the picture: how large
/// the copy is to be makes way for it.
pub fn is_about_a_pick(act: Act) -> bool {
    nav::is_timeline(act) && !matches!(act, Act::Ruler | Act::Roll | Act::RollEnd(_))
        || matches!(act, Act::Title(_) | Act::TitleCorner(_) | Act::Track(_) | Act::Voice(_) | Act::Volume(_) | Act::Level(_) | Act::AddText | Act::AddZoom | Act::AddMusic | Act::Crop)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, drawn, edit_of, hit, mixing, pull, OF};
    use super::*;

    /// With a text from 3, music from 5 and something closer from 8.
    fn editing() -> AppState {
        let mut app = app(2);
        app.xlip_act(Tab::Edit.act());
        panel(&mut app).change(|e, of| {
            e.texts.push(Text { from: 3.0, to: 6.0, ..Text::default() });
            e.add_song(Path::new("/m/a.mp3"), 9.0, 5.0, of);
            e.zooms.push(Zoom { from: 8.0, to: 12.0, ..Zoom::default() });
        });
        app
    }

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    fn click(app: &mut AppState, act: Act) {
        let on = hit(app, act);
        app.xlip_press(on, on.area.x as f64 + on.area.w as f64 / 2.0, on.area.y as f64 + 2.0);
        app.xlip_release();
    }

    #[test]
    fn one_thing_is_picked_at_a_time_and_shown_beside_the_player() {
        let mut app = editing();
        let beside = |app: &AppState, act: Act| drawn(app, 1600).iter().any(|h| h.target == Target::Clip(act));
        assert!(beside(&app, Act::Crop) && !beside(&app, Act::BlockGone));
        for (act, pick, its) in [
            (Act::Block(Sort::Texts, 0), Pick::Block(Sort::Texts, 0), Act::TextLook(1)),
            (Act::Block(Sort::Songs, 0), Pick::Block(Sort::Songs, 0), Act::SongSkip(true)),
            (Act::Block(Sort::Zooms, 0), Pick::Block(Sort::Zooms, 0), Act::Ease(true)),
        ] {
            click(&mut app, act);
            assert_eq!(panel(&mut app).pick, pick);
            assert!(beside(&app, its) && !beside(&app, Act::Crop), "{pick:?}");
        }
        pull(&mut app, Act::Strip, 20.0, 25.0);
        assert!(panel(&mut app).marks((20.0, 25.0)) && beside(&app, Act::CutOut));
        // Escape lets go of it, then of the editor.
        app.xlip_key(Key::Escape);
        assert!(panel(&mut app).pick == Pick::Nothing && panel(&mut app).tab == Tab::Edit);
        app.xlip_key(Key::Escape);
        assert_eq!(panel(&mut app).tab, Tab::Clips);
    }

    #[test]
    fn how_large_the_copy_is_makes_way_for_what_is_picked() {
        let mut app = editing();
        let sizes = |app: &AppState| drawn(app, 1600).iter().any(|h| h.target == Target::Clip(Act::Size(1)));
        assert!(!sizes(&app));
        click(&mut app, Act::Share);
        assert!(sizes(&app));
        // Going somewhere on the timeline is not picking something.
        click(&mut app, Act::Ruler);
        assert!(sizes(&app));
        click(&mut app, Act::Block(Sort::Texts, 0));
        assert!(!sizes(&app));
        // Typed, it is seen as it is.
        app.xlip_key(Key::Text("8".into()));
        assert!(sizes(&app) && edit_of(&app).quality == Quality::Megabytes(8));
        app.xlip_key(Key::Escape);
        assert!(!sizes(&app) && panel(&mut app).tab == Tab::Edit);
        app.xlip_act(Act::Share);
        app.xlip_act(Act::AddZoom);
        assert!(!sizes(&app));
    }

    #[test]
    fn all_of_the_picture_is_there_only_while_a_frame_is_set() {
        let mut app = editing();
        panel(&mut app).change(|e, _| e.frame.shape = 2);
        let shown = |app: &mut AppState| panel(app).pictured(&OF).0;
        assert_eq!(shown(&mut app), 900);
        for act in [Act::Crop, Act::Block(Sort::Zooms, 0)] {
            click(&mut app, act);
            assert_eq!((shown(&mut app), panel(&mut app).framing), (2560, true), "{act:?}");
            app.xlip_key(Key::Escape);
            assert_eq!((shown(&mut app), panel(&mut app).framing), (900, false), "{act:?}");
        }
    }

    #[test]
    fn keys_open_the_editor_with_what_they_are_for() {
        let mut app = app(1);
        let press = |app: &mut AppState, key: &str| {
            app.xlip_key(Key::Text(key.into()));
            (panel(app).tab, panel(app).pick)
        };
        assert_eq!(press(&mut app, "p"), (Tab::Edit, Pick::Frame));
        assert_eq!(press(&mut app, "p"), (Tab::Edit, Pick::Nothing));
        // (There is no sound in it.)
        assert_eq!(press(&mut app, "a"), (Tab::Edit, Pick::Nothing));
        assert_eq!(panel(&mut app).note, "There is no sound in this clip");
        assert_eq!(press(&mut app, "t"), (Tab::Edit, Pick::Block(Sort::Texts, 0)));
        assert!(panel(&mut app).writing.is_some());
    }

    #[test]
    fn nothing_is_picked_that_an_undo_may_have_taken_away() {
        let mut app = editing();
        click(&mut app, Act::AddText);
        app.xlip_key(Key::Text("a".into()));
        app.xlip_key(Key::Undo);
        app.xlip_key(Key::Undo);
        let p = panel(&mut app);
        assert_eq!((p.pick, p.writing), (Pick::Nothing, None));
        assert_eq!(edit_of(&app).texts.len(), 1);
        // A text that is picked then is not written into by the next key.
        click(&mut app, Act::Block(Sort::Texts, 0));
        app.xlip_key(Key::Text("p".into()));
        assert_eq!((panel(&mut app).pick, edit_of(&app).texts[0].text.clone()), (Pick::Frame, Text::default().text));
        // The frame of the whole is always there.
        app.xlip_act(Act::Shape(2));
        app.xlip_key(Key::Undo);
        assert_eq!(panel(&mut app).pick, Pick::Frame);
    }

    /// Once the keys went on with the track that was picked before.
    #[test]
    fn a_track_that_is_switched_or_pulled_louder_is_the_one_the_keys_are_for() {
        let (mut app, of) = mixing(5);
        let on = |app: &AppState| app.xlip.panel.as_ref().unwrap().edit(&of).voices.iter().map(|v| (v.on, v.volume)).collect::<Vec<_>>();
        app.xlip_key(Key::Text("a".into()));
        assert_eq!(panel(&mut app).pick, Pick::Track(0));
        click(&mut app, Act::Voice(1));
        assert_eq!(panel(&mut app).pick, Pick::Track(1));
        app.xlip_key(Key::Down);
        app.xlip_key(Key::Text("m".into()));
        app.xlip_key(Key::Left);
        assert_eq!(on(&app)[..3], [(true, 100), (true, 100), (true, 95)]);
        for act in [Act::Volume(3), Act::Level(4)] {
            click(&mut app, act);
            assert_eq!(panel(&mut app).pick, Pick::Track(if act == Act::Level(4) { 4 } else { 3 }));
        }
        // With a part of it picked, that stays.
        let part = Pick::Sound(Picked { track: 1, from: 2.0, to: 4.0 });
        panel(&mut app).pick = part;
        click(&mut app, Act::Voice(1));
        assert_eq!(panel(&mut app).pick, part);
    }

    #[test]
    fn the_arrow_keys_are_how_loud_a_song_is_only_while_it_is_picked() {
        let mut app = editing();
        let now = |app: &mut AppState| (edit_of(app).songs[0].volume, panel(app).at > 0.0);
        let volume = now(&mut app).0;
        click(&mut app, Act::Block(Sort::Songs, 0));
        panel(&mut app).at = 0.0;
        app.xlip_key(Key::Right);
        assert_eq!(now(&mut app), (volume + 5, false));
        app.xlip_key(Key::Escape);
        app.xlip_key(Key::Right);
        assert_eq!(now(&mut app), (volume + 5, true));
    }

    #[test]
    fn one_pressed_while_an_empty_text_goes_is_still_that_one() {
        let mut app = editing();
        // Empty, and before the other two.
        app.xlip_act(Act::AddText);
        panel(&mut app).change(|e, _| {
            let new = e.texts.pop().unwrap();
            e.texts.insert(0, Text { text: String::new(), from: 20.0, to: 22.0, ..new });
        });
        (panel(&mut app).pick, panel(&mut app).writing) = (Pick::Block(Sort::Texts, 0), Some(false));
        // Its own block may be moved, though.
        click(&mut app, Act::Block(Sort::Texts, 0));
        assert!(panel(&mut app).writing.is_some() && edit_of(&app).texts.len() == 2);
        click(&mut app, Act::Block(Sort::Texts, 1));
        assert_eq!((edit_of(&app).texts.len(), edit_of(&app).texts[0].from), (1, 3.0));
        assert_eq!(panel(&mut app).pick, Pick::Block(Sort::Texts, 0));
    }
}
