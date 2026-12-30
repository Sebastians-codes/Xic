//! The keys of the soundboard: which play its sounds, wherever the user is, and
//! those of its window.

use super::*;
use crate::app::xlip::key_name;

/// How long xic has to take a new key.
const KEY_WAIT: Duration = Duration::from_millis(600);
/// What xic calls the keys that are ours, and those that are xlip's.
const OURS: &str = "shell-keys";
const BINDS: &str = "binds";
const XLIPS: [&str; 3] = ["clip-key", "record-key", "sound-key"];

/// What a key is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum For {
    Pad(u32),
    /// To stop all that is heard.
    Stop,
}

/// A key that xic was asked for: it is only kept once it took it.
pub struct Trying {
    what: For,
    key: String,
    board: Board,
    pub(super) since: Instant,
}

/// `board` with `key` for that, and for nothing else; whose it was.
fn given(board: &Board, what: For, key: &str) -> (Board, Option<String>) {
    let mut new = board.clone();
    let mut was = None;
    for pad in &mut new.pads {
        if pad.key.as_deref() == Some(key) {
            was = (what != For::Pad(pad.id)).then(|| pad.name.clone());
            pad.key = None;
        }
        if what == For::Pad(pad.id) {
            pad.key = Some(key.into());
        }
    }
    if new.stop.as_deref() == Some(key) || what == For::Stop {
        new.stop = (what == For::Stop).then(|| key.into());
    }
    new.on = true;
    (new, was)
}

impl Xsboard {
    /// The keys there are, each with which sound it plays, or none if it
    /// stops them, and what that is called.
    pub(in crate::app) fn keyed(&self) -> Vec<(Option<u32>, String, String)> {
        let pads = self.board.pads.iter().filter_map(|p| Some((Some(p.id), p.key.clone()?, p.name.clone())));
        let stop = self.board.stop.iter().map(|key| (None, key.clone(), "Stop all sounds".to_string()));
        pads.chain(stop).filter(|_| self.board.on).collect()
    }

    /// The next key is one of its own.
    pub(in crate::app) fn is_keying(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.keying.is_some())
    }
}

impl AppState {
    fn board_setting(&self, name: &str) -> Option<&str> {
        let settings = self.backend.as_ref()?.settings();
        settings.iter().find(|s| s.name == name).map(|s| s.value.as_str())
    }

    /// The keys of `board` as xic is asked for them: without those that the
    /// user has do something else, for one of which it would refuse them all.
    fn board_keys(&self, board: &Board) -> String {
        let keys = board.keys();
        let free: Vec<&str> = keys.split(' ').filter(|key| !self.is_bound(key)).collect();
        if free.is_empty() { "none".into() } else { free.join(" ") }
    }

    /// The user has that key do something of xic's, or start a command.
    fn is_bound(&self, key: &str) -> bool {
        let binds = self.board_setting(BINDS).unwrap_or_default();
        binds.split(' ').filter_map(|b| b.split_once('=')).any(|(bound, does)| bound == key && does != "none")
    }

    /// Has xic give us the board's keys, if it does not; each list it does not
    /// take is only asked for once, and again after other keys changed.
    fn give_keys(&mut self) {
        if self.xsboard.trying.is_some() {
            return;
        }
        let wanted = self.board_keys(&self.xsboard.board);
        let asked = (wanted.clone(), self.board_setting(BINDS).unwrap_or_default().to_string());
        match self.board_setting(OURS) {
            None => {}
            Some(now) if now == wanted => self.xsboard.given = None,
            Some(_) if self.xsboard.given.as_ref() == Some(&asked) => {}
            Some(_) => {
                self.backend.iter().for_each(|b| b.set_setting(OURS, &wanted));
                self.xsboard.given = Some(asked);
            }
        }
    }

    /// These sounds have those keys now, or none: chosen on the page of all
    /// shortcuts, which knows what else has one.
    pub(in crate::app) fn xsboard_take(&mut self, keys: &[(Option<u32>, Option<String>)]) {
        let board = &mut self.xsboard.board;
        for (id, key) in keys {
            match id {
                Some(id) => board.pad_mut(*id).into_iter().for_each(|p| p.key = key.clone()),
                None => board.stop = key.clone(),
            }
        }
        self.board_changed();
        self.dirty_xsboard();
    }

    /// Something of the board is another now, its keys maybe.
    pub(super) fn board_changed(&mut self) {
        self.xsboard.keep();
        self.give_keys();
    }

    /// xic said something: its settings may be others.
    pub(in crate::app) fn xsboard_heard(&mut self) {
        self.wait_for_board_key();
        self.give_keys();
    }

    /// One of our keys was pressed, wherever the user is.
    pub(crate) fn xsboard_pressed(&mut self, key: &str) {
        // One that is ours already never comes as a key of the keyboard.
        if let Some(what) = self.xsboard.panel.as_mut().and_then(|p| p.keying.take()) {
            return self.try_key(what, key.into());
        }
        let board = &self.xsboard.board;
        if board.stop.as_deref() == Some(key) {
            self.xsboard.engine.stop(None);
        } else if let Some(id) = board.pads.iter().find(|p| p.key.as_deref() == Some(key)).map(|p| p.id) {
            self.xsboard.play(id);
        }
        self.dirty_xsboard();
    }

    /// While a key is being chosen, the next one is it.
    pub(crate) fn xsboard_key_raw(&mut self, code: u32) -> bool {
        let Some(what) = self.xsboard.panel.as_ref().filter(|_| self.xsboard_has_keys()).and_then(|p| p.keying) else { return false };
        // Nothing for Shift, Ctrl and the like alone: the key is still to come.
        let Some(combo) = self.keyboard.bind_combo(code) else { return true };
        const ESCAPE: u32 = 1;
        if let Some(p) = self.xsboard.panel.as_mut() {
            p.keying = None;
            p.note.clear();
        }
        if code != ESCAPE {
            let held = combo.rsplit_once('+').map_or(String::new(), |(held, _)| format!("{held}+"));
            match key_name(code) {
                Some(key) => self.try_key(what, format!("{held}{key}")),
                None => self.xsboard.note("That key cannot be used"),
            }
        }
        self.dirty_xsboard();
        true
    }

    pub(super) fn try_key(&mut self, what: For, key: String) {
        self.dirty_xsboard();
        if self.board_setting(OURS).is_none() {
            return self.xsboard.note("Keys need xic. Anywhere else, have a key run: xiq xsboard play NAME");
        }
        if XLIPS.iter().any(|name| self.board_setting(name) == Some(&key)) {
            return self.xsboard.note(format!("{key} is a key of xlip: take another one"));
        }
        if self.is_bound(&key) {
            return self.xsboard.note(format!("{key} is a shortcut of yours: take another one"));
        }
        let board = given(&self.xsboard.board, what, &key).0;
        if let Some(b) = &self.backend {
            b.set_setting(OURS, &self.board_keys(&board));
        }
        self.xsboard.trying = Some(Trying { what, key, board, since: Instant::now() });
        self.wait_for_board_key();
    }

    /// Keeps the key xic was asked for once it took it, or says it did not.
    pub(super) fn wait_for_board_key(&mut self) {
        let Some(trying) = &self.xsboard.trying else { return };
        let taken = self.board_setting(OURS) == Some(&self.board_keys(&trying.board));
        if !taken && trying.since.elapsed() <= KEY_WAIT {
            return;
        }
        let Some(Trying { what, key, .. }) = self.xsboard.trying.take() else { return };
        if taken {
            // (Its other keys may have been changed since.)
            let (board, was) = given(&self.xsboard.board, what, &key);
            self.xsboard.board = board;
            let name = if let For::Pad(id) = what { self.xsboard.board.pad(id).map(|p| p.name.clone()) } else { None };
            let does = name.map_or("stops all sounds".into(), |n| format!("plays \u{201c}{n}\u{201d}"));
            let was = was.map_or(String::new(), |n| format!(", and no longer \u{201c}{n}\u{201d}"));
            self.xsboard.note(format!("{key} {does}{was}"));
        } else {
            self.xsboard.note(format!("{key} is in use, or needed for typing: take one of the number pad, an F key, or add Alt or Ctrl"));
        }
        self.board_changed();
        self.dirty_xsboard();
    }

    pub(in crate::app) fn xsboard_key(&mut self, key: Key) {
        if self.naming_key(&key) || self.adding_sound_key(&key) {
            return self.dirty_xsboard();
        }
        let Some(p) = self.xsboard.panel.as_mut() else { return };
        let (asks, picked) = (p.asks, p.picked);
        match key {
            Key::Escape if asks => self.xsboard_act(Act::No),
            Key::Escape => self.close_xsboard(),
            Key::Enter if asks => self.xsboard_act(Act::Yes),
            Key::Enter => picked.into_iter().for_each(|id| self.xsboard_act(Act::Play(id))),
            Key::Delete => self.xsboard_act(Act::Delete),
            Key::Left => self.next_sound(-1),
            Key::Right => self.next_sound(1),
            Key::Up | Key::Down => {
                let row = self.board_shape().map_or(1, |s| Grid::new(s.grid.w, 0).cols) as isize;
                self.next_sound(if key == Key::Up { -row } else { row });
            }
            Key::Text(t) => match t.to_lowercase().as_str() {
                " " => self.xsboard_act(Act::Alone),
                "a" => self.xsboard_act(Act::Add),
                "k" => self.xsboard_act(Act::Key),
                "r" => self.xsboard_act(Act::Name),
                "s" => self.xsboard_act(Act::StopAll),
                _ => {}
            },
            _ => {}
        }
    }

    /// The keys while a name is typed; true if one is.
    fn naming_key(&mut self, key: &Key) -> bool {
        let Some(name) = self.xsboard.panel.as_mut().and_then(|p| p.naming.as_mut()) else { return false };
        match key {
            Key::Text(t) if name.chars().count() + t.chars().count() <= LETTERS => name.push_str(t),
            Key::Backspace => drop(name.pop()),
            Key::BackWord | Key::BackAll => name.clear(),
            Key::Enter => self.xsboard.name(),
            Key::Escape => self.xsboard.panel.iter_mut().for_each(|p| p.naming = None),
            _ => {}
        }
        true
    }

    fn next_sound(&mut self, by: isize) {
        let pads = &self.xsboard.board.pads;
        let now = self.xsboard.panel.as_ref().and_then(|p| pads.iter().position(|q| Some(q.id) == p.picked));
        let to = now.map_or(Some(0), |n| n.checked_add_signed(by));
        if let Some(id) = to.and_then(|to| pads.get(to)).map(|p| p.id) {
            self.xsboard_act(Act::Pick(id));
        }
    }
}
