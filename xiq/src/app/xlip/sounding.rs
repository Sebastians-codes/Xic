//! The sound of the open clip on the soundboard, without its pictures: as it was
//! edited, and only of what is picked if something is. The board opens with it
//! and asks for its key; once that is closed, xlip is there again.

use super::mixer::Picked;
use super::*;
use crate::services::xsboard::take::{Clip, Of};

impl Panel {
    /// What the board is to have, and what that is called; `None` if nothing
    /// is heard in it.
    pub(super) fn sounding(&self) -> Option<(Clip, String)> {
        let (path, of) = (self.own()?.0, self.source()?);
        let all = self.edit(&of).asked();
        let mut name = view::title(self.path()?).0;
        let edit = match self.pick {
            Pick::Part(..) | Pick::Parts(_) => all.only(&self.spans(), &of),
            Pick::Sound(Picked { track, from, to }) => {
                let mut one = all.only(&[(from, to)], &of);
                one.hear_only(Some(track), None);
                one
            }
            Pick::Track(track) => {
                let mut one = all;
                one.hear_only(Some(track), None);
                one
            }
            Pick::Block(Sort::Songs, k) => {
                let song = all.songs.get(k)?;
                name = song.name();
                let mut one = all.only(&[(song.from, song.to)], &of);
                one.hear_only(None, Some(k));
                one
            }
            _ => all,
        };
        edit.sounds().then_some((Clip { path, of, edit }, name))
    }
}

impl AppState {
    /// What the board takes of the file at `path`, and what that is called: of
    /// a clip that was edited in xlip, open or not, what that came to.
    pub(in crate::app) fn sound_of(&self, path: &Path) -> (Of, String) {
        let panel = self.xlip.panel.as_ref();
        let works = panel.map_or(&self.xlip.works, |p| &p.works);
        let edited = || {
            let edit = works.edits.get(path)?.asked();
            let found = panel.and_then(|p| Some(&p.found.get(path)?.as_ref()?.0));
            let of = edit.together(found.or(works.was(path))?);
            Some(Of::Clip(Box::new(Clip { path: path.into(), of, edit })))
        };
        (edited().unwrap_or_else(|| Of::File(path.into())), view::title(path).0)
    }

    pub(super) fn sound_to_board(&mut self) {
        let Some(p) = self.xlip.panel.as_ref() else { return };
        match p.sounding() {
            Some((clip, name)) => self.sound_to_xsboard(p.out, Of::Clip(Box::new(clip)), &name),
            None => self.xlip_note("There is nothing to be heard in it"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::several::Many;
    use super::super::tests::mixing;
    use super::*;

    /// With a cut from 20 to 21, half of it at another speed, a second track
    /// that is heard, and music from 3 on.
    fn edited() -> AppState {
        let (mut app, of) = mixing(2);
        assert_eq!(of.length, 30.0);
        app.xlip_act(Tab::Edit.act());
        panel(&mut app).change(|e, of| {
            e.cut(20.0, 21.0);
            e.split(9.0);
            e.pace(12.0, 14.0, 0.5);
            (e.opens, e.closes) = (5, 5);
            e.add_song(Path::new("/m/Night Drive.mp3"), 200.0, 3.0, of);
        });
        app
    }

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    #[test]
    fn all_of_it_goes_as_it_was_edited_or_only_what_is_picked() {
        let mut app = edited();
        let p = panel(&mut app);
        let clip = p.source().unwrap();
        let all = p.edit(&clip).asked();
        let mut of = |pick| {
            p.pick = pick;
            p.sounding().unwrap()
        };
        for pick in [Pick::Nothing, Pick::Cut(0), Pick::Frame] {
            assert_eq!(of(pick).0.edit, all, "{pick:?}");
        }
        let (part, name) = of(Pick::Part(9.0, 20.0));
        assert_eq!((part.edit.start, part.edit.end, part.edit.opens, part.edit.closes), (9.0, 20.0, 0, 0));
        assert!(part.edit.paces == all.paces && part.edit.songs == all.songs && !name.contains("Night"));
        // The first and the last of five.
        let parts = of(Pick::Parts(Many::of([0, 4]))).0.edit;
        assert_eq!(parts.kept(), [(0.0, 9.0), (21.0, 30.0)]);
        let sound = of(Pick::Sound(Picked { track: 1, from: 4.0, to: 6.0 })).0.edit;
        assert_eq!((sound.kept(), sound.voices.iter().map(|v| v.on).collect::<Vec<_>>()), (vec![(4.0, 6.0)], vec![false, true]));
        let track = of(Pick::Track(1)).0.edit;
        assert_eq!((track.kept(), track.songs.len(), track.voices[0].on), (all.kept(), 0, false));
        let (song, name) = of(Pick::Block(Sort::Songs, 0));
        assert_eq!((name.as_str(), song.edit.start, song.edit.songs.len()), ("Night Drive", 3.0, 1));
        assert!(song.edit.voices.iter().all(|v| !v.on));
        // The clip itself stays as it is.
        assert_eq!(p.edit(&clip).asked(), all);
    }

    #[test]
    fn the_board_opens_for_it_where_xlip_is_and_silence_does_not_go() {
        let mut app = edited();
        let (socket, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        let backend = wayland_client::backend::Backend::connect(socket).unwrap();
        app.outs.push(Out::new(<wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade())));
        app.xlip_key(Key::Text("k".into()));
        assert_eq!(app.xsboard.out(), Some(0));
        app.close_xsboard();
        panel(&mut app).change(|e, _| {
            e.songs.clear();
            e.voices.iter_mut().for_each(|v| v.on = false);
        });
        app.xlip_act(Act::Board);
        assert!(!app.xsboard.is_open() && panel(&mut app).note.contains("nothing"));
    }
    /// Found among the user's files a clip is the edited one, too, whether
    /// xlip is open or was.
    #[test]
    fn a_clip_taken_from_its_file_is_as_it_was_edited() {
        let mut app = edited();
        let (path, all) = {
            let p = panel(&mut app);
            let of = p.source().unwrap();
            (p.path().unwrap().clone(), p.edit(&of).asked())
        };
        let taken = |app: &AppState| match app.sound_of(&path) {
            (Of::Clip(clip), name) => (*clip, name),
            other => panic!("{other:?}"),
        };
        let open = taken(&app);
        assert_eq!((open.0.path.as_path(), &open.0.edit, open.0.of.tracks.len(), open.1.as_str()), (path.as_path(), &all, 2, "Overwatch"));
        let mut p = app.xlip.panel.take().unwrap();
        let found = &p.found;
        p.works.know(|path| Some(found.get(path)?.as_ref()?.0.clone()));
        app.xlip.works = p.works;
        assert_eq!(taken(&app), open);
        // Any other file is what it is.
        for (file, name) in [("/c/Overwatch 2026-12-24 09-05-02.mp4", "Overwatch"), ("/m/Air horn.mp3", "Air horn")] {
            assert_eq!(app.sound_of(Path::new(file)), (Of::File(file.into()), name.into()));
        }
    }
}
