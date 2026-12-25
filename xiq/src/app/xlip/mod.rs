//! xlip: the clips xic keeps of games. A panel rising from the bottom edge,
//! as the wallpaper picker does: watch a clip, cut it, slow it down, make it
//! the size it has to be, and copy or drag it into another program. What is
//! done to a clip is an [`Edit`] applied to a copy; the clip stays as it is.
//!
//! Closed, it is a few settings in memory, and the rules for deleting looked
//! at now and then if the user has set any.

mod beats;
mod blade;
mod blocks;
mod drag;
mod framing;
mod gallery;
mod inspect;
mod joining;
mod keys;
mod mixer;
mod moving;
mod music;
mod nav;
mod pick;
mod recorder;
mod reel;
mod render;
mod several;
mod share;
mod sounding;
mod span;
mod tabs;
mod timeline;
mod titling;
mod undo;
mod view;
mod wave;
mod works;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use wayland_client::protocol::wl_data_device::WlDataDevice;
use wayland_client::protocol::wl_data_device_manager::WlDataDeviceManager;
use wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::ExtDataControlManagerV1;

use super::*;
use crate::launcher::Key;
use crate::model::ClipAct as Act;
use crate::model::ClipKey as Keyed;
use crate::model::ClipLane as Sort;
use crate::services::xlip::edit::{self, Edit, Quality, Source, HEIGHTS, RATES, SPEEDS};
use crate::services::xlip::frame::Zoom;
use crate::services::xlip::join;
use crate::services::xlip::keep::{self, Kept, Rules};
use crate::services::xlip::store::Store;
use crate::services::xlip::title::Text;
use crate::services::xlip::voice::{Part, Voice, FADES, LEVELS, LOUDEST};
use crate::services::xlip::sound::Waves;
use crate::services::xlip::{folder, list, list_sounds, note, pasted, sounds, Done, Look, Pixels, Play, Worker, COPIES, STILL};
use crate::app::stand::Clips;
use crate::ui::anim::{Anim, Tween};
use blade::Skim;
use gallery::Grid;
use mixer::Picked;
use nav::Head;
use pick::Pick;
use reel::Reels;
use several::Many;
use span::{Roll, Span};
use tabs::{Tab, TABS};
use undo::Past;
use view::{Alone, Recorder, Shape, SIZES};
use works::{Needed, Works};

/// How long it may wait for the first stills before it opens anyway.
const READY_WAIT: Duration = Duration::from_millis(250);
/// Clips around the selection whose stills it waits for.
const READY_SPAN: usize = 8;
/// How often the rules for deleting are looked at.
const SWEEP: Duration = Duration::from_secs(600);
/// Where copies are saved, of clips and of sound alone.
const CLIPS_SAVED: &str = "Videos/Clips/Shared";
const SOUNDS_SAVED: &str = "Music/Recordings/Shared";
/// Said of what is about pictures where there are none.
const UNSEEN: &str = "This is sound alone: there is no picture";
/// A picture asked for while a handle is dragged that has not come by then
/// is given up for the next.
const SEEK_WAIT: Duration = Duration::from_millis(400);
/// How long xic has to take a new key.
const KEY_WAIT: Duration = Duration::from_millis(600);
/// A press that moves this far is a drag.
const DRAG_PX: f64 = 6.0;
/// Dragged this near to an edge of something, that edge is meant.
const SNAP_PX: f64 = 7.0;
/// The pointer rests on a clip this long before it plays there.
const GLANCE: Duration = Duration::from_millis(300);
/// How long a picture of a clip is shown.
const FRAME: f64 = 1.0 / 60.0;
/// Two clicks within this are a double one.
const TWICE: Duration = Duration::from_millis(350);
const BITRATES: [u32; 13] = [1, 2, 4, 6, 8, 12, 16, 20, 30, 40, 60, 80, 100];
const DAYS: [u32; 7] = [1, 3, 7, 14, 30, 60, 90];
const GIGABYTES: [u32; 7] = [5, 10, 25, 50, 100, 250, 500];

/// A question whose answer deletes something.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// What is deleted, and how many projects are to go on without it.
    Delete(PathBuf, usize),
    /// Rules that would let this many go at once.
    Rules(Rules, usize),
}

/// What a held button is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    Start,
    End,
    /// On the strip, pressed at this second of the clip.
    Mark(f64),
    /// On a clip: a click, or a drag once it moves.
    Take { act: Act, x: f64, y: f64 },
    /// On the lane of a track, pressed at this second.
    Lane(u8, f64),
    /// On how loud a track is.
    Volume(u8),
    /// On the start of the part picked out, or its end.
    Edge(bool),
    /// On its corner: how long it fades in, or out.
    Corner(bool),
    /// On the times above the strip.
    Ruler,
    /// On the bar under it, this many seconds into the part that is shown,
    Roll(f64),
    /// or on that part's start or end.
    RollEnd(bool),
    /// On how close the strip is.
    Closer,
    /// On the frame, whose middle was there, pressed at that place; and
    /// whether it has moved since.
    Frame { mx: f64, my: f64, x: f64, y: f64, moved: bool },
    /// On a corner of it, with the one across there.
    FrameCorner(f64, f64),
    /// On a free place of a lane, pressed at this second,
    Blocks(Sort, f64),
    /// on one that is there, that many seconds into it,
    Block { sort: Sort, k: u8, grip: f64, at: f64, moved: bool },
    /// or on its start or end.
    BlockEnd(Sort, u8, bool),
    /// On a part of the strip, that many seconds into it, to be put somewhere
    /// else: where the pointer is, and whether it has moved.
    Carry { from: f64, to: f64, grip: f64, at: f64, moved: bool },
    /// On the start of what is cut out, or its end,
    CutEdge(u8, bool),
    /// on the line between two parts that meet at `seam`,
    Seam { k: u8, seam: f64, at: f64, moved: bool },
    /// on how long they are seen together, which was `was`, that way,
    Meet { k: u8, at: f64, was: f64, way: join::Way, moved: bool },
    /// or on where that begins or ends.
    MeetEnd { k: u8, start: bool, way: join::Way },
    /// On how long the clip takes to come, or to go.
    Opening(bool),
    /// On a text on the picture, whose middle is that far from the pointer,
    /// pressed at that place; whether it has moved since, and was picked
    /// before.
    Title { dx: f64, dy: f64, x: f64, y: f64, moved: bool, again: bool },
    /// On its corner, that far from its middle, which made it that large.
    TitleCorner { mx: f64, my: f64, far: f64, size: u32 },
}

/// A clip that plays in its place, without a sound, while the pointer rests
/// on it.
struct Glance {
    clip: usize,
    since: Instant,
    /// The player its pictures are of, once it plays.
    turn: Option<u64>,
    frame: Option<Pixels>,
    size: (u32, u32),
}

pub struct Panel {
    pub out: usize,
    dir: PathBuf,
    /// Where recordings of sound alone are.
    sounds: Option<PathBuf>,
    /// The projects among them.
    clips: Vec<Kept>,
    /// The folders' times as they were listed: another one is news.
    listed: [Option<SystemTime>; 2],
    /// What all of it takes, copies too.
    bytes: u64,
    /// What is free on their disk.
    room: Option<u64>,
    sel: usize,
    /// How far the clips are scrolled, sprung.
    pos: Anim,
    /// How much room they have, and how they are shown.
    grid: (u32, u32),
    look: Clips,
    glance: Option<Glance>,
    /// How far it has risen.
    ext: Tween,
    /// It is out of sight for something it was in the way of, and comes back.
    away: bool,
    opened: Instant,
    ready: bool,
    /// Each clip looked at; `None` for one that is no video.
    found: HashMap<PathBuf, Option<(Source, Look)>>,
    /// The pictures on the strip, and how large that is.
    reels: Reels,
    strip: (u32, u32),
    /// What of the clip the strip and the lanes show.
    roll: Roll,
    /// Where the pointer is while it pulls something past an end of that.
    pull: Option<(f64, f64)>,
    works: Works,
    /// Counts what the user does: presses, keys.
    deed: u64,
    /// What the keys do is shown, in place of all else.
    keys: bool,
    /// What the wheel is turned over; all of that is one deed.
    wheeled: Option<Act>,
    /// The picture the player shows, and its size.
    frame: Option<(Pixels, (u32, u32))>,
    frame_size: (u32, u32),
    /// Seconds into the clip: of the picture shown, and of what plays between
    /// two of them.
    at: f64,
    head: Head,
    playing: bool,
    /// It played until it was dragged along, and does again once let go.
    resumes: bool,
    /// The player the pictures wanted are of.
    turn: u64,
    /// A single picture is on its way, asked for then.
    seeking: Option<Instant>,
    seek: Option<f64>,
    /// Where it was before the button was pressed, and the edge the pointer
    /// is held to.
    was_at: f64,
    snap: Option<f64>,
    /// The place under the pointer, looked at without going there.
    skim: Skim,
    /// What of the clip is picked, and whether the player shows it as is
    /// needed to set the frame.
    pick: Pick,
    framing: bool,
    /// Where the part that is carried would be put.
    landing: Option<f64>,
    /// The text that is picked is being written; all there is of it is there
    /// to be written over, if true.
    writing: Option<bool>,
    titles: titling::Titles,
    /// How long the fade is of a part of a track that is new.
    fade: u32,
    /// The track without the part whose edge is pulled.
    before: Option<Voice>,
    tab: Tab,
    /// In the editor, how large the copy is to be is set.
    sharing: bool,
    heard: joining::Heard,
    /// Other clips are picked to come after this one.
    adding: Option<joining::Adding>,
    choosing: Option<music::Choosing>,
    hold: Option<(Hold, Rect)>,
    /// The file size being typed.
    typed: String,
    /// It was pressed to be typed, and nothing else is.
    typing: bool,
    naming: Option<String>,
    ask: Option<Ask>,
    note: String,
    making: Option<f32>,
    /// What the next key pressed is to do.
    keying: Option<Keyed>,
    /// The player over all of the panel, to watch in.
    large: bool,
    clicked: Option<Instant>,
}

impl Panel {
    fn new(out: usize, dir: PathBuf, works: Works) -> Self {
        let mut ext = Tween::new(0.0, N::UNROLL_S);
        ext.to(1.0);
        Panel {
            out,
            dir,
            sounds: None,
            clips: Vec::new(),
            listed: [None; 2],
            bytes: 0,
            room: None,
            sel: 0,
            pos: Anim::spring(0.0, 220.0, 1.0).with_eps(0.3),
            grid: (830, 942),
            look: Clips::default(),
            glance: None,
            ext,
            away: false,
            opened: Instant::now(),
            ready: false,
            found: HashMap::new(),
            reels: Reels::default(),
            strip: view::STRIP,
            roll: Roll::default(),
            pull: None,
            works,
            deed: 0,
            wheeled: None,
            frame: None,
            frame_size: (640, 400),
            at: 0.0,
            head: Head::default(),
            playing: false,
            resumes: false,
            turn: 0,
            seeking: None,
            seek: None,
            was_at: 0.0,
            snap: None,
            skim: Skim::default(),
            pick: Pick::Nothing,
            framing: false,
            landing: None,
            writing: None,
            titles: Default::default(),
            fade: 5,
            before: None,
            tab: Tab::Clips,
            sharing: false,
            heard: Default::default(),
            adding: None,
            choosing: None,
            keys: false,
            hold: None,
            typed: String::new(),
            typing: false,
            naming: None,
            ask: None,
            note: String::new(),
            making: None,
            keying: None,
            large: false,
            clicked: None,
        }
    }

    /// Pictures are made as large as they are shown, so that none is scaled.
    fn fit_frames(&mut self, shape: &Shape, sc: f32) {
        if self.tab == Tab::Clips {
            self.grid = (shape.content.w, shape.content.h);
        }
        if let Some(of) = self.source().filter(|of| !of.is_sound()) {
            let size = self.pictured(&of);
            let r = if self.large { shape.large().picture(size) } else { shape.picture(size) };
            self.frame_size = view::fit(size, (up(r.w, sc), up(r.h, sc)));
        }
    }

    /// Where everything is on a screen of that size.
    fn shape(&self, screen: (u32, u32), panels: &crate::app::stand::Panels) -> Shape {
        let tracks = self.source().map_or(1, |of| of.tracks.len());
        let shape = Shape::on(screen, panels, self.tab, tracks);
        if self.is_sound() { shape.heard_only(tracks) } else { shape }
    }

    /// The second of the clip at `x` on `track`, the strip or a lane.
    fn second(&self, track: Rect, x: f64) -> f64 {
        self.source().map_or(0.0, |of| self.shown(&of).second(track, x))
    }

    /// What the player is to play from `at`: what would be made, or all of the
    /// picture where the frame is set.
    fn to_play(&self, at: f64) -> Option<Play> {
        let ((path, _), of) = (self.own()?, self.source()?);
        let edit = self.edit(&of);
        let edit = if self.frames() { edit.unframed() } else { edit };
        // There is no picture at the very end.
        let at = at.min(of.length - 0.05).max(0.0);
        Some(Play { path, of, edit, at, size: self.frame_size, quiet: false })
    }

    fn path(&self) -> Option<&PathBuf> {
        self.clips.get(self.sel).map(|c| &c.path)
    }

    /// What the open clip is, once it was looked at, with what is joined to it.
    fn source(&self) -> Option<Source> {
        self.path().and_then(|path| self.source_of(path))
    }

    fn source_of(&self, path: &Path) -> Option<Source> {
        let own = self.by_itself(path)?.1;
        Some(self.works.edits.get(path).map_or_else(|| own.clone(), |e| e.together(own)))
    }

    /// The file a clip is, or that a project was begun with, and what that is.
    fn by_itself<'a>(&'a self, path: &'a Path) -> Option<(&'a Path, &'a Source)> {
        match self.works.base(path) {
            Some(base) => Some((&base.clip, &base.own)),
            None => Some((path, &self.found.get(path)?.as_ref()?.0)),
        }
    }

    fn edit(&self, of: &Source) -> Edit {
        self.path().and_then(|p| self.works.edits.get(p)).cloned().unwrap_or_else(|| Edit::none(of))
    }

    /// Changes what is to be made of the open clip.
    fn change(&mut self, change: impl FnOnce(&mut Edit, &Source)) {
        let (Some(path), Some(of)) = (self.path().cloned(), self.source()) else { return };
        let mut edit = self.edit(&of);
        change(&mut edit, &of);
        self.note.clear();
        let before = self.edit(&of);
        if edit != before {
            if matches!(self.pick, Pick::Parts(_)) && edit.parts().len() != before.parts().len() {
                // They are known by their places, and those are others'.
                self.pick = Pick::Nothing;
            }
            self.works.past.entry(path.clone()).or_default().note(before, self.deed);
            self.set_edit(path, edit);
        }
    }

    fn set_edit(&mut self, path: PathBuf, edit: Edit) {
        let (Some((_, own)), Some(was)) = (self.own(), self.source()) else { return };
        self.works.set(path, Some(edit).filter(|e| !e.is_none(&own)));
        // There is more of it now, or less.
        if let Some(of) = self.source().filter(|of| of.length != was.length) {
            (self.roll, self.at) = (Roll::default(), self.at.min(of.length));
        }
    }

    fn can_undo(&self, back: bool) -> bool {
        self.path().and_then(|p| self.works.past.get(p)).is_some_and(|p| p.can(back))
    }

    /// The last change taken back, or done again; false if there is none.
    fn undo(&mut self, back: bool) -> bool {
        let (Some(path), Some(of)) = (self.path().cloned(), self.source()) else { return false };
        let now = self.edit(&of);
        let Some(there) = self.works.past.get_mut(&path).and_then(|p| p.go(back, now)) else { return false };
        self.set_edit(path, there);
        if !matches!(self.pick, Pick::Frame | Pick::Track(_)) {
            // There may be no such thing now.
            (self.pick, self.writing) = (Pick::Nothing, None);
        }
        self.typed.clear();
        self.typing = false;
        self.note.clear();
        true
    }

    /// `at`, or the edge of something near it on a `track`: of the clip, of a
    /// part of it, or where it was being looked at; else a beat of the music.
    /// Not `but`, which moves.
    fn snapped(&self, at: f64, track: Rect, but: &[f64]) -> Option<f64> {
        let of = self.source()?;
        let edit = self.edit(&of);
        let near = self.shown(&of).length() * SNAP_PX / track.w.max(1) as f64;
        let mut edges = vec![0.0, of.length, self.was_at];
        edges.extend(edit.edges());
        if !self.large {
            edges.extend(edit.voices.iter().flat_map(|v| &v.parts).flat_map(|c| [c.from, c.to]));
            edges.extend(Sort::ALL.into_iter().flat_map(|s| s.spans(&edit)).flat_map(|(a, b)| [a, b]));
        }
        edges.retain(|e| !but.iter().any(|b| (b - e).abs() < 1e-9));
        let nearest = edges.into_iter().min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))?;
        if (nearest - at).abs() <= near { Some(nearest) } else { self.beat_near(&edit, &of, at, track) }
    }

    fn rows(&self) -> Grid {
        Grid::new(&self.clips, self.grid.0, self.look)
    }

    /// Scrolls to where the selected clip is seen.
    fn show_selected(&mut self, at_once: bool) {
        let here = self.adding.as_ref().map_or(self.sel, |a| a.at);
        let to = self.rows().showing(here, self.pos.target(), self.grid.1);
        if at_once { self.pos.set(to) } else { self.pos.to(to) }
    }

    /// Opens on the clip that was saved last.
    fn newest(&self) -> usize {
        (0..self.clips.len()).max_by_key(|&i| (self.clips[i].saved, &self.clips[i].path)).unwrap_or(0)
    }

    /// Reads the folder again, keeping to the clip that was open.
    fn list(&mut self, stars: &std::collections::BTreeSet<String>) {
        let open = self.path().cloned();
        // First: what is saved meanwhile is news again.
        self.listed = self.changed();
        self.clips = list(&self.dir, stars);
        self.works.sweep(&self.dir, &self.clips);
        // (The rules, and what is said of the disk, are about the clips.)
        let clips = self.clips.iter().map(|c| c.bytes).sum::<u64>();
        if let Some(dir) = &self.sounds {
            let sounds = list_sounds(dir, stars);
            self.works.sweep(dir, &sounds);
            self.clips.extend(sounds);
            self.clips.sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| b.path.cmp(&a.path)));
        }
        self.works.let_go_of_gone();
        let copies: u64 = list(&self.dir.join(COPIES), &Default::default()).iter().map(|c| c.bytes).sum();
        self.bytes = clips + copies;
        self.room = crate::services::sys::disk_free(&self.dir);
        self.lay_out(open);
    }

    /// When something was last put where they are, or taken out.
    fn changed(&self) -> [Option<SystemTime>; 2] {
        [Some(&self.dir), self.sounds.as_ref()].map(|dir| changed(dir?))
    }

    /// The projects as they are now among the clips, with the one that was
    /// `open` still so.
    fn lay_out(&mut self, open: Option<PathBuf>) {
        self.clips.retain(|c| !c.project);
        let needed = self.works.needed();
        self.clips.iter_mut().for_each(|c| c.used = needed.has(&c.path));
        self.clips.extend(self.works.cards());
        gallery::arrange(&mut self.clips);
        let same = open.and_then(|p| self.clips.iter().position(|c| c.path == p));
        self.sel = same.unwrap_or(self.sel).min(self.clips.len().saturating_sub(1));
        self.glance = None;
        self.know_projects();
        self.show_selected(true);
    }

    /// A project looks like the clip it was begun with.
    fn know_projects(&mut self) {
        for (path, base) in &self.works.projects {
            if let Some(found) = self.found.get(&base.clip) {
                let found = found.as_ref().map(|(_, still)| (base.own.clone(), still.clone()));
                self.found.insert(path.clone(), found);
            }
        }
    }

    /// The clips not looked at yet, those in sight first.
    fn unseen(&self) -> Vec<PathBuf> {
        let mut order: Vec<usize> = (0..self.clips.len()).filter(|&i| !self.found.contains_key(&self.clips[i].path)).collect();
        order.sort_by_key(|&i| i.abs_diff(self.sel));
        let mut files: Vec<PathBuf> = Vec::new();
        for path in order.into_iter().map(|i| &self.clips[i].path) {
            let file = self.works.base(path).map_or(path, |b| &b.clip);
            if !files.contains(file) {
                files.push(file.clone());
            }
        }
        files
    }

    /// What changed is written down, unless it is still being changed.
    fn keep_works(&mut self) {
        let Panel { works, found, hold, .. } = self;
        if hold.is_none() {
            works.keep(|path| Some(found.get(path)?.as_ref()?.0.clone()));
        }
    }

    /// Whether the stills in sight are there.
    fn seen(&self) -> bool {
        let to = (self.sel + READY_SPAN + 1).min(self.clips.len());
        (self.sel.saturating_sub(READY_SPAN)..to).all(|i| self.found.contains_key(&self.clips[i].path))
    }
}

/// A copy that was made, and of what.
struct Made {
    clip: PathBuf,
    edit: Edit,
    to: PathBuf,
}

/// What a copy is made for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    Paste,
    Drag,
    Save,
}

/// xlip, open or not.
#[derive(Default)]
pub struct Xlip {
    store: Store,
    panel: Option<Panel>,
    worker: Option<Worker>,
    /// What was done to the clips, while the panel has it not.
    works: Works,
    /// The copy under way, and what it is for.
    making: Option<(Made, Goal)>,
    made: Option<Made>,
    swept: Option<Instant>,
    /// A key asked of xic, to be kept once it took it.
    key: Option<(Keyed, String, Instant)>,
    /// To put a clip on the clipboard, wherever the keyboard is.
    pub clipboard: Option<ExtDataControlManagerV1>,
    copied: Option<drag::Copied>,
    /// Where copies lie that are only pasted or dragged somewhere.
    pasted: Option<PathBuf>,
    pub manager: Option<WlDataDeviceManager>,
    device: Option<WlDataDevice>,
    dragged: Option<drag::Dragged>,
    /// A recording is asked for, once the panel is off the screen.
    record_next: bool,
}

impl Xlip {
    pub fn load() -> Self {
        Xlip { store: Store::load(), works: Works::load(note::folder()), pasted: pasted::folder(), ..Default::default() }
    }

    pub fn is_open(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.ext.target() > 0.0)
    }

    /// Whether it is, still or already, on monitor `i`.
    pub fn on(&self, i: usize) -> bool {
        self.panel.as_ref().is_some_and(|p| p.out == i)
    }

    pub fn fd(&self) -> Option<std::os::fd::RawFd> {
        self.worker.as_ref().map(|w| w.fd())
    }

    pub fn drop_worker(&mut self) {
        self.worker = None;
        self.making = None;
    }

    /// The file the open clip is shared as: itself if nothing is to be done
    /// to it, else the copy made of just that.
    fn shared(&self) -> Option<PathBuf> {
        let panel = self.panel.as_ref()?;
        let (path, of) = (panel.path()?, panel.source()?);
        let edit = panel.edit(&of).asked();
        if edit.is_the_file(&of) {
            return panel.own().map(|o| o.0);
        }
        let made = self.made.as_ref().filter(|m| m.clip == *path && m.edit == edit)?;
        made.to.exists().then(|| made.to.clone())
    }

    /// The folder for a copy: only one that is saved lies among the clips.
    fn place(&self, goal: Goal) -> Option<PathBuf> {
        let p = self.panel.as_ref()?;
        let saved = p.sounds.as_ref().filter(|_| p.is_sound()).unwrap_or(&p.dir).join(COPIES);
        Some(self.pasted.clone().filter(|_| goal != Goal::Save).unwrap_or(saved))
    }

    /// Lets go of the copies nobody pastes any more.
    fn tidy(&self) {
        let Some(dir) = self.pasted.clone() else { return };
        // (Without a clipboard of ours nobody tells what is on it.)
        let last = self.made.as_ref().filter(|_| self.clipboard.is_none()).map(|m| m.to.clone());
        let held = self.copied.as_ref().map(|c| c.path.clone()).or(last);
        let tidy = move || pasted::tidy(&dir, held.as_deref(), SystemTime::now());
        let _ = std::thread::Builder::new().name("xiq-xlip-tidy".into()).spawn(tidy);
    }
}

/// `cur` one step up or down in `steps`, where below the first is none.
fn stepped(steps: &[u32], cur: Option<u32>, up: bool) -> Option<u32> {
    match (cur, up) {
        (None, true) => steps.first().copied(),
        (None, false) => None,
        (Some(n), true) => Some(steps.iter().copied().find(|&s| s > n).unwrap_or(n)),
        (Some(n), false) => steps.iter().rev().copied().find(|&s| s < n),
    }
}

/// A file name for `name` typed for the clip at `path`: the time xic put
/// there stays, so that the rules still know it.
fn renamed(path: &Path, name: &str) -> Option<PathBuf> {
    let name: String = name.chars().filter(|c| !c.is_control() && *c != '/').collect();
    let name = name.trim().trim_start_matches('.').trim();
    if name.is_empty() || name.len() > 120 {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy();
    let time = view::date_at(&stem).map(|at| format!(" {}", &stem[at..])).unwrap_or_default();
    Some(path.with_file_name(format!("{name}{time}.{}", path.extension()?.to_string_lossy())))
}

/// A free name in `dir` for what ends with `kind`.
fn free_name(dir: &Path, name: &str, kind: &str) -> PathBuf {
    let names = std::iter::once(format!("{name}.{kind}")).chain((2..).map(|n| format!("{name} ({n}).{kind}")));
    names.map(|n| dir.join(n)).find(|p| !p.exists()).unwrap_or_else(|| dir.join(format!("clip.{kind}")))
}

/// xic's names for keys, by their places (`input/shortcut.rs` there).
pub(in crate::app) fn key_name(code: u32) -> Option<String> {
    let of = |first: u32, keys: &str| keys.chars().nth(code.checked_sub(first)? as usize).map(String::from);
    let named = match code {
        2..=11 => of(2, "1234567890"),
        16..=25 => of(16, "QWERTYUIOP"),
        30..=38 => of(30, "ASDFGHJKL"),
        44..=50 => of(44, "ZXCVBNM"),
        59..=68 => Some(format!("F{}", code - 58)),
        87 | 88 => Some(format!("F{}", code - 76)),
        183..=186 => Some(format!("F{}", code - 170)),
        _ => None,
    };
    let other = [
        (12, "Minus"), (13, "Equal"), (51, "Comma"), (52, "Period"), (53, "Slash"), (39, "Semicolon"), (41, "Grave"), (57, "Space"),
        (28, "Enter"), (14, "Backspace"), (15, "Tab"), (103, "Up"), (108, "Down"), (105, "Left"), (106, "Right"), (110, "Insert"),
        (111, "Delete"), (102, "Home"), (107, "End"), (104, "PageUp"), (109, "PageDown"), (119, "Pause"), (70, "ScrollLock"), (127, "Menu"),
        (82, "Num0"), (79, "Num1"), (80, "Num2"), (81, "Num3"), (75, "Num4"), (76, "Num5"), (77, "Num6"), (71, "Num7"), (72, "Num8"), (73, "Num9"),
        (83, "NumDot"), (96, "NumEnter"), (78, "NumPlus"), (74, "NumMinus"), (55, "NumTimes"), (98, "NumDivide"),
    ];
    named.or_else(|| other.iter().find(|o| o.0 == code).map(|o| o.1.to_string()))
}

/// What is said once xic took `wanted` as a key, and the switch to turn on for
/// it, if any: without, the key would do nothing at all.
fn key_taken(which: Keyed, wanted: &str, rec: &Recorder) -> (Option<&'static str>, String) {
    match which {
        Keyed::Record => (None, format!("{wanted} records, and ends that")),
        Keyed::Clip if rec.on => (None, format!("{wanted} saves a clip")),
        Keyed::Clip => (Some("clips"), format!("{wanted} saves a clip. Clips are switched on now")),
        Keyed::Sound if rec.alone.as_ref().is_some_and(|a| a.on) => (None, format!("{wanted} saves the last {} s of sound", rec.seconds)),
        Keyed::Sound => (Some("sound-clips"), format!("{wanted} saves the last {} s of sound, which are kept from now on", rec.seconds)),
    }
}

impl AppState {
    /// Opens xlip on monitor `out`, or closes it.
    pub(super) fn toggle_xlip(&mut self, out: usize) {
        if self.xsboard.out() == Some(out) {
            // It stands where xlip does, which may only wait for it to go.
            self.close_xsboard();
            if self.xlip.panel.is_some() {
                return;
            }
        }
        if self.xlip.panel.is_some() {
            return self.close_xlip();
        }
        let Some(dir) = folder().filter(|_| out < self.outs.len()) else { return };
        if self.xlip.worker.is_none() {
            self.xlip.worker = Worker::spawn();
        }
        let mut panel = Panel::new(out, dir, std::mem::take(&mut self.xlip.works));
        panel.sounds = sounds();
        panel.list(&self.xlip.store.stars);
        panel.sel = panel.newest();
        if self.outs[out].screen_w != 0 {
            let room = panel.shape(self.outs[out].screen(), &self.panels).content;
            panel.grid = (room.w, room.h);
        }
        panel.show_selected(true);
        panel.making = self.xlip.making.is_some().then_some(0.0);
        if let Some(w) = &self.xlip.worker {
            w.look(panel.unseen());
        }
        self.xlip.panel = Some(panel);
        self.outs[out].drop_mut(Kind::Xlip).stand = None;
        self.dirty_xlip();
    }

    fn close_xlip(&mut self) {
        self.lower_xlip(false);
    }

    /// Takes it off the screen, for good or until nothing is in its way.
    fn lower_xlip(&mut self, away: bool) {
        if let Some(p) = self.xlip.panel.as_mut() {
            p.end_writing();
            p.away = away;
            p.ext.to(0.0);
            (p.playing, p.resumes, p.hold, p.keying, p.seek, p.glance) = (false, false, None, None, None, None);
        }
        if let Some(w) = &self.xlip.worker {
            w.stop();
        }
        self.dirty_xlip();
    }

    /// Something is to be where xlip is: what a clip is dragged onto, or
    /// another panel of ours that rises there.
    fn xlip_in_the_way(&self) -> bool {
        let held = self.xlip.dragged.as_ref().is_some_and(|d| d.held);
        let launcher = self.launcher.open.then_some(self.l_out).flatten();
        let on = |out: Option<usize>| out.is_some_and(|out| self.xlip.on(out));
        held || on(launcher) || on(self.settings) || on(self.carousel.as_ref().map(|c| c.out)) || on(self.xsboard.out())
    }

    /// Whether what is typed is for xlip: it stays open while the user works
    /// in something else.
    pub(super) fn xlip_has_keys(&self) -> bool {
        self.xlip.is_open() && self.keys_on.is_some_and(|id| unsid(id).1 == Kind::Xlip)
    }

    /// The user turned to something else: the next key is not xlip's.
    pub(super) fn xlip_left(&mut self) {
        if self.xlip.panel.as_mut().is_some_and(|p| p.keying.take().is_some()) {
            self.dirty_xlip();
        }
    }

    /// Lists the clips again if some were saved, or went, since.
    pub(super) fn xlip_refresh(&mut self) {
        let Xlip { panel, store, worker, .. } = &mut self.xlip;
        // Not under a finger: what is held is named by its place in the list.
        let Some(p) = panel.as_mut().filter(|p| p.hold.is_none() && p.changed() != p.listed) else { return };
        let open = p.path().cloned();
        p.list(&store.stars);
        if let Some(w) = worker {
            w.look(p.unseen());
        }
        if p.path() != open.as_ref() {
            let sel = if open.is_none() { p.newest() } else { p.sel };
            self.select_clip(sel);
        }
        self.dirty_xlip();
    }

    pub(super) fn dirty_xlip(&mut self) {
        if let Some(o) = self.xlip.panel.as_ref().and_then(|p| self.outs.get_mut(p.out)) {
            o.drop_mut(Kind::Xlip).surf.change = Change::Full;
        }
    }

    /// Per frame; true while something moves.
    pub(super) fn step_xlip(&mut self, dt: f32) -> bool {
        self.wait_for_key();
        self.glance();
        let in_the_way = self.xlip_in_the_way();
        if in_the_way && self.xlip.is_open() {
            self.lower_xlip(true);
        }
        let Some(p) = self.xlip.panel.as_mut() else { return false };
        if p.away && !in_the_way {
            p.away = false;
            p.ext.to(1.0);
        }
        if !p.ready {
            p.ready = p.seen() || p.opened.elapsed() >= READY_WAIT;
            if !p.ready {
                return true;
            }
        }
        let moved = p.pos.step(dt) | p.ext.step(dt);
        if p.ext.target() == 0.0 && !p.ext.is_active() && !p.away {
            // Out of sight, it keeps the keyboard until what is dragged is let
            // go: with it a window is told of the clipboard, and foot 1.x takes
            // that for the end of the drag and crashes at the drop.
            if self.xlip.dragged.as_ref().is_some_and(|d| d.held) {
                if moved {
                    self.dirty_xlip();
                }
                return moved;
            }
            let out = p.out;
            if let Some(mut p) = self.xlip.panel.take() {
                p.works.end_single(None);
                p.keep_works();
                p.works.rest();
                let found = &p.found;
                p.works.know(|path| Some(found.get(path)?.as_ref()?.0.clone()));
                self.xlip.works = p.works;
            }
            if self.xlip.making.is_none() {
                self.xlip.worker = None;
            }
            self.trim_due = true;
            self.outs[out].drop_mut(Kind::Xlip).surf.change = Change::Full; // unmap
            return true;
        }
        let moved = moved | p.step_roll(dt as f64);
        let pulled = p.pull.is_some();
        if pulled {
            self.step_pull(dt as f64);
        }
        self.film();
        let Some(p) = self.xlip.panel.as_mut() else { return false };
        let late = p.seeking.is_none_or(|asked| asked.elapsed() > SEEK_WAIT);
        if let Some(at) = p.seek.filter(|_| late) {
            p.seek = None;
            self.show_picture(at);
        }
        self.skim_on();
        if moved {
            self.dirty_xlip();
        }
        moved
    }

    pub(super) fn xlip_active(&self) -> bool {
        let held = self.xlip.dragged.as_ref().is_some_and(|d| d.held);
        let in_the_way = self.xlip_in_the_way();
        let waits = |p: &Panel| p.away || held;
        let turns = |p: &Panel| if in_the_way { p.ext.target() > 0.0 } else { p.away };
        let moves = |p: &Panel| turns(p) || !p.ready || p.pos.is_active() || p.ext.is_active() || p.seek.is_some() || p.skim.is_due() || p.rolls() || p.glance.as_ref().is_some_and(|g| g.turn.is_none()) || (p.ext.target() == 0.0 && !waits(p));
        self.xlip.key.is_some() || self.xlip.panel.as_ref().is_some_and(moves)
    }

    /// Plays the clip the pointer rests on, in its place among the others.
    pub(super) fn glance(&mut self) {
        let over = match self.drop_hover_target {
            Some(Target::Clip(Act::Card(i))) => Some(i as usize),
            _ => None,
        };
        let (Some(p), w) = (self.xlip.panel.as_mut(), self.xlip.worker.as_ref()) else { return };
        // The open one plays beside them.
        let over = over.filter(|&i| p.tab == Tab::Clips && !p.playing && p.hold.is_none() && i != p.sel && i < p.clips.len() && p.ext.target() > 0.0);
        if p.glance.as_ref().map(|g| g.clip) != over {
            let was = std::mem::take(&mut p.glance);
            if let Some(w) = w.filter(|_| was.is_some_and(|g| g.turn.is_some())) {
                w.stop();
            }
            p.glance = over.map(|clip| Glance { clip, since: Instant::now(), turn: None, frame: None, size: STILL });
        }
        let due = p.glance.as_mut().filter(|g| g.turn.is_none() && g.since.elapsed() >= GLANCE);
        let (Some(g), Some(w)) = (due, w) else { return };
        g.turn = Some(0);
        let path = p.clips[g.clip].path.clone();
        // (One that cannot be read is not to be played.)
        let (Some((file, _)), Some(of)) = (p.by_itself(&path), p.source_of(&path)) else { return };
        if of.is_sound() {
            return;
        }
        // As it would be made: that is what is copied.
        let edit = p.works.edits.get(&path).cloned().unwrap_or_else(|| Edit::none(&of));
        let size = view::fit(edit.size(&of), STILL);
        let turn = w.play(Play { path: file.into(), at: edit.start, edit, of, size, quiet: true }, false);
        p.glance.iter_mut().for_each(|g| (g.size, g.turn) = (size, Some(turn)));
    }

    /// The single picture at `at`.
    fn show_picture(&mut self, at: f64) {
        let (Some(p), Some(w)) = (self.xlip.panel.as_mut(), self.xlip.worker.as_ref()) else { return };
        let Some(what) = p.to_play(at) else { return };
        p.seeking = Some(Instant::now());
        p.turn = w.play(what, true);
    }

    /// Shows the clip at `at`, going on from there if it plays; dragged along,
    /// only once it is let go: the pointer is somewhere else a thousand times a
    /// second, and playing from each place would be a player for each.
    fn seek(&mut self, at: f64) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        p.skim.leave();
        p.at = at;
        let (playing, held) = (p.playing, p.hold.is_some());
        if playing && !held {
            self.play();
        } else {
            if playing {
                self.pause();
            }
            if let Some(p) = self.xlip.panel.as_mut() {
                p.resumes |= playing;
                p.seek = Some(at);
            }
        }
        self.dirty_xlip();
    }

    /// Plays what would be made, from where it is.
    fn play(&mut self) {
        let (Some(p), Some(w)) = (self.xlip.panel.as_mut(), self.xlip.worker.as_ref()) else { return };
        let Some(of) = p.source() else { return };
        let edit = p.edit(&of);
        let near_end = edit.kept().last().is_some_and(|k| p.at > k.1 - 0.1);
        let from = if near_end { edit.start } else { p.at };
        let Some(at) = edit.next_kept(from) else { return };
        (p.at, p.playing, p.resumes, p.seek, p.seeking) = (at, true, false, None, None);
        p.skim.leave();
        p.head.put(at);
        p.roll.plays(at, of.length);
        if let Some(what) = p.to_play(at) {
            p.turn = w.play(what, false);
        }
    }

    fn pause(&mut self) {
        if let (Some(p), Some(w)) = (self.xlip.panel.as_mut(), self.xlip.worker.as_ref()) {
            (p.playing, p.resumes) = (false, false);
            p.turn = w.stop();
        }
    }

    pub(super) fn on_xlip_readable(&mut self) {
        let Some(done) = self.xlip.worker.as_ref().map(|w| w.take()) else { return };
        for done in done {
            match done {
                Done::Making(far) => {
                    if let Some(p) = self.xlip.panel.as_mut() {
                        p.making = Some(far);
                    }
                }
                Done::Made(made) => self.on_made(made),
                other => self.on_shown(other),
            }
        }
        if let Some(p) = self.xlip.panel.as_mut() {
            p.keep_works();
        }
        self.dirty_xlip();
    }

    /// Something of the open panel's has come.
    fn on_shown(&mut self, done: Done) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        match done {
            Done::Clip { path, found } => {
                if let Some((of, _)) = &found {
                    p.works.is(&path, of);
                }
                let open = p.path().is_some_and(|o| *o == path || p.works.base(o).is_some_and(|b| b.clip == path));
                p.found.insert(path, found);
                p.know_projects();
                if open {
                    self.opened_clip();
                }
            }
            Done::Still { turn, n, px } => {
                if let Some(of) = p.source() {
                    let seen = p.seen_of(p.roll.to(of.length), p.strip.0);
                    p.reels.put(turn, n, px, &seen);
                }
            }
            Done::Stills { turn } => p.reels.over(turn),
            Done::Heard { path, sound } => p.heard.put(path, sound),
            Done::Songs(all) => p.songs_found(all),
            Done::Song { path, length } => p.song_known(&path, length),
            Done::Frame { turn, at, px } if turn == p.turn => {
                if p.playing {
                    p.plays_on(at);
                }
                p.seeking = None;
                p.frame = Some((px, p.frame_size));
            }
            Done::Frame { turn, px, .. } => {
                if p.skim.put(turn, px.clone(), p.frame_size) {
                    return;
                }
                if let Some(g) = p.glance.as_mut().filter(|g| g.turn == Some(turn)) {
                    g.frame = Some(px);
                }
            }
            Done::Played { turn } if turn == p.turn => p.playing = false,
            _ => {}
        }
    }

    /// The clip now selected is known: what is looked for in it.
    fn opened_clip(&mut self) {
        let (Some(p), Some(w)) = (self.xlip.panel.as_mut(), self.xlip.worker.as_ref()) else { return };
        let Some(of) = p.source() else { return };
        p.at = p.edit(&of).start;
        p.renew(Some(w));
    }

    fn on_made(&mut self, result: Result<PathBuf, String>) {
        if let Some(w) = self.xlip.worker.as_mut() {
            w.made();
        }
        let Some((made, goal)) = self.xlip.making.take() else { return };
        let saved = format!("Saved in {}", if made.to.extension().is_some_and(|x| x == "mp3") { SOUNDS_SAVED } else { CLIPS_SAVED });
        let note = match result {
            Ok(to) => {
                self.xlip.made = Some(Made { to: to.clone(), ..made });
                if goal == Goal::Paste {
                    self.copy_file(&to);
                }
                self.xlip.tidy();
                let bytes = std::fs::metadata(&to).map_or(0, |m| m.len());
                let what = match goal {
                    Goal::Paste => "Copied, ready to paste",
                    Goal::Drag => "Ready to drag",
                    Goal::Save => &saved,
                };
                format!("{what}: {}", view::size(bytes))
            }
            Err(why) if why == "stopped" => String::new(),
            Err(why) => format!("No copy was made: {why}"),
        };
        match self.xlip.panel.as_mut() {
            Some(p) => {
                p.making = None;
                p.note = note;
                p.list(&self.xlip.store.stars);
            }
            None => {
                self.xlip.worker = None;
                if !note.is_empty() {
                    self.spawn_detached(&["notify-send".into(), "-a".into(), "xlip".into(), "--".into(), note]);
                }
            }
        }
    }

    fn copy_file(&mut self, path: &Path) {
        if self.xlip.pasted.as_ref().is_some_and(|dir| path.starts_with(dir)) {
            pasted::renew(path, SystemTime::now());
        }
        if self.offer_file(path) {
            return;
        }
        // Where only who has the keyboard may, a program that gets it for a
        // moment does it.
        self.spawn_detached(&["wl-copy".into(), "-t".into(), "text/uri-list".into(), "--".into(), drag::uri(path)]);
    }

    /// Makes what was set up of the open clip.
    fn make(&mut self, goal: Goal) {
        let Some(dir) = self.xlip.place(goal) else { return };
        let Some(p) = self.xlip.panel.as_ref() else { return };
        let (Some(clip), Some((file, _)), Some(of)) = (p.path().cloned(), p.own(), p.source()) else { return };
        let edit = p.edit(&of).asked();
        if of.is_sound() && !edit.sounds() {
            return self.xlip_note("There is nothing to be heard in it");
        }
        let name = clip.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        // (That a project is of several, and cut, goes without saying.)
        let named = if p.works.base(&clip).is_some() { edit.uncut(&of) } else { edit.clone() };
        let to = free_name(&dir, &edit::name(&name, &named, &of), of.kind());
        let started = self.xlip.worker.as_mut().is_some_and(|w| w.make(file, edit.clone(), of, to.clone()));
        if started {
            self.xlip.making = Some((Made { clip, edit, to }, goal));
        }
        if let Some(p) = self.xlip.panel.as_mut().filter(|_| started) {
            p.making = Some(0.0);
            p.note.clear();
        }
    }

    fn copy_clip(&mut self) {
        match self.xlip.shared() {
            Some(path) => {
                self.copy_file(&path);
                self.xlip_note("Copied, ready to paste");
            }
            None => self.make(Goal::Paste),
        }
    }

    /// Puts the open clip, as it was set up, among the user's files.
    fn save_clip(&mut self) {
        let Some(there) = self.xlip.shared() else { return self.make(Goal::Save) };
        let Some(dir) = self.xlip.place(Goal::Save) else { return };
        if self.xlip.panel.as_ref().is_some_and(|p| p.own().is_some_and(|o| o.0 == there)) {
            return self.xlip_note("Nothing to save: it is as it was recorded");
        }
        if there.starts_with(&dir) {
            return self.xlip_note(&format!("It is in {} already", self.saves_in()));
        }
        // Made to be pasted, and good to be kept as it is.
        let part = |name: Option<&std::ffi::OsStr>| name.unwrap_or_default().to_string_lossy().to_string();
        let to = free_name(&dir, &part(there.file_stem()), &part(there.extension()));
        if pasted::keep(&there, &to).is_err() {
            return self.make(Goal::Save);
        }
        let bytes = std::fs::metadata(&to).map_or(0, |m| m.len());
        if let Some(made) = self.xlip.made.as_mut() {
            made.to = to;
        }
        if let Some(p) = self.xlip.panel.as_mut() {
            p.list(&self.xlip.store.stars);
        }
        self.xlip_note(&format!("Saved in {}: {}", self.saves_in(), view::size(bytes)));
    }

    /// What the folder is called that copies of what is open are saved in.
    fn saves_in(&self) -> &'static str {
        if self.xlip.panel.as_ref().is_some_and(|p| p.is_sound()) { SOUNDS_SAVED } else { CLIPS_SAVED }
    }

    fn xlip_note(&mut self, note: &str) {
        if let Some(p) = self.xlip.panel.as_mut() {
            p.note = note.into();
        }
        self.dirty_xlip();
    }

    fn select_clip(&mut self, i: usize) {
        self.pause();
        let Some(p) = self.xlip.panel.as_mut() else { return };
        p.sel = i.min(p.clips.len().saturating_sub(1));
        let open = p.path().cloned();
        if p.works.end_single(open.as_deref()) {
            p.lay_out(open);
            p.keep_works();
        }
        p.show_selected(false);
        (p.frame, p.naming, p.ask, p.seek, p.at) = (None, None, None, None, 0.0);
        (p.pick, p.sharing, p.snap, p.landing) = (Pick::Nothing, false, None, None);
        p.skim.leave();
        (p.roll, p.pull, p.writing) = (Roll::default(), None, None);
        p.choosing = None;
        p.typing = false;
        p.typed.clear();
        p.note.clear();
        self.opened_clip();
        self.dirty_xlip();
    }

    pub(super) fn xlip_move(&mut self, by: i32) {
        if let Some(p) = &self.xlip.panel {
            let to = p.sel.saturating_add_signed(by as isize);
            if to.min(p.clips.len().saturating_sub(1)) != p.sel {
                self.select_clip(to);
            }
        }
    }

    /// Three rows of clips up or down.
    fn xlip_page(&mut self, down: bool) {
        let Some(rows) = self.xlip.panel.as_ref().map(|p| 3 * p.rows().columns as i32) else { return };
        self.xlip_move(if down { rows } else { -rows });
    }

    /// Shows `tab`, its player with pictures of its own size.
    fn show_tab(&mut self, tab: Tab) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        p.keys = false;
        if p.tab == tab {
            p.adding = None;
            return;
        }
        p.end_writing();
        (p.tab, p.pick, p.sharing, p.keying, p.snap, p.adding) = (tab, Pick::Nothing, false, None, None, None);
        (p.choosing, p.framing) = (None, false);
        if tab == Tab::Clips {
            p.roll = Roll::default();
            // The projects may be of other clips now.
            let open = p.path().cloned();
            p.lay_out(open);
        }
        if tab == Tab::Recorder {
            self.pause();
        } else {
            self.fit_player();
        }
    }

    /// Asks for pictures of the size the player has now.
    fn fit_player(&mut self) {
        let Some(p) = self.xlip.panel.as_mut().filter(|p| p.source().is_some()) else { return };
        if let Some(o) = self.outs.get(p.out) {
            if o.screen_w != 0 {
                p.fit_frames(&p.shape(o.screen(), &self.panels), o.drop(Kind::Xlip).surf.sc());
            }
        }
        let at = p.at;
        self.seek(at);
    }

    /// What xic records with, if it is xic and can.
    fn recorder(&self) -> Option<Recorder> {
        let settings = self.backend.as_ref()?.settings();
        let value = |name: &str| settings.iter().find(|s| s.name == name).map(|s| s.value.clone());
        let on = value("clips")? == "on";
        let is = |name: &str| value(name).is_some_and(|v| v == "on");
        let alone = value("sound-key").map(|key| Alone { on: is("sound-clips"), key, microphone: is("sound-microphone") });
        Some(Recorder { on, key: value("clip-key")?, record: value("record-key"), recording: self.recording.is_some(), seconds: value("clip-seconds")?, megabits: value("clip-megabits")?, rate: value("clip-rate"), sound: value("clip-sound")?, microphone: value("clip-microphone")? == "on", alone })
    }

    fn set_recorder(&mut self, name: &str, value: &str) {
        if let Some(b) = self.backend.as_mut() {
            b.keep_setting(name, value);
        }
    }

    /// One step of a number of xic's, within what it says it takes.
    fn step_recorder(&mut self, name: &str, by: f64, up: bool) {
        let Some(s) = self.backend.as_ref().and_then(|b| b.settings().iter().find(|s| s.name == name)) else { return };
        let mut range = s.shape.split(' ').skip(1).filter_map(|n| n.parse::<f64>().ok());
        let (Some(least), Some(most), Ok(now)) = (range.next(), range.next(), s.value.parse::<f64>()) else { return };
        let next = (now + if up { by } else { -by }).clamp(least, most);
        self.set_recorder(name, &next.to_string());
    }

    /// While the save key is being picked, the next key is it.
    pub(crate) fn xlip_key_raw(&mut self, code: u32) -> bool {
        let Some(which) = self.xlip.panel.as_ref().and_then(|p| p.keying) else { return false };
        // Nothing for Shift, Ctrl and the like alone: the key is still to come.
        let Some(combo) = self.keyboard.bind_combo(code) else { return true };
        if let Some(p) = self.xlip.panel.as_mut() {
            p.keying = None;
        }
        const ESCAPE: u32 = 1;
        if code != ESCAPE {
            let held = combo.rsplit_once('+').map_or(String::new(), |(held, _)| format!("{held}+"));
            match (key_name(code), self.backend.as_ref()) {
                (Some(key), Some(b)) => {
                    let wanted = format!("{held}{key}");
                    b.set_setting(which.setting(), &wanted);
                    self.xlip.key = Some((which, wanted, Instant::now()));
                }
                _ => self.xlip_note("That key cannot be used"),
            }
        }
        self.dirty_xlip();
        true
    }

    /// Keeps the key xic was asked to take once it has, or says it did not.
    fn wait_for_key(&mut self) {
        let Some((which, wanted, asked)) = self.xlip.key.clone() else { return };
        let taken = self.recorder().filter(|r| r.key_of(which) == Some(&wanted));
        if let Some(rec) = taken {
            self.xlip.key = None;
            self.set_recorder(which.setting(), &wanted);
            let (switch, said) = key_taken(which, &wanted, &rec);
            if let Some(switch) = switch {
                self.set_recorder(switch, "on");
            }
            self.xlip_note(&said);
        } else if asked.elapsed() > KEY_WAIT {
            self.xlip.key = None;
            self.xlip_note(&format!("{wanted} is in use, or needed for typing: add Mod, Ctrl or Alt"));
        }
    }

    /// xic said something; its settings may be shown here.
    pub(super) fn xlip_heard(&mut self) {
        self.wait_for_key();
        self.xlip_refresh();
        self.dirty_xlip();
    }

    /// Now and then: lets go what the user's rules no longer keep. Not while
    /// xlip is open or a copy is made of a clip.
    pub(super) fn xlip_tick(&mut self) {
        let x = &mut self.xlip;
        let due = x.swept.is_none_or(|t| t.elapsed() >= SWEEP);
        if x.panel.is_some() || x.making.is_some() || !due {
            return;
        }
        x.swept = Some(Instant::now());
        x.tidy();
        if x.store.rules == Rules::default() {
            return;
        }
        let (Some(dir), store, needed) = (folder(), x.store.clone(), x.works.needed()) else { return };
        // Freeing a few hundred MB can keep the disk busy.
        let _ = std::thread::Builder::new().name("xiq-xlip-sweep".into()).spawn(move || sweep(&dir, &store.stars, &needed, store.rules));
    }

    /// Sets the rules, asking first if files would go at once.
    fn set_rules(&mut self, rules: Rules) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let gone = keep::doomed(&everything(&p.dir, &self.xlip.store.stars, &p.works.needed()), rules, wallpaper::unix_now()).len();
        if gone > 0 {
            p.ask = Some(Ask::Rules(rules, gone));
            return;
        }
        p.ask = None;
        self.xlip.store.rules = rules;
        self.xlip.store.save();
    }

    fn answer(&mut self, yes: bool) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        match p.ask.take().filter(|_| yes) {
            Some(Ask::Delete(path, _)) => {
                self.pause();
                // (A project's file is as good as gone.)
                let project = self.xlip.panel.as_ref().is_some_and(|p| p.works.base(&path).is_some());
                let gone = if project { Ok(()) } else { std::fs::remove_file(&path) };
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let Some(p) = self.xlip.panel.as_mut() else { return };
                match gone {
                    Ok(()) => {
                        p.works.forget(&path);
                        if self.xlip.store.stars.remove(&name) {
                            self.xlip.store.save();
                        }
                        p.list(&self.xlip.store.stars);
                        self.select_clip(self.xlip.panel.as_ref().map_or(0, |p| p.sel));
                        self.xlip_note("Deleted");
                    }
                    Err(e) => p.note = format!("Not deleted: {e}"),
                }
            }
            Some(Ask::Rules(rules, _)) => {
                self.xlip.store.rules = rules;
                self.xlip.store.save();
                sweep(&p.dir, &self.xlip.store.stars, &p.works.needed(), rules);
                p.list(&self.xlip.store.stars);
                self.select_clip(self.xlip.panel.as_ref().map_or(0, |p| p.sel));
            }
            None => {}
        }
    }

    fn star(&mut self) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let Some(clip) = p.clips.get_mut(p.sel) else { return };
        if clip.project {
            return self.xlip_note("A project is kept until you delete it");
        }
        clip.starred = !clip.starred;
        let name = clip.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        match clip.starred {
            true => drop(self.xlip.store.stars.insert(name)),
            false => drop(self.xlip.store.stars.remove(&name)),
        }
        self.xlip.store.save();
        let open = p.path().cloned();
        gallery::arrange(&mut p.clips);
        p.sel = open.and_then(|o| p.clips.iter().position(|c| c.path == o)).unwrap_or(0);
        p.glance = None;
        p.show_selected(false);
    }

    /// Gives the open clip the name that was typed.
    fn rename(&mut self) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let (Some(name), Some(from)) = (p.naming.take(), p.path().cloned()) else { return };
        let Some(to) = renamed(&from, &name).filter(|to| *to != from) else { return };
        // Never over another one.
        let named_so = to.exists() || p.works.base(&to).is_some();
        let done = match p.works.base(&from) {
            Some(_) if named_so => Err(std::io::ErrorKind::AlreadyExists.into()),
            Some(_) => Ok(()),
            None => std::fs::hard_link(&from, &to).and_then(|()| std::fs::remove_file(&from)),
        };
        if let Err(e) = done {
            p.note = if to.exists() || named_so { "There is one of that name".into() } else { format!("Not renamed: {e}") };
            return;
        }
        let named = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if self.xlip.store.stars.remove(&named(&from)) {
            self.xlip.store.stars.insert(named(&to));
            self.xlip.store.save();
        }
        p.works.renamed(&from, &to);
        if let Some(found) = p.found.remove(&from) {
            p.found.insert(to.clone(), found);
        }
        p.reels.renamed(&from, &to);
        p.heard.renamed(&from, &to);
        p.clips[p.sel].path = to;
        p.list(&self.xlip.store.stars);
    }

    /// A press on `hit`, at `x`, `y`.
    pub(super) fn xlip_press(&mut self, hit: Hit, x: f64, y: f64) {
        let Target::Clip(act) = hit.target else { return };
        let Some(p) = self.xlip.panel.as_mut() else { return };
        (p.deed, p.wheeled, p.was_at) = (p.deed + 1, None, p.at);
        if !matches!(act, Act::Yes | Act::No | Act::Days(_) | Act::Gigabytes(_)) {
            p.ask = None;
        }
        let act = p.wrote(act);
        if pick::is_about_a_pick(act) {
            p.sharing = false;
        }
        if p.naming.is_some() && act != Act::Rename {
            self.rename();
        }
        if self.more_pressed(act, hit.track, x) {
            self.picked();
            return self.dirty_xlip();
        }
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let hold = match act {
            Act::Start => Some(Hold::Start),
            Act::End => Some(Hold::End),
            Act::Strip => Some(p.grab_strip(p.second(hit.track, x))),
            Act::Piece(k) => p.grab_piece(k, p.second(hit.track, x)),
            Act::CutEdge(..) | Act::Seam(_) | Act::Meet(_) | Act::MeetEnd(..) => p.grab_cut(act, p.second(hit.track, x)),
            Act::Opening(start) => Some(Hold::Opening(start)),
            Act::Blocks(sort) => Some(Hold::Blocks(sort, p.second(hit.track, x))),
            Act::Block(sort, k) => {
                let (at, of) = (p.second(hit.track, x), p.source());
                p.pick = Pick::Block(sort, k as usize);
                let from = of.and_then(|of| p.picked_span(&of)).map_or(at, |s| s.0);
                Some(Hold::Block { sort, k, grip: at - from, at, moved: false })
            }
            Act::BlockEnd(sort, k, start) => {
                p.pick = Pick::Block(sort, k as usize);
                Some(Hold::BlockEnd(sort, k, start))
            }
            Act::Frame | Act::FrameCorner(_) => p.grab_frame(act, x, y),
            Act::Title(_) | Act::TitleCorner(_) => p.grab_title(act, hit.track, x, y),
            Act::Lane(k) => Some(Hold::Lane(k, p.second(hit.track, x))),
            Act::Volume(k) => {
                p.touch_track(k);
                Some(Hold::Volume(k))
            }
            Act::PartStart | Act::PartEnd => Some(Hold::Edge(act == Act::PartStart)),
            Act::Corner(start) => Some(Hold::Corner(start)),
            Act::Ruler => Some(Hold::Ruler),
            Act::Roll => Some(p.grip(hit.track, x)),
            Act::RollEnd(start) => Some(Hold::RollEnd(start)),
            Act::Closer => Some(Hold::Closer),
            Act::Card(_) | Act::Player => Some(Hold::Take { act, x, y }),
            _ => None,
        };
        if let Some(hold) = hold {
            p.hold = Some((hold, hit.track));
            if let (Hold::Edge(_), Some(of), Some(q)) = (hold, p.source(), p.part()) {
                p.before = p.edit(&of).voices.get(q.track).cloned();
            }
            if let Hold::Mark(at) | Hold::Lane(_, at) | Hold::Blocks(_, at) = hold {
                p.pick = Pick::Nothing;
                self.seek(at);
            }
            if let Hold::Block { at, .. } | Hold::Carry { at, .. } = hold {
                self.seek(at);
            }
            if matches!(hold, Hold::Volume(_) | Hold::Ruler | Hold::Closer) {
                self.xlip_motion(x, y);
            }
            if matches!(hold, Hold::Start | Hold::End | Hold::BlockEnd(..) | Hold::FrameCorner(..) | Hold::Title { .. } | Hold::TitleCorner { .. }) {
                self.pause();
            }
        } else {
            self.xlip_act(act);
        }
        self.picked();
        self.dirty_xlip();
    }

    /// The pointer moved; true if a held button makes that xlip's alone.
    pub(super) fn xlip_motion(&mut self, x: f64, y: f64) -> bool {
        let held = self.xlip_moved(x, y);
        if held {
            self.picked();
        }
        held
    }

    fn xlip_moved(&mut self, x: f64, y: f64) -> bool {
        let Some(p) = self.xlip.panel.as_mut() else { return false };
        let Some((hold, track)) = p.hold else {
            self.skim(x);
            return false;
        };
        if matches!(hold, Hold::Roll(_) | Hold::RollEnd(_) | Hold::Closer) {
            p.pull_roll(hold, track, x);
            self.dirty_xlip();
            return true;
        }
        if let Hold::Frame { .. } | Hold::FrameCorner(..) = hold {
            self.frame_motion(hold, track, x, y);
            return true;
        }
        if let Hold::Title { .. } | Hold::TitleCorner { .. } = hold {
            self.title_motion(hold, track, x, y);
            return true;
        }
        let of = p.source();
        let along = !matches!(hold, Hold::Take { .. } | Hold::Volume(_) | Hold::Corner(_));
        let past = x < track.x as f64 || x > track.right() as f64;
        p.pull = (along && past && !p.roll.is_all()).then_some((x, y));
        let shown = of.as_ref().map_or(1.0, |of| p.shown(of).length());
        let at = p.second(track, x);
        let far = |from: f64| (at - from).abs() / shown * track.w as f64 >= DRAG_PX;
        // What moves is no edge to keep to.
        let edit = of.as_ref().map(|of| p.edit(of));
        let cut = |k: u8| edit.as_ref().and_then(|e| e.cuts.get(k as usize).copied());
        let moves = match (hold, &edit, p.part()) {
            (Hold::Start, Some(e), _) => vec![e.start],
            (Hold::End, Some(e), _) => vec![e.end],
            (Hold::Edge(_), _, Some(q)) => vec![q.from, q.to],
            (Hold::BlockEnd(..), Some(_), _) => of.as_ref().and_then(|of| p.picked_span(of)).map_or(vec![], |s| vec![s.0, s.1]),
            (Hold::CutEdge(k, _) | Hold::Seam { k, .. }, ..) => cut(k).map_or(vec![], |c| vec![c.from, c.to]),
            _ => vec![],
        };
        let keeps = matches!(hold, Hold::Start | Hold::End | Hold::Edge(_) | Hold::Ruler | Hold::BlockEnd(..) | Hold::CutEdge(..) | Hold::Seam { .. }) || matches!(hold, Hold::Mark(from) | Hold::Lane(_, from) | Hold::Blocks(_, from) if far(from));
        p.snap = if keeps { p.snapped(at, track, &moves) } else { None };
        let at = p.snap.unwrap_or(at);
        let from = |from: f64| p.snapped(from, track, &[]).unwrap_or(from);
        match hold {
            Hold::Volume(k) => {
                self.voice(k, |v| v.volume = mixer::level(track, x));
                self.dirty_xlip();
                return true;
            }
            Hold::Corner(start) => {
                if let Some(q) = p.part() {
                    let takes = if start { at - q.from } else { q.to - at };
                    let tenths = (takes.clamp(0.0, q.to - q.from) * 10.0).round() as u32;
                    self.change_part(|q| q.fade = tenths);
                }
                self.dirty_xlip();
                return true;
            }
            Hold::Ruler | Hold::Roll(_) | Hold::RollEnd(_) | Hold::Closer | Hold::Frame { .. } | Hold::FrameCorner(..) | Hold::Title { .. } | Hold::TitleCorner { .. } => {}
            Hold::Carry { .. } | Hold::CutEdge(..) | Hold::Seam { .. } | Hold::Meet { .. } | Hold::MeetEnd { .. } | Hold::Opening(_) => {
                self.strip_motion(hold, track, at);
                return true;
            }
            Hold::Blocks(sort, pressed) => {
                let pressed = from(pressed);
                p.draw_block(sort, pressed.min(at), pressed.max(at));
            }
            Hold::Block { sort, k, grip, at: pressed, moved } => {
                if !moved && !far(pressed) {
                    return true;
                }
                p.hold = Some((Hold::Block { sort, k, grip, at: pressed, moved: true }, track));
                p.move_block((sort, k as usize), at - grip, track);
            }
            Hold::BlockEnd(sort, k, start) => p.pull_block((sort, k as usize), start, at),
            Hold::Lane(k, pressed) => {
                let pressed = from(pressed);
                if far(pressed) || p.part().is_some() {
                    p.pick = Pick::Sound(Picked { track: k as usize, from: pressed.min(at), to: pressed.max(at) });
                }
            }
            Hold::Edge(start) => {
                self.pull_edge(start, at);
                self.dirty_xlip();
                return true;
            }
            Hold::Start => p.change(|e, _| e.set_start(at)),
            Hold::End => p.change(|e, of| e.set_end(at, of)),
            Hold::Mark(pressed) => {
                let pressed = from(pressed);
                if far(pressed) || p.mark().is_some() {
                    p.pick = Pick::Part(pressed.min(at), pressed.max(at));
                }
            }
            Hold::Take { act, x: x0, y: y0 } => {
                if p.adding.is_none() && (x - x0).hypot(y - y0) >= DRAG_PX {
                    p.hold = None;
                    self.take_out(act);
                }
                return true;
            }
        }
        let at = match (hold, of) {
            (Hold::Start, Some(of)) => p.edit(&of).start,
            (Hold::End, Some(of)) => p.edit(&of).end,
            (Hold::Block { .. } | Hold::BlockEnd(_, _, true), Some(of)) => p.picked_span(&of).map_or(at, |s| s.0),
            (Hold::BlockEnd(_, _, false), Some(of)) => p.picked_span(&of).map_or(at, |s| s.1),
            _ => at,
        };
        self.seek(at);
        true
    }

    /// The button was let go; true if xlip was holding on to something.
    pub(super) fn xlip_release(&mut self) -> bool {
        let Some((hold, _)) = self.xlip.panel.as_mut().and_then(|p| p.hold.take()) else { return false };
        match (hold, self.xlip.panel.as_mut()) {
            // A click on one of several is for that one.
            (Hold::Carry { from, to, moved: false, .. }, Some(p)) => p.pick = Pick::Part(from, to),
            (Hold::Carry { .. }, _) => self.land(),
            _ => {}
        }
        self.let_go(hold);
        self.picked();
        self.dirty_xlip();
        true
    }

    /// What was held is let go of where it is now.
    fn let_go(&mut self, hold: Hold) {
        if let Some(p) = self.xlip.panel.as_mut() {
            (p.snap, p.pull) = (None, None);
            if p.resumes {
                self.play();
            }
        }
        if let (Hold::Mark(at), Some(p)) = (hold, self.xlip.panel.as_mut().filter(|p| p.tab == Tab::Edit && p.mark().is_none())) {
            // A click on one of several parts picks it.
            let edit = p.source().map(|of| p.edit(&of));
            let part = edit.and_then(|e| e.piece(at).filter(|part| *part != (e.start, e.end)));
            p.pick = part.map_or(Pick::Nothing, |(a, b)| Pick::Part(a, b));
        }
        if let (Hold::Lane(k, at), Some(p)) = (hold, self.xlip.panel.as_mut()) {
            // A click, not a drag: it picks the part that is there.
            if let (None, Some(of)) = (p.part(), p.source()) {
                let there = p.edit(&of).voices.get(k as usize).and_then(|v| v.parts.iter().find(|q| (q.from..q.to).contains(&at)).copied());
                p.pick = there.map_or(Pick::Nothing, |q| Pick::Sound(Picked { track: k as usize, from: q.from, to: q.to }));
            }
        }
        if let (Hold::Blocks(sort, at), Some(p)) = (hold, self.xlip.panel.as_mut()) {
            if p.block(sort).is_none() {
                p.add_block(sort, at, None);
            }
            // What is new is to be written, or chosen.
            match p.block(sort) {
                Some(_) if sort == Sort::Texts => p.writing = Some(true),
                None if sort == Sort::Songs => self.choose_song(at),
                _ => {}
            }
        }
        if let (Hold::Title { moved: false, again: true, .. }, Some(p)) = (hold, self.xlip.panel.as_mut().filter(|p| p.writing.is_none())) {
            // A click on one that is picked changes what it says.
            p.writing = Some(false);
        }
        if matches!(hold, Hold::Blocks(..) | Hold::Block { .. } | Hold::BlockEnd(..)) {
            self.replay();
        }
        let clicked = match hold {
            Hold::Take { act, .. } => Some(act),
            Hold::Frame { moved: false, .. } => Some(Act::Player),
            _ => None,
        };
        if let Some(act) = clicked {
            match act {
                Act::Card(i) if self.xlip.panel.as_ref().is_some_and(|p| p.adding.is_some()) => {
                    self.xlip.panel.iter_mut().for_each(|p| p.pick_added(i as usize));
                }
                Act::Card(i) => {
                    // The second of two clicks opens it to be edited.
                    let Some(p) = self.xlip.panel.as_mut() else { return };
                    let twice = p.sel == i as usize && p.clicked.take().is_some_and(|t| t.elapsed() < TWICE);
                    if !twice {
                        p.clicked = Some(Instant::now());
                        self.select_clip(i as usize);
                    } else {
                        self.show_tab(Tab::Edit);
                    }
                }
                _ => {
                    // The first of two has paused or played: the second undoes that.
                    self.xlip_act(Act::Player);
                    let Some(p) = self.xlip.panel.as_mut() else { return };
                    match p.clicked.take().is_some_and(|t| t.elapsed() < TWICE) {
                        true => self.watch(),
                        false => p.clicked = Some(Instant::now()),
                    }
                }
            }
        }
    }

    /// Between the editor and the large view, playing on if it plays.
    fn watch(&mut self) {
        let Some(p) = self.xlip.panel.as_mut().filter(|p| p.source().is_some()) else { return };
        p.large = !p.large;
        self.fit_player();
    }

    /// A clip is pulled out: it goes with the pointer, if it is there to go.
    fn take_out(&mut self, act: Act) {
        if let (Act::Card(i), Some(p)) = (act, &self.xlip.panel) {
            if i as usize != p.sel {
                self.select_clip(i as usize);
            }
        }
        let Some(path) = self.xlip.shared() else {
            if self.xlip.making.is_none() {
                self.make(Goal::Drag);
                self.xlip_note("Being made: drag it once it is done");
            }
            return;
        };
        let still = self.xlip.panel.as_ref().and_then(|p| p.found.get(p.path()?)?.as_ref().map(|f| f.1.clone()));
        let still = still.and_then(|look| if let Look::Still(px) = look { Some(px) } else { None });
        if let Some(qh) = self.qh.clone() {
            if !self.drag_out(&path, still, &qh) {
                self.xlip_note("Dragging does not work here: use Copy");
            }
        }
    }

    fn xlip_act(&mut self, act: Act) {
        let rules = match self.xlip.panel.as_ref().and_then(|p| p.ask.as_ref()) {
            Some(Ask::Rules(asked, _)) => *asked,
            _ => self.xlip.store.rules,
        };
        if let Some(p) = self.xlip.panel.as_mut().filter(|_| pick::is_about_a_pick(act)) {
            p.sharing = false;
        }
        if wave::needs_a_picture(act) && self.xlip.panel.as_ref().is_some_and(|p| p.is_sound()) {
            return self.xlip_note(UNSEEN);
        }
        if let (Act::Voice(k) | Act::Level(k), Some(p)) = (act, self.xlip.panel.as_mut()) {
            p.touch_track(k);
        }
        match act {
            Act::Player => match self.xlip.panel.as_ref().is_some_and(|p| p.playing) {
                true => self.pause(),
                false => self.play(),
            },
            Act::Copy => self.copy_clip(),
            Act::Make => self.save_clip(),
            Act::Board => self.sound_to_board(),
            Act::Stop => self.xlip.worker.iter().for_each(|w| w.cancel()),
            Act::Star => self.star(),
            Act::Yes => self.answer(true),
            Act::No => self.answer(false),
            Act::Record => {
                let on = self.recorder().is_some_and(|r| r.on);
                self.set_recorder("clips", if on { "off" } else { "on" });
            }
            Act::RecordNow if self.recording.is_some() => self.record(),
            Act::RecordNow => {
                // What is to be recorded is picked on a picture of the
                // screen, which xlip is not to be on.
                self.xlip.record_next = true;
                self.close_xlip();
            }
            Act::Smooth(k) => self.set_recorder("clip-rate", view::SMOOTH[k as usize % view::SMOOTH.len()].0),
            Act::Whose(k) => self.set_recorder("clip-sound", view::SOUNDS[k as usize % view::SOUNDS.len()].0),
            Act::Microphone => {
                let on = self.recorder().is_some_and(|r| r.microphone);
                self.set_recorder("clip-microphone", if on { "off" } else { "on" });
            }
            Act::OnlySound => {
                let on = self.recorder().and_then(|r| r.alone).is_some_and(|a| a.on);
                self.set_recorder("sound-clips", if on { "off" } else { "on" });
            }
            Act::OnlySoundVoice => {
                let on = self.recorder().and_then(|r| r.alone).is_some_and(|a| a.microphone);
                self.set_recorder("sound-microphone", if on { "off" } else { "on" });
            }
            Act::Voice(k) => self.voice(k, |v| v.on = !v.on),
            Act::Track(k) => {
                let track = Pick::Track(k as usize);
                self.xlip.panel.iter_mut().for_each(|p| p.pick = if p.pick == track { Pick::Nothing } else { track });
            }
            Act::Share => self.xlip.panel.iter_mut().for_each(|p| p.sharing = !p.sharing),
            Act::Louder(k, up) => self.louder(k, if up { 5 } else { -5 }),
            Act::Level(k) => self.voice(k, |v| v.volume = 100),
            Act::Quick(quick) => {
                let count = self.xlip.panel.as_ref().and_then(|p| p.source()).map_or(0, |of| of.tracks.len());
                for (k, new) in mixer::voices(count, quick as usize).into_iter().enumerate() {
                    self.voice(k as u8, |v| *v = new);
                }
            }
            Act::Mute => self.change_part(|q| q.percent = if q.percent == 0 { 100 } else { 0 }),
            Act::PartLevel(up) => self.change_part(|q| q.percent = stepped(&LEVELS, Some(q.percent), up).unwrap_or(0)),
            Act::PartFade(up) => {
                self.change_part(|q| q.fade = stepped(&FADES, Some(q.fade), up).unwrap_or(0));
            }
            Act::Alone => self.alone(),
            Act::Hush => self.hush(),
            Act::Undo | Act::Redo => self.undo(act == Act::Undo),
            Act::FadeIn | Act::FadeOut => self.fade_track(act == Act::FadeIn),
            Act::Seconds(up) => self.step_recorder("clip-seconds", 10.0, up),
            Act::Quality(up) => self.step_recorder("clip-megabits", 10.0, up),
            Act::Days(up) => self.set_rules(Rules { days: stepped(&DAYS, rules.days, up), ..rules }),
            Act::Gigabytes(up) => self.set_rules(Rules { gigabytes: stepped(&GIGABYTES, rules.gigabytes, up), ..rules }),
            Act::Crop | Act::AddZoom | Act::Shape(_) | Act::Whole | Act::FrameBy(_) | Act::Ease(_) | Act::BlockGone => self.frame_act(act),
            Act::Keys => self.show_keys(),
            Act::AddClips | Act::Added | Act::AddNone | Act::Swap(_) | Act::Twice | Act::Even => self.join_act(act),
            Act::AddText | Act::Write | Act::TextSize(_) | Act::TextLook(_) | Act::TextColour(_) | Act::TextFade(_) => self.text_act(act),
            Act::AddMusic | Act::NoMusic | Act::Song(_) | Act::Listen(_) | Act::SongLevel(_) | Act::SongSkip(_) | Act::SongFade(_) | Act::SongBeats(_) => self.song_act(act),
            other => self.edit_clip(other),
        }
        self.picked();
        self.dirty_xlip();
    }

    /// Changes what is taken of a track; what plays goes on, as it is now.
    fn voice(&mut self, k: u8, change: impl FnOnce(&mut Voice)) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        p.change(|e, _| {
            if let Some(voice) = e.voices.get_mut(k as usize) {
                change(voice);
            }
        });
        if let (Some(of), Some(w)) = (p.source(), &self.xlip.worker) {
            w.gains.set(&p.edit(&of).gains());
        }
    }

    /// A track that much louder or quieter.
    fn louder(&mut self, k: u8, by: i32) {
        self.voice(k, |v| v.volume = v.volume.saturating_add_signed(by).min(LOUDEST));
    }

    /// Changes the part picked out, which begins with its first change.
    fn change_part(&mut self, change: impl FnOnce(&mut Part)) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let (Some(of), Some(q)) = (p.source(), p.part()) else { return };
        let mut part = q.part(&p.edit(&of), p.fade);
        change(&mut part);
        p.fade = part.fade;
        self.voice(q.track as u8, |v| {
            // What is to be heard there is wanted.
            v.on |= part.percent > 0;
            v.put(part);
        });
    }

    /// The part picked out starts, or ends, at `at`.
    fn pull_edge(&mut self, start: bool, at: f64) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let (Some(of), Some(q), Some(before)) = (p.source(), p.part(), p.before.clone()) else { return };
        let old = before.part(q.from, q.to).copied();
        const APART: f64 = 0.1;
        let to = match start {
            true => Picked { from: at.min(q.to - APART).max(0.0), ..q },
            false => Picked { to: at.max(q.from + APART).min(of.length), ..q },
        };
        let now = p.edit(&of).voices.get(q.track).and_then(|v| v.part(q.from, q.to)).copied();
        p.pick = Pick::Sound(to);
        // From how it was before it was pulled, so that others it passes over
        // are there again when it goes back.
        let mut clean = before;
        if let Some(old) = old {
            clean.clear(old.from, old.to);
        }
        p.before = Some(clean.clone());
        self.voice(q.track as u8, |v| {
            *v = clean;
            if let Some(now) = now {
                v.put(Part { from: to.from, to: to.to, ..now });
            }
        });
    }

    /// The track comes in over the part picked out, with nothing of it before;
    /// or goes out over it, with nothing after.
    fn fade_track(&mut self, comes: bool) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let (Some(of), Some(q)) = (p.source(), p.part()) else { return };
        let whole = if comes { Picked { from: 0.0, ..q } } else { Picked { to: of.length, ..q } };
        let fade = ((q.to - q.from) * 10.0).round() as u32;
        p.pick = Pick::Sound(whole);
        self.voice(q.track as u8, |v| {
            v.on = true;
            v.put(Part { from: whole.from, to: whole.to, percent: 0, fade });
        });
    }

    /// Nothing at all is heard in the part marked, or all again.
    fn hush(&mut self) {
        let Some(p) = self.xlip.panel.as_ref() else { return };
        let (Some(of), spans) = (p.source(), p.spans()) else { return };
        let edit = p.edit(&of);
        let silent = !spans.is_empty() && spans.iter().all(|(a, b)| mixer::hushed(&edit, *a, *b));
        let percent = if silent { 100 } else { 0 };
        for k in 0..edit.voices.len() {
            self.voice(k as u8, |v| spans.iter().for_each(|&(from, to)| v.put(Part { from, to, percent, fade: 1 })));
        }
    }

    /// The last change taken back, or done again.
    fn undo(&mut self, back: bool) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        if !p.undo(back) {
            return self.xlip_note(if back { "Nothing to undo" } else { "Nothing to redo" });
        }
        if let (Some(of), Some(w)) = (p.source(), &self.xlip.worker) {
            w.gains.set(&p.edit(&of).gains());
        }
        // What is seen may have another shape now.
        p.framing = p.frames();
        self.fit_player();
    }

    /// Nothing else is heard in the part picked out, or all again.
    fn alone(&mut self) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let (Some(of), Some(q)) = (p.source(), p.part()) else { return };
        let edit = p.edit(&of);
        let percent = if q.alone(&edit) { 100 } else { 0 };
        let part = Part { percent, ..q.part(&edit, p.fade) };
        for k in 0..edit.voices.len() {
            self.voice(k as u8, |v| match k == q.track {
                true => v.on = true,
                false => v.put(part),
            });
        }
    }

    /// The wheel beside the timeline: how loud a track is before its lane, how
    /// close the strip is on its slider, else down the clips.
    pub(super) fn xlip_wheel(&mut self, steps: i32) {
        let hit = self.hit_at();
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let over = hit.and_then(|h| if let Target::Clip(act) = h.target { Some(act) } else { None });
        if over.is_none() || p.wheeled != over {
            (p.deed, p.wheeled) = (p.deed + 1, over);
        }
        match hit.map(|h| h.target) {
            Some(Target::Clip(Act::Voice(k) | Act::Volume(k) | Act::Level(k))) => self.louder(k, -5 * steps),
            Some(Target::Clip(Act::Closer | Act::Zoom(_) | Act::All)) => p.zoom_here(-steps as f64),
            Some(Target::Clip(Act::Frame | Act::FrameCorner(_))) => p.wheel_frame(-steps),
            Some(Target::Clip(Act::Title(k) | Act::TitleCorner(k))) => {
                p.pick = Pick::Block(Sort::Texts, k as usize);
                self.text_act(Act::TextSize(steps < 0));
            }
            Some(Target::Clip(Act::Song(_))) => p.choosing.iter_mut().for_each(|c| c.go(3 * steps as isize)),
            _ if p.tab == Tab::Clips && !p.large => {
                let rows = p.rows();
                p.pos.to((p.pos.target() + steps as f32 * rows.row() / 2.0).clamp(0.0, rows.most(p.grid.1)));
            }
            _ => {}
        }
        self.picked();
        self.dirty_xlip();
    }

    /// The keys that are how loud something is while that is picked; true if
    /// it was one.
    fn lane_key(&mut self, key: &Key) -> bool {
        let Some(p) = self.xlip.panel.as_mut().filter(|p| p.mixes()) else { return false };
        let last = p.source().map_or(0, |of| of.tracks.len().min(crate::services::xlip::sound::MOST).saturating_sub(1));
        let (track, part) = (p.track(), p.part().is_some());
        match (key, track) {
            (Key::Left | Key::Right, None) => self.xlip_act(Act::SongLevel(*key == Key::Right)),
            (Key::Left | Key::Right, _) if part => self.xlip_act(Act::PartLevel(*key == Key::Right)),
            (Key::Left | Key::Right, Some(k)) => self.louder(k as u8, if *key == Key::Right { 5 } else { -5 }),
            (Key::Up, Some(k)) => p.pick = Pick::Track(k.saturating_sub(1)),
            (Key::Down, Some(k)) => p.pick = Pick::Track((k + 1).min(last)),
            (Key::Delete, _) if part => self.change_part(|q| q.percent = 100),
            (Key::Text(t), _) if t == "x" && part => self.xlip_act(Act::Mute),
            (Key::Text(t), Some(k)) if t == "m" => self.xlip_act(Act::Voice(k as u8)),
            _ => return false,
        }
        true
    }

    /// The first track is picked, to be mixed with the keys; or none, if one
    /// is.
    fn mix(&mut self) {
        self.show_tab(Tab::Edit);
        let Some(p) = self.xlip.panel.as_mut() else { return };
        let heard = p.source().is_some_and(|of| !of.tracks.is_empty());
        (p.sharing, p.pick) = match p.track() {
            None if heard => (false, Pick::Track(0)),
            _ => (p.sharing, Pick::Nothing),
        };
        if !heard {
            self.xlip_note("There is no sound in this clip");
        }
    }

    /// What is done to the open clip alone.
    fn edit_clip(&mut self, act: Act) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        p.typing = act == Act::TypeSize && !p.typing;
        if matches!(act, Act::Size(_) | Act::Bits(_) | Act::Exact(_) | Act::TypeSize | Act::Reset) {
            p.typed.clear();
        }
        match act {
            Act::Tab(k) => {
                let tab = TABS[k as usize % TABS.len()];
                // The gear closes what it opened.
                let again = p.tab == tab && tab == Tab::Recorder;
                self.show_tab(if again { Tab::Clips } else { tab });
            }
            Act::Key(which) => p.keying = if p.keying == Some(which) { None } else { Some(which) },
            Act::Rename => p.naming = p.path().map(|path| view::title(path).0).filter(|_| p.naming.is_none()),
            Act::Delete => p.ask = p.path().map(|path| Ask::Delete(path.clone(), if p.works.base(path).is_some() { 0 } else { p.works.with(path) })),
            Act::Speed(k) => {
                let speed = SPEEDS[k as usize % SPEEDS.len()];
                let spans = p.spans();
                p.change(|e, _| {
                    spans.iter().for_each(|(a, b)| e.pace(*a, *b, speed));
                    if spans.is_empty() {
                        e.speed = speed;
                        e.paces.retain(|p| p.speed != speed);
                    }
                });
            }
            Act::CutOut | Act::KeepOnly if matches!(p.pick, Pick::Parts(_)) => self.cut_several(act == Act::KeepOnly),
            Act::KeepOnly => {
                if let Some((a, b)) = p.mark() {
                    p.pick = Pick::Nothing;
                    p.change(|e, of| e.keep_only(a, b, of));
                }
            }
            Act::StartHere | Act::EndHere => self.trim_here(act == Act::StartHere),
            Act::Split => self.split_here(),
            Act::Step(on) => self.step_picture(on),
            Act::Zoom(closer) => p.zoom_here(if closer { 2.0 } else { -2.0 }),
            Act::All => p.all_or_close(),
            Act::Height(k) => p.change(|e, _| e.height = (k as usize).checked_sub(1).and_then(|k| HEIGHTS.get(k)).copied()),
            Act::Rate(k) => p.change(|e, _| e.rate = RATES[k as usize % RATES.len()]),
            Act::Size(k) => {
                let size = (k as usize).checked_sub(1).and_then(|k| SIZES.get(k)).copied();
                p.change(|e, _| e.quality = size.map_or(Quality::Best, Quality::Megabytes));
            }
            Act::TypeSize => {}
            Act::Exact(up) => p.change(|e, of| {
                let own = Edit { quality: Quality::Best, ..e.clone() }.bytes(of).div_ceil(1_000_000) as u32;
                let now = if let Quality::Megabytes(m) = e.quality { Some(m) } else { None };
                e.quality = share::sized(now, own, up).map_or(Quality::Best, Quality::Megabytes);
            }),
            Act::Bits(up) => p.change(|e, of| {
                let own = (of.bytes as f64 * 8e-6 / of.length) as u32;
                let now = if let Quality::Megabits(m) = e.quality { m } else { own.clamp(1, 100) };
                e.quality = Quality::Megabits(stepped(&BITRATES, Some(now), up).unwrap_or(BITRATES[0]));
            }),
            Act::CutOut => {
                if let Some((a, b)) = p.mark() {
                    p.change(|e, _| {
                        e.cut(a, b);
                    });
                    // How its sides are to meet is asked next.
                    let cuts = p.source().map(|of| p.edit(&of).cuts).unwrap_or_default();
                    p.pick = cuts.iter().position(|c| c.from <= a + 1e-6 && c.to >= b - 1e-6).map_or(Pick::Nothing, Pick::Cut);
                }
            }
            Act::PickCut(k) => p.pick = Pick::Cut(k as usize),
            Act::Way(k) => p.change_cuts(|c, _| c.way = join::WAYS[k as usize % join::WAYS.len()].0),
            Act::Takes(up) => p.change_cuts(|c, first| c.takes = stepped(&join::TAKES, Some(first.takes), up).unwrap_or(join::TAKES[0])),
            Act::Opens(up) => p.change(|e, _| e.opens = stepped(&FADES[1..], Some(e.opens), up).unwrap_or(0)),
            Act::Closes(up) => p.change(|e, _| e.closes = stepped(&FADES[1..], Some(e.closes), up).unwrap_or(0)),
            Act::PutBack(k) => {
                p.pick = Pick::Nothing;
                p.change(|e, _| {
                    if (k as usize) < e.cuts.len() {
                        e.cuts.remove(k as usize);
                    }
                });
            }
            Act::Reset => {
                p.pick = Pick::Nothing;
                if let Some((_, own)) = p.own() {
                    p.change(|e, _| *e = Edit::none(&own));
                }
                self.fit_player();
            }
            _ => {}
        }
        // What plays is what would be made.
        if matches!(act, Act::Speed(_) | Act::CutOut | Act::KeepOnly | Act::StartHere | Act::EndHere | Act::Way(_) | Act::Takes(_) | Act::Opens(_) | Act::Closes(_) | Act::PutBack(_) | Act::Reset) {
            self.replay();
        }
    }

    pub(super) fn xlip_key(&mut self, key: Key) {
        self.xlip_typed(key);
        self.picked();
    }

    fn xlip_typed(&mut self, key: Key) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        // All that is written in one go is one deed.
        let goes_on = p.writing == Some(false);
        (p.deed, p.wheeled) = (p.deed + u64::from(!goes_on), None);
        if let Some(name) = p.naming.as_mut() {
            match key {
                Key::Text(t) if name.len() + t.len() <= 120 => name.push_str(&t),
                Key::Backspace => drop(name.pop()),
                Key::BackWord | Key::BackAll => name.clear(),
                Key::Enter => self.rename(),
                Key::Escape => p.naming = None,
                _ => {}
            }
            return self.dirty_xlip();
        }
        if p.typing {
            match key {
                Key::Text(t) if t.bytes().all(|b| b.is_ascii_digit()) => self.type_size(&t),
                Key::Backspace => {
                    p.typed.pop();
                    self.type_size("");
                }
                Key::Enter | Key::Escape => p.typing = false,
                _ => {}
            }
            return self.dirty_xlip();
        }
        if p.ask.is_some() && matches!(key, Key::Enter | Key::Escape) {
            self.answer(key == Key::Enter);
            return self.dirty_xlip();
        }
        if self.writing_key(&key) || self.choosing_key(&key) || self.sheet_key(&key) || self.adding_key(&key) || self.nav_key(&key) || self.lane_key(&key) {
            return self.dirty_xlip();
        }
        let Some(p) = self.xlip.panel.as_mut() else { return };
        match key {
            Key::Escape if p.large => self.watch(),
            Key::Escape if p.sharing => p.sharing = false,
            Key::Escape if p.pick != Pick::Nothing => p.pick = Pick::Nothing,
            Key::Escape if p.tab != Tab::Clips => self.xlip_act(Tab::Clips.act()),
            Key::Undo | Key::Redo => self.undo(key == Key::Undo),
            Key::Tab | Key::BackTab => {
                let to = p.tab.next(if key == Key::Tab { 1 } else { -1 });
                self.show_tab(to);
            }
            Key::Text(t) if matches!(t.as_str(), "[" | "]") && p.tab == Tab::Edit => {
                let by = if t == "]" { 1 } else { -1 };
                let now = p.source().map(|of| p.edit(&of)).map(|e| p.spans().first().map_or(e.speed, |m| e.speed_at((m.0 + m.1) / 2.0))).and_then(|s| SPEEDS.iter().position(|x| *x == s));
                let to = now.unwrap_or(3).saturating_add_signed(by).min(SPEEDS.len() - 1);
                self.xlip_act(Act::Speed(to as u8));
            }
            Key::Escape => self.close_xlip(),
            Key::Left => self.xlip_move(-1),
            Key::Right => self.xlip_move(1),
            Key::Up | Key::Down if p.tab == Tab::Clips => {
                let to = p.rows().beside(p.sel, key == Key::Down);
                if to != p.sel {
                    self.select_clip(to);
                }
            }
            Key::Up => self.xlip_move(-1),
            Key::Down => self.xlip_move(1),
            Key::PageUp => self.xlip_page(false),
            Key::PageDown => self.xlip_page(true),
            Key::Home => self.select_clip(0),
            Key::End => self.select_clip(usize::MAX),
            Key::Enter => self.xlip_act(Act::Copy),
            Key::Delete if p.has_timeline() => self.take_away(),
            Key::Delete => self.xlip_act(Act::Delete),
            Key::Backspace => {
                p.typed.pop();
                self.type_size("");
            }
            Key::Text(t) => match t.as_str() {
                " " => self.xlip_act(Act::Player),
                "+" | "=" => p.zoom_here(2.0),
                "-" => p.zoom_here(-2.0),
                "," | "." => self.step_picture(t == "."),
                "i" => self.trim_here(true),
                "o" => self.trim_here(false),
                "b" => self.xlip_act(Act::Split),
                "x" => self.xlip_act(Act::CutOut),
                "j" => self.xlip_act(Act::AddClips),
                "<" | ">" => self.xlip_act(Act::Swap(t == ">")),
                "d" => self.xlip_act(Act::Twice),
                "a" => self.mix(),
                "e" => self.show_tab(Tab::Edit),
                "p" => {
                    self.show_tab(Tab::Edit);
                    self.xlip_act(Act::Crop);
                }
                // From the clips it only opens the editor.
                "t" if p.tab != Tab::Edit => self.show_tab(Tab::Edit),
                "t" => self.xlip_act(Act::AddText),
                "f" => self.watch(),
                "s" => self.xlip_act(Act::Star),
                "c" => self.xlip_act(Act::Copy),
                "k" => self.xlip_act(Act::Board),
                "r" => self.xlip_act(Act::Rename),
                digit if digit.bytes().all(|b| b.is_ascii_digit()) => self.type_size(digit),
                _ => {}
            },
            _ => {}
        }
        self.dirty_xlip();
    }

    /// One picture on, or back.
    fn step_picture(&mut self, on: bool) {
        self.pause();
        let Some(p) = self.xlip.panel.as_ref() else { return };
        let one = p.source().map_or(FRAME, |of| 1.0 / f64::from(of.rate));
        self.go_to(p.at + if on { one } else { -one });
    }

    /// The clip starts, or ends, at the picture that is shown.
    fn trim_here(&mut self, start: bool) {
        if let Some(p) = self.xlip.panel.as_mut() {
            let at = p.looked_at();
            p.change(|e, of| if start { e.set_start(at) } else { e.set_end(at, of) });
        }
    }

    /// The file is to be no larger than the MB typed.
    fn type_size(&mut self, digit: &str) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        if p.is_sound() {
            if !digit.is_empty() {
                self.xlip_note(UNSEEN);
            }
            return;
        }
        // It is seen as it is typed.
        p.sharing |= p.tab == Tab::Edit && !digit.is_empty();
        if p.typed.len() < 4 {
            p.typed.push_str(digit);
        }
        let size = p.typed.parse::<u32>().ok().filter(|&m| m > 0);
        if size.is_none() {
            p.typed.clear();
        }
        p.change(|e, _| e.quality = size.map_or(Quality::Best, Quality::Megabytes));
    }
}

/// When something was last put into a folder, or taken out.
fn changed(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).and_then(|m| m.modified()).ok()
}

/// The clips and the copies made of them.
fn everything(dir: &Path, stars: &std::collections::BTreeSet<String>, needed: &Needed) -> Vec<Kept> {
    let mut all = list(dir, stars);
    all.iter_mut().for_each(|c| c.used = needed.has(&c.path));
    all.extend(list(&dir.join(COPIES), &Default::default()));
    all
}

fn sweep(dir: &Path, stars: &std::collections::BTreeSet<String>, needed: &Needed, rules: Rules) {
    for path in keep::doomed(&everything(dir, stars, needed), rules, wallpaper::unix_now()) {
        match std::fs::remove_file(&path) {
            Ok(()) => eprintln!("xiq: xlip let go of {}, as set", path.display()),
            Err(e) => eprintln!("xiq: xlip could not delete {}: {e}", path.display()),
        }
    }
}

#[cfg(test)]
mod tests;
