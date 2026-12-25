//! Putting a sound on the board: found among the user's files and listened to,
//! or of a clip in xlip, and taken as a file of the board's own. The next key pressed is its key.

use super::*;
use crate::app::files::Pressed;
use crate::services::xsboard::take::{Of, Taken, MOST};

/// What the button does that is pressed on one of the files.
pub(super) fn act(pressed: Pressed) -> Act {
    match pressed {
        Pressed::Cancel => Act::NoAdding,
        Pressed::Listen(k) => Act::Listen(k),
        Pressed::Take(k) => Act::Take(k),
    }
}

/// What a sound out of what is called `name` is called.
fn called(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(LETTERS).collect()
}

impl Xsboard {
    /// Has the worker take what is heard in `of`, which nothing else is waited
    /// for from then on.
    fn take(&mut self, of: Of, name: &str) {
        let (Some(p), Some(w), Some(dir)) = (self.panel.as_mut(), &self.worker, &self.dir) else { return };
        self.last = self.board.free(dir, self.last);
        p.taking = Some(self.last);
        w.take(self.last, called(name), of, file(dir, self.last));
    }

    /// The sound `id` was taken, or could not be.
    pub(super) fn taken(&mut self, id: u32, name: String, sound: Result<Taken, String>) {
        let Some(dir) = self.dir.clone() else { return };
        if self.panel.as_mut().and_then(|p| p.taking.take_if(|t| *t == id)).is_none() {
            // Something else was done meanwhile.
            let _ = std::fs::remove_file(file(&dir, id));
            return;
        }
        let Taken { length, from, to, level } = match sound {
            Ok(taken) => taken,
            Err(e) => {
                self.note(e);
                return self.panel.iter_mut().filter_map(|p| p.adding.as_mut()).for_each(|a| a.asked = None);
            }
        };
        self.board.pads.push(Pad { id, name, key: None, volume: 100, length, from, to, level, again: Again::default() });
        self.keep();
        self.engine.stop(Some(LISTENED));
        if let Some(w) = &self.worker {
            w.waves(vec![(id, file(&dir, id))]);
        }
        if let Some(p) = self.panel.as_mut() {
            (p.adding, p.picked, p.keying) = (None, Some(id), Some(For::Pad(id)));
        }
        self.note("Press the key it is to have");
    }
}

impl AppState {
    /// What is heard in `of`, called `name`, is put on the board: opened for
    /// that on monitor `out`, where the user is, to be given a key.
    pub(in crate::app) fn sound_to_xsboard(&mut self, out: usize, of: Of, name: &str) {
        if self.xsboard.panel.as_ref().is_some_and(|p| p.out != out) {
            self.close_xsboard();
            (self.xsboard.panel, self.xsboard.worker) = (None, None);
        }
        match self.xsboard.panel.as_mut() {
            Some(p) => {
                (p.away, p.adding, p.asks) = (false, None, false);
                p.ext.to(1.0);
            }
            None => self.toggle_xsboard(out),
        }
        self.xsboard.take(of, name);
        self.xsboard.note(format!("Taking the sound of \u{201c}{}\u{201d}\u{2026}", called(name)));
        self.dirty_xsboard();
    }

    pub(super) fn adding_act(&mut self, act: Act) {
        let Xsboard { panel, worker, engine, .. } = &mut self.xsboard;
        let Some(p) = panel.as_mut() else { return };
        match act {
            Act::Add => {
                p.adding = Some(Files::default());
                if let Some(w) = worker {
                    w.files();
                }
            }
            Act::NoAdding => {
                (p.adding, p.taking) = (None, None);
                engine.stop(Some(LISTENED));
            }
            Act::Listen(k) => {
                let Some(files) = p.adding.as_mut() else { return };
                let was = p.listened.take_if(|_| engine.heard().iter().any(|h| h.id == LISTENED));
                engine.stop(Some(LISTENED));
                if let Some(path) = files.choose(k).filter(|path| was.as_ref() != Some(path)) {
                    p.listened = Some(path.clone());
                    let of = self.sound_of(&path).0;
                    self.xsboard.engine.listen(LISTENED, &of, MOST as f64);
                }
            }
            Act::Take(k) => {
                let Some(files) = p.adding.as_mut().filter(|a| a.asked.is_none()) else { return };
                if let Some(path) = files.choose(k) {
                    files.asked = Some(path.clone());
                    let (of, name) = self.sound_of(&path);
                    self.xsboard.take(of, &name);
                }
            }
            _ => {}
        }
    }

    /// The keys while a sound is chosen; true if one is.
    pub(super) fn adding_sound_key(&mut self, key: &Key) -> bool {
        let Some(files) = self.xsboard.panel.as_mut().and_then(|p| p.adding.as_mut()) else { return false };
        if let Some(pressed) = files.key(key) {
            self.xsboard_act(act(pressed));
        }
        true
    }
}
