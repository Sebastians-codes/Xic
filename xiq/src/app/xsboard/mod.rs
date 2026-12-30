//! The soundboard: sounds of the user's, each with a key that has everyone hear
//! it who hears the microphone. Its window stands beside what the user works
//! in, as xlip does; the keys work with it closed.

mod adding;
mod keys;
mod view;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::files::Files;
use super::stand::{Stand, Which};
use super::*;
use crate::ipc::BoardCmd;
use crate::launcher::Key;
use crate::model::BoardAct as Act;
use crate::services::xlip::song::File;
use crate::services::xsboard::play::{Engine, Heard};
use crate::services::xsboard::take::Of;
use crate::services::xsboard::store::{self, Again, Board, Pad, LOUDEST};
use crate::services::xsboard::{file, Done, Worker};
use crate::ui::anim::Tween;
use keys::{For, Trying};
use view::{Grid, Shape};

/// This close to as loud as it is, a slider is there.
const NEAR: u32 = 6;
/// A sound that is only listened to, and is not on the board.
const LISTENED: u32 = 0;
/// No name is longer.
const LETTERS: usize = 60;

/// Something is pulled along its track.
#[derive(Clone, Copy, Debug)]
struct Hold {
    act: Act,
    track: Rect,
}

/// The window.
struct Panel {
    /// The monitor it is on.
    out: usize,
    ext: Tween,
    /// How far down the sounds it is.
    pos: Tween,
    /// It gave way to another panel of ours, and comes back.
    away: bool,
    /// The sound that is shown.
    picked: Option<u32>,
    /// What it is about to be called.
    naming: Option<String>,
    /// The next key is for that.
    keying: Option<For>,
    /// It is asked whether it is to go.
    asks: bool,
    adding: Option<Files>,
    /// The sound that is waited for.
    taking: Option<u32>,
    /// The file that was listened to last.
    listened: Option<PathBuf>,
    /// What there is to say.
    note: String,
    hold: Option<Hold>,
    /// Who hears the microphone, once that is known.
    hears: Option<Vec<String>>,
    /// What was heard as it was drawn last.
    heard: Vec<Heard>,
    /// What the sounds look like.
    waves: HashMap<u32, Arc<[f32]>>,
}

impl Panel {
    fn new(out: usize, picked: Option<u32>) -> Self {
        let mut ext = Tween::new(0.0, N::UNROLL_S);
        ext.to(1.0);
        Panel {
            out,
            ext,
            pos: Tween::out_cubic(0.0, 0.25),
            away: false,
            picked,
            naming: None,
            keying: None,
            asks: false,
            adding: None,
            taking: None,
            listened: None,
            note: String::new(),
            hold: None,
            hears: None,
            heard: Vec::new(),
            waves: HashMap::new(),
        }
    }
}

/// The soundboard, its window open or not.
#[derive(Default)]
pub struct Xsboard {
    board: Board,
    /// Where it is kept.
    dir: Option<PathBuf>,
    engine: Engine,
    panel: Option<Panel>,
    worker: Option<Worker>,
    /// The number of the sound that was asked for last: the file of one given
    /// up may still be written.
    last: u32,
    /// A key xic is asked for.
    trying: Option<Trying>,
    /// The keys it was given last that it has not taken yet, and what the
    /// user's other keys were then.
    given: Option<(String, String)>,
}

impl Xsboard {
    pub fn load() -> Self {
        let dir = store::folder();
        let board = dir.as_deref().map(|dir| {
            Board::load(dir).unwrap_or_else(|| {
                eprintln!("xiq: {}: cannot be read, and is kept as board.json.broken", dir.join("board.json").display());
                let _ = std::fs::rename(dir.join("board.json"), dir.join("board.json.broken"));
                Board::default()
            })
        });
        let board = board.unwrap_or_default();
        let engine = Engine::default();
        engine.volumes(board.others, board.own);
        Xsboard { board, dir, engine, ..Default::default() }
    }

    pub fn is_open(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.ext.target() > 0.0)
    }

    /// The monitor it is, or is to be, open on.
    pub fn out(&self) -> Option<usize> {
        self.panel.as_ref().filter(|p| p.ext.target() > 0.0).map(|p| p.out)
    }

    pub fn fd(&self) -> Option<std::os::fd::RawFd> {
        self.worker.as_ref().map(|w| w.fd())
    }

    pub fn drop_worker(&mut self) {
        self.worker = None;
    }

    fn keep(&self) {
        if let Some(dir) = &self.dir {
            self.board.save(dir);
        }
    }

    fn note(&mut self, note: impl Into<String>) {
        if let Some(p) = self.panel.as_mut() {
            p.note = note.into();
        }
    }

    fn picked(&mut self) -> Option<&mut Pad> {
        self.board.pad_mut(self.panel.as_ref()?.picked?)
    }

    fn is_heard(&self, id: u32) -> bool {
        self.engine.heard().iter().any(|h| h.id == id)
    }

    /// Its key, or its button, was pressed.
    fn play(&mut self, id: u32) {
        let Some(pad) = self.board.pad(id) else { return };
        if self.is_heard(id) {
            match pad.again {
                Again::Stop => return self.engine.stop(Some(id)),
                Again::Over => self.engine.stop(Some(id)),
                Again::Both => {}
            }
        }
        self.sound(&pad.clone(), false);
    }

    fn sound(&mut self, pad: &Pad, only_own: bool) {
        let Some(dir) = &self.dir else { return };
        if let Err(e) = self.engine.play(pad, &file(dir, pad.id), only_own) {
            eprintln!("xiq: the sound \"{}\": {e}", pad.name);
            self.note(format!("The sound of \u{201c}{}\u{201d} is gone: delete it and add it again", pad.name));
        }
    }

    /// Where `x` along what is held puts it.
    fn pull(&mut self, Hold { act, track }: Hold, x: f64) {
        let share = ((x - track.x as f64) / track.w.max(1) as f64).clamp(0.0, 1.0);
        let percent = (share * LOUDEST as f64).round() as u32;
        self.loud(act, if percent.abs_diff(100) <= NEAR { 100 } else { percent });
        if let (Act::Start | Act::End, Some(pad)) = (act, self.picked()) {
            pad.cut(act == Act::Start, share * pad.length);
        }
    }

    /// How loud something is, that has a slider.
    fn how_loud(&mut self, act: Act) -> Option<&mut u32> {
        match act {
            Act::Others => Some(&mut self.board.others),
            Act::Own => Some(&mut self.board.own),
            Act::Volume => self.picked().map(|p| &mut p.volume),
            _ => None,
        }
    }

    fn loud(&mut self, act: Act, percent: u32) {
        let Some(now) = self.how_loud(act) else { return };
        *now = percent;
        self.engine.volumes(self.board.others, self.board.own);
        if let Some(pad) = self.panel.as_ref().and_then(|p| self.board.pad(p.picked?)) {
            self.engine.gain(pad);
        }
    }

    /// What was typed is its name now.
    fn name(&mut self) {
        let Some(name) = self.panel.as_mut().and_then(|p| p.naming.take()) else { return };
        let name = name.trim();
        if let Some(pad) = self.picked().filter(|_| !name.is_empty()) {
            pad.name = name.into();
            self.keep();
        }
    }

    /// The sound shown is gone, with its file; the next one is shown.
    fn delete(&mut self) {
        let Some(id) = self.panel.as_ref().and_then(|p| p.picked) else { return };
        let Some(at) = self.board.pads.iter().position(|p| p.id == id) else { return };
        self.engine.stop(Some(id));
        self.board.pads.remove(at);
        let next = self.board.pads.get(at).or(self.board.pads.last()).map(|p| p.id);
        if let Some(p) = self.panel.as_mut() {
            (p.picked, p.asks) = (next, false);
            p.waves.remove(&id);
        }
        self.keep();
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_file(file(dir, id));
        }
    }
}

impl AppState {
    /// Opens the soundboard on monitor `out`, or closes it.
    pub(super) fn toggle_xsboard(&mut self, out: usize) {
        if self.xsboard.panel.is_some() {
            return self.close_xsboard();
        }
        if out >= self.outs.len() {
            return;
        }
        let first = self.xsboard.board.pads.first().map(|p| p.id);
        self.xsboard.panel = Some(Panel::new(out, first));
        self.xsboard.worker = Worker::spawn();
        if let (Some(w), Some(dir)) = (&self.xsboard.worker, &self.xsboard.dir) {
            w.waves(self.xsboard.board.pads.iter().map(|p| (p.id, file(dir, p.id))).collect());
        }
        self.outs[out].drop_mut(Kind::Xsboard).stand = None;
        self.dirty_xsboard();
    }

    pub(super) fn close_xsboard(&mut self) {
        self.lower_xsboard(false);
    }

    /// Takes it off the screen, for good or until nothing is in its way.
    fn lower_xsboard(&mut self, away: bool) {
        self.xsboard.name();
        if let Some(p) = self.xsboard.panel.as_mut() {
            p.away = away;
            p.ext.to(0.0);
            (p.keying, p.hold, p.asks) = (None, None, false);
            self.xsboard.engine.stop(Some(LISTENED));
        }
        self.dirty_xsboard();
    }

    fn xsboard_in_the_way(&self) -> bool {
        let launcher = self.launcher.open.then_some(self.l_out).flatten();
        let mine = self.xsboard.panel.as_ref().map(|p| p.out);
        mine.is_some() && [launcher, self.settings, self.carousel.as_ref().map(|c| c.out)].contains(&mine)
    }

    /// Whether what is typed is for the soundboard.
    pub(super) fn xsboard_has_keys(&self) -> bool {
        self.xsboard.is_open() && self.keys_on.is_some_and(|id| unsid(id).1 == Kind::Xsboard)
    }

    /// The user turned to something else: the next key is not for it.
    pub(super) fn xsboard_left(&mut self) {
        if self.xsboard.panel.as_mut().is_some_and(|p| p.keying.take().is_some()) {
            self.dirty_xsboard();
        }
    }

    pub(super) fn dirty_xsboard(&mut self) {
        if let Some(o) = self.xsboard.panel.as_ref().and_then(|p| self.outs.get_mut(p.out)) {
            o.drop_mut(Kind::Xsboard).surf.change = Change::Full;
        }
    }

    /// Per frame; true while something moves.
    pub(super) fn step_xsboard(&mut self, dt: f32) -> bool {
        self.wait_for_board_key();
        let in_the_way = self.xsboard_in_the_way();
        if in_the_way && self.xsboard.is_open() {
            self.lower_xsboard(true);
        }
        let Some(p) = self.xsboard.panel.as_mut() else { return false };
        if p.away && !in_the_way {
            p.away = false;
            p.ext.to(1.0);
        }
        let mut moved = p.ext.step(dt) | p.pos.step(dt);
        if p.ext.target() == 0.0 && !p.ext.is_active() && !p.away {
            let out = p.out;
            (self.xsboard.panel, self.xsboard.worker) = (None, None);
            self.trim_due = true;
            self.outs[out].drop_mut(Kind::Xsboard).surf.change = Change::Full; // unmap
            return true;
        }
        let heard = self.xsboard.engine.heard();
        if heard != p.heard {
            p.heard = heard;
            moved = true;
        }
        if moved {
            self.dirty_xsboard();
        }
        moved
    }

    pub(super) fn xsboard_active(&self) -> bool {
        let in_the_way = self.xsboard_in_the_way();
        let turns = |p: &Panel| if in_the_way { p.ext.target() > 0.0 } else { p.away };
        let shows = |p: &Panel| p.ext.target() > 0.0 && (!p.heard.is_empty() || !self.xsboard.engine.heard().is_empty());
        let moves = |p: &Panel| turns(p) || p.ext.is_active() || p.pos.is_active() || shows(p) || (p.ext.target() == 0.0 && !p.away);
        self.xsboard.trying.is_some() || self.xsboard.panel.as_ref().is_some_and(moves)
    }

    pub(super) fn on_xsboard_readable(&mut self) {
        let Some(done) = self.xsboard.worker.as_ref().map(|w| w.done()) else { return };
        for mut done in done {
            if let Done::Files(all) = &mut done {
                let edited = |f: &&mut File| matches!(self.sound_of(&f.path).0, Of::Clip(_));
                all.iter_mut().filter(edited).for_each(|f| f.folder += ", edited");
            }
            let Some(p) = self.xsboard.panel.as_mut() else { return };
            match done {
                Done::Heard(hears) => p.hears = Some(hears),
                Done::Wave { id, bars } => drop(p.waves.insert(id, bars)),
                Done::Files(all) => p.adding.iter_mut().for_each(|a| a.all = Some(all.clone())),
                Done::Taken { id, name, sound } => self.xsboard.taken(id, name, sound),
            }
        }
        self.dirty_xsboard();
    }

    /// `xiq xsboard …`
    pub(super) fn xsboard_cmd(&mut self, cmd: BoardCmd) -> Result<String, String> {
        let pads = &self.xsboard.board.pads;
        let BoardCmd::Play(name) = cmd else {
            self.xsboard.engine.stop(None);
            return Ok("stopped".into());
        };
        let wanted = name.to_lowercase();
        let named = |fits: &dyn Fn(&str) -> bool| pads.iter().find(|p| fits(&p.name.to_lowercase())).map(|p| p.id);
        let id = named(&|n| n == wanted).or_else(|| named(&|n| n.starts_with(&wanted))).ok_or_else(|| format!("no sound is called {name}"))?;
        self.xsboard.play(id);
        self.dirty_xsboard();
        Ok(if self.xsboard.is_heard(id) { "playing" } else { "stopped" }.into())
    }

    pub(super) fn xsboard_press(&mut self, hit: Hit, x: f64) {
        let Target::Board(act) = hit.target else { return };
        if act != Act::Name {
            self.xsboard.name();
        }
        if matches!(act, Act::Others | Act::Own | Act::Volume | Act::Start | Act::End) {
            let hold = Hold { act, track: hit.track };
            if let Some(p) = self.xsboard.panel.as_mut() {
                (p.hold, p.keying) = (Some(hold), None);
            }
            // (An end that is touched is not moved by that.)
            if !matches!(act, Act::Start | Act::End) {
                self.xsboard.pull(hold, x);
            }
            return self.dirty_xsboard();
        }
        if act == Act::Wave {
            let share = ((x - hit.track.x as f64) / hit.track.w.max(1) as f64).clamp(0.0, 1.0);
            if let Some(mut pad) = self.xsboard.picked().cloned() {
                pad.cut(true, share * pad.length);
                self.xsboard.engine.stop(Some(pad.id));
                self.xsboard.sound(&pad, true);
            }
            return self.dirty_xsboard();
        }
        self.xsboard_act(act);
    }

    /// True while something is pulled.
    pub(super) fn xsboard_motion(&mut self, x: f64) -> bool {
        let Some(hold) = self.xsboard.panel.as_ref().and_then(|p| p.hold) else { return false };
        self.xsboard.pull(hold, x);
        self.dirty_xsboard();
        true
    }

    pub(super) fn xsboard_release(&mut self) -> bool {
        let held = self.xsboard.panel.as_mut().is_some_and(|p| p.hold.take().is_some());
        if held {
            self.xsboard.keep();
            self.dirty_xsboard();
        }
        held
    }

    /// Louder and quieter on a slider, else down what is listed.
    pub(super) fn xsboard_wheel(&mut self, steps: i32) {
        let over = self.hit_at().and_then(|h| if let Target::Board(act) = h.target { Some(act) } else { None });
        if let Some((act, now)) = over.and_then(|act| Some((act, *self.xsboard.how_loud(act)?))) {
            self.xsboard.loud(act, now.saturating_add_signed(-5 * steps).min(LOUDEST));
            self.xsboard.keep();
        } else if let Some(p) = self.xsboard.panel.as_mut() {
            match (&mut p.adding, over) {
                (Some(files), Some(Act::Listen(_) | Act::Take(_))) => files.go(3 * steps as isize),
                _ => {
                    let to = p.pos.target() + steps as f32 * Grid::ROW as f32 / 2.0;
                    self.scroll_board(to);
                }
            }
        }
        self.dirty_xsboard();
    }

    fn board_shape(&self) -> Option<Shape> {
        let o = self.outs.get(self.xsboard.panel.as_ref()?.out).filter(|o| o.screen_w != 0)?;
        Some(Shape::on(o.screen(), &self.panels))
    }

    fn scroll_board(&mut self, to: f32) {
        let Some(shape) = self.board_shape() else { return };
        let most = Grid::new(shape.grid.w, self.xsboard.board.pads.len()).most(shape.grid.h);
        if let Some(p) = self.xsboard.panel.as_mut() {
            p.pos.to(to.clamp(0.0, most));
        }
    }

    /// Another sound is shown, and is among those seen.
    fn pick_sound(&mut self, id: u32) {
        let Some(k) = self.xsboard.board.pads.iter().position(|p| p.id == id) else { return };
        let Some(p) = self.xsboard.panel.as_mut() else { return };
        (p.picked, p.asks) = (Some(id), false);
        let now = p.pos.target();
        let Some(shape) = self.board_shape() else { return };
        let y = Grid::new(shape.grid.w, k + 1).place(k).1 as f32;
        let least = y + Grid::HIGH as f32 - shape.grid.h as f32;
        if now > y || now < least {
            self.scroll_board(if now > y { y } else { least });
        }
    }

    fn xsboard_act(&mut self, act: Act) {
        let heard = matches!(act, Act::Play(id) if self.xsboard.is_heard(id));
        let Some(p) = self.xsboard.panel.as_mut() else { return };
        let keyed = p.keying.take();
        p.note.clear();
        if act != Act::Yes {
            p.asks = false;
        }
        match act {
            Act::Play(id) if heard => self.xsboard.engine.stop(Some(id)),
            Act::Play(id) => self.xsboard.play(id),
            Act::Pick(id) => {
                p.adding = None;
                self.xsboard.engine.stop(Some(LISTENED));
                self.pick_sound(id);
            }
            Act::StopAll => self.xsboard.engine.stop(None),
            Act::Keys => {
                self.xsboard.board.on = !self.xsboard.board.on;
                self.board_changed();
            }
            Act::StopKey => p.keying = Some(For::Stop).filter(|k| keyed != Some(*k)),
            Act::NoStopKey => {
                self.xsboard.board.stop = None;
                self.board_changed();
            }
            Act::Key => p.keying = p.picked.map(For::Pad).filter(|k| keyed != Some(*k)),
            Act::NoKey => {
                self.xsboard.picked().into_iter().for_each(|p| p.key = None);
                self.board_changed();
            }
            Act::Add | Act::NoAdding | Act::Listen(_) | Act::Take(_) => self.adding_act(act),
            Act::Name => {
                let name = self.xsboard.picked().map(|p| p.name.clone());
                if let Some(p) = self.xsboard.panel.as_mut().filter(|p| p.naming.is_none()) {
                    p.naming = name;
                }
            }
            Act::Again(k) => {
                let again = Again::ALL.get(k as usize).copied().unwrap_or_default();
                self.xsboard.picked().into_iter().for_each(|p| p.again = again);
                self.xsboard.keep();
            }
            Act::Alone => {
                if let Some(pad) = self.xsboard.picked().cloned() {
                    match self.xsboard.is_heard(pad.id) {
                        true => self.xsboard.engine.stop(Some(pad.id)),
                        false => self.xsboard.sound(&pad, true),
                    }
                }
            }
            Act::Delete => p.asks = p.picked.is_some(),
            Act::Yes if p.asks => {
                self.xsboard.delete();
                self.scroll_board(self.xsboard.panel.as_ref().map_or(0.0, |p| p.pos.target()));
                self.board_changed();
            }
            // These are pulled, not pressed.
            Act::Yes | Act::No | Act::Others | Act::Own | Act::Volume | Act::Wave | Act::Start | Act::End => {}
        }
        self.dirty_xsboard();
    }

    pub(super) fn render_xsboard(&mut self, i: usize, qh: &QueueHandle<AppState>) {
        if !self.xsboard.panel.as_ref().is_some_and(|p| p.out == i) {
            return self.unmap_standing(i, Kind::Xsboard);
        }
        if self.outs[i].screen_w == 0 {
            return;
        }
        let shape = Shape::on(self.outs[i].screen(), &self.panels);
        let stand = Stand::new(self.panels.spot(Which::Xsboard), shape.w, shape.h);
        if !self.place_standing(i, Kind::Xsboard, "xiq-xsboard", stand, qh) || self.outs[i].drop_mut(Kind::Xsboard).surf.request_map() {
            return;
        }
        let (Some(fonts), Some(p)) = (self.fonts.as_ref(), self.xsboard.panel.as_ref()) else { return };
        let drawn = view::layout(&self.xsboard.board, p, &shape, self.drop_hover_target, fonts);
        let out = p.ext;
        self.draw_standing(i, Kind::Xsboard, stand, &out, drawn, qh);
    }
}
