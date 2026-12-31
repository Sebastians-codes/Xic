//! The widget that shows a file.

use std::any::Any;
use std::borrow::Cow;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use qxtui::anim::AnimId;
use qxtui::color::Color;
use qxtui::core::canvas::{Canvas, Part, PartState};
use qxtui::core::keymap::Keymap;
use qxtui::core::theme::ThemeRole;
use qxtui::core::{App, Cancel, Cx, Flags, Graphics, Picture, View, Widget, WidgetId};
use qxtui::render::{TextStyle, width};
use qxtui::terminal::pictures::{Colors, Format as Pixels, Still};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind, PointerShape};
use qxtui::{Point, Rect, Size};

use super::book::Book;
use super::code::{self, Code, Match};
use super::doc::{self, Doc};
use super::find::{self, Find, Typed};
use super::foot::Foot;
use super::kind::{Format, Kind};
use super::load::{self, Body, Looked};
use super::loupe::{Level, Loupe};
use super::media::{Fit, Info, Look};
use super::pages::{self, Pages, Print, Zoom};
use super::pdf;
use super::play::{Note, PLAYERS, Player, Run, Screen, Source};
use super::prose::Prose;
use super::shelf::{Mark, Stand};
use super::stage::{LOUDER, Pointed, Setting, Stage, clock};
use super::text::Text;
use super::thumbs::{Edge, Thumb, Thumbs};
use super::tones::Surface;
use super::tool::Failed;

use media::{Opened, Room, open};
use paper::{Read, Reading};

mod media;
pub use media::NOTCH;
mod paper;

/// Somebody who walks on within this time doesn't want the file decoded.
const SETTLE: Duration = Duration::from_millis(60);
/// How long a picture may take to be drawn for the whole window before that is shown without it.
pub(super) const HOLDS: Duration = Duration::from_millis(150);
/// How long the room has to keep its size before a picture is decoded for it.
const REFIT: Duration = Duration::from_millis(150);
/// How long the file before stays when nothing can be shown of the next one yet, counted from
/// when it is known what that is: until then there is nothing to go over to. Decoding a large photo
/// takes a second while the machine is busy.
const STAYS: Duration = Duration::from_millis(2000);
/// How many files are kept ready at most.
const AHEAD: usize = 4;

const SETTLED: u32 = 0;
const RESIZED: u32 = 1;
const CLOCK: u32 = 2;
const READING: u32 = 3;
const LEAVING: u32 = 4;
const FADING: u32 = 5;
const WHEELED: u32 = 6;
const RESTED: u32 = 7;
const LEFT: u32 = 8;
const HELD: u32 = 9;
const LIT: u32 = 10;

/// Tells a file's MIME type. It may read the disk: the preview calls it in its jobs.
pub type Types = Arc<dyn Fn(&Path) -> String + Send + Sync>;

pub type Sign = fn(&dyn Any, &Facts, Graphics, &mut Canvas<'_>, Rect) -> Option<Rect>;

/// What is known of a file once it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub path: PathBuf,
    pub mime: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// What its content says of itself, for a line under its name: `1920 × 1080`, `3:21`,
    /// `12 pages`, `412 lines`.
    pub content: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewEvent {
    /// The file asked for is on the screen; said again when more is known of it.
    Shown(Facts),
    /// An arrow key its content had no use for: show the file before (-1) or after (1).
    Step(i32),
    /// The file asked for can't be read; what is wrong with it is on the screen.
    Failed,
    /// Space or Escape: done with the preview.
    Close,
    /// q: done with what the preview is part of.
    Quit,
    /// The picture is to have all the room there is, or no longer: whoever can give it that
    /// calls [`Preview::fill`].
    Whole,
    /// What [`Preview::fill`] was called for is ready: this is the time to lay it out so.
    Filled(bool),
    /// How much of what floats over the picture is to be seen, from 0 to 1.
    Light(f32),
    /// It is gone: how far the file it showed had played, and how loud, of 100, and whether heard
    /// at all.
    Left { standing: Option<(PathBuf, f64)>, volume: (i32, bool) },
}

/// The room a picture is to have.
#[derive(Clone, Copy)]
struct Ahead {
    whole: bool,
    /// Those of the picture and what is around it.
    cells: Size,
    limit: AnimId,
}

/// The places of an app's [`Keymap`] for the keys here: of any file, of pictures and of what
/// plays, of documents and books.
pub const IN_VIEW: u32 = 1 << 8;
pub const IN_MEDIA: u32 = 1 << 9;
pub const IN_PAPER: u32 = 1 << 10;

/// Shows one file, whatever it is. The app names the file; everything else happens in here.
pub struct Preview {
    /// Whether the first row says the file's name and what it is.
    pub caption: bool,
    /// A second line under the name, where the app has something to say of the file. A picture
    /// then stands right under it.
    pub detail: Option<fn(&Facts) -> String>,
    /// Draws a sign over the words that stand for a file there is nothing to show of, and says
    /// where it went. It gets the app, the file, and the room for it.
    pub sign: Option<Sign>,
    /// Whether a video or a sound begins by itself.
    pub plays: bool,
    /// Whether the arrows ask for the next file; else they go through a long one.
    pub steps: bool,
    /// Whether it is the one large view over the window: it stands on the viewer's ground, and
    /// one can look closer at a picture.
    pub viewer: bool,
    /// Whether it has the whole window.
    pub whole: bool,
    /// Whether there are other files to go to.
    pub many: bool,
    /// The app's keys, where the user may change those here: the commands of [`IN_VIEW`] and
    /// its like stand for them by their usual keys.
    pub keys: Option<Arc<Keymap>>,
    types: Types,
    thumbs: Thumbs,
    players: &'static [Player],
    volume: i32,
    muted: bool,

    path: Option<PathBuf>,
    facts: Option<Facts>,
    content: Content,
    /// The other view of a web page: its source, or the page while that shows.
    aside: Option<Content>,
    /// The pictures of a text that are being drawn.
    illustrating: Vec<Cancel>,
    /// Reading the rest of a book.
    whole_read: Cancel,
    /// The file before, which is painted while there is nothing to see of this one.
    left: Option<Left>,
    /// Counts the pictures brought to the terminal.
    pictures: u64,
    /// Shared by every picture on its way there.
    #[cfg(test)]
    coming: Arc<()>,
    /// Counts what was on the screen, for the jobs that belong to it.
    part: u64,
    find: Option<Find>,
    reading: Option<Reading>,
    /// Where one was in what is read, when it was painted last.
    stands: Option<Mark>,
    foot: Foot,
    /// How large the next paper is shown.
    zoom: Zoom,

    job: Cancel,
    /// Counts the jobs: what an earlier one answers is no longer wanted.
    turn: u64,
    busy: bool,
    /// Whether the file was written while a job read it.
    stale: bool,
    /// The same for the search, which goes on beside them.
    search: Cancel,
    search_turn: u64,
    searching: bool,
    /// The files asked for by [`Preview::ahead`], and those of them that are ready.
    likely: Vec<PathBuf>,
    near: Vec<Near>,
    preparing: Cancel,
    prepared: Option<PathBuf>,

    /// Runs since the last [`Preview::show`].
    settling: Option<AnimId>,
    /// Whether decoding waits for that.
    hurried: bool,
    refit: Option<AnimId>,
    clock: Option<AnimId>,
    /// The bar goes when this ends, and by this.
    leaves: Option<AnimId>,
    fading: Option<AnimId>,
    /// What is written on the bar waits for the frame with the bar's body, at most this long.
    lights: Option<AnimId>,
    /// Runs since the wheel went on to another file.
    wheeled: Option<AnimId>,
    /// Runs while the pointer has only just come to a sign of the bar.
    rests: Option<AnimId>,
    /// Where in a file it begins to play.
    begins: Option<(PathBuf, f64)>,
    leaving: Option<AnimId>,
    /// The room it is to have as soon as there is a picture for that.
    ahead: Option<Ahead>,
}

struct Left {
    facts: Option<Facts>,
    content: Content,
    reading: Option<Reading>,
}

enum Content {
    None,
    /// Why there is nothing else.
    Words(String),
    Code(Code),
    Prose(Prose),
    Media(Box<Stage>),
    Pages(Pages),
    Book(Box<Book>),
}

/// A file made ready before it is asked for.
struct Near {
    path: PathBuf,
    looked: Looked,
    ready: Option<Ready>,
}

/// What takes longest of it.
enum Ready {
    Media(Box<Opened>),
    /// The page a paper begins with.
    Page(usize, Print, Vec<u8>),
}

enum Said {
    /// What the job of this turn found.
    Job(u64, Answer),
    Found(u64, Found),
    /// All of the book or page of the content with this number.
    Whole(u64, Box<Doc>),
    /// The pixels of a picture in it.
    Illustration(u64, Arc<str>, Size, Option<Vec<u8>>),
    /// Of the run with this number.
    Playing(u64, Result<Note, Failed>),
    Near(PathBuf, Option<Box<Near>>),
    /// The terminal has the picture with this number.
    There(u64, Seen),
    /// Of the content with this number.
    Read(u64, Read),
    Drawn(Arc<Loupe>),
    /// The terminal has the moving picture of the content with this number.
    Moving(u64, Picture),
    Sharp(u64, Vec<Arc<Level>>),
    Letters(u64, Option<(Size, Vec<u8>)>),
}

struct Seen {
    picture: Picture,
    look: Look,
    /// What it was decoded for; `None` for the small one.
    fit: Option<Fit>,
    is_small: bool,
}

enum Found {
    /// In a text.
    Lines(Vec<Match>),
    /// Among the words of a paper.
    Words(Vec<Range<usize>>),
}

enum Answer {
    Looked(Result<Box<Looked>, Failed>),
    Rest(Result<(Text, Vec<String>), Failed>),
    /// The file was opened, and decoded for this room if it doesn't move.
    Opened(Result<Opened, Failed>),
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.leave_mark();
    }
}

impl Preview {
    pub fn new(types: Types, thumbs: Thumbs) -> Self {
        Self {
            caption: true,
            detail: None,
            sign: None,
            plays: true,
            steps: true,
            viewer: false,
            whole: false,
            many: false,
            keys: None,
            types,
            thumbs,
            players: PLAYERS,
            volume: 100,
            muted: false,
            path: None,
            facts: None,
            content: Content::None,
            aside: None,
            illustrating: Vec::new(),
            whole_read: Cancel::default(),
            left: None,
            pictures: 0,
            #[cfg(test)]
            coming: Arc::default(),
            part: 0,
            find: None,
            reading: None,
            stands: None,
            foot: Foot::default(),
            zoom: Zoom::Fit,
            job: Cancel::default(),
            turn: 0,
            busy: false,
            stale: false,
            search: Cancel::default(),
            search_turn: 0,
            searching: false,
            likely: Vec::new(),
            near: Vec::new(),
            preparing: Cancel::default(),
            prepared: None,
            settling: None,
            hurried: false,
            refit: None,
            clock: None,
            leaves: None,
            fading: None,
            lights: None,
            wheeled: None,
            rests: None,
            begins: None,
            leaving: None,
            ahead: None,
        }
    }

    /// Shows the file at `path`. What was there stays until the first of it is ready, a few
    /// milliseconds, and for two seconds at most when it takes a decoder longer; asked again
    /// before that, only the last file counts.
    pub fn show<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, path: &Path)
    where
        A::Msg: Send,
    {
        if self.path.as_deref() == Some(path) {
            return;
        }
        self.filled(cx);
        self.path = Some(path.to_owned());
        self.stale = false;
        self.hurried = self.settling.is_some();
        if let Some(timer) = self.settling.take() {
            cx.ui.cancel(timer);
        }
        self.settling = Some(cx.ui.after(SETTLED, SETTLE));
        self.wait(cx);
        if let Some(at) = self.near.iter().position(|near| near.path == path) {
            let Near { mut looked, ready, .. } = self.near.swap_remove(at);
            // with the picture itself at hand the small one is only a change more
            match (&mut looked.body, &ready) {
                (Body::Media { small, .. }, Some(Ready::Media(opened)))
                    if opened.still.is_some() =>
                {
                    *small = None;
                }
                (Body::Paper { small, .. }, Some(Ready::Page(..))) => *small = None,
                _ => {}
            }
            // what was probed already says how large the small one has to show
            let thumb = match (&mut looked.body, &ready) {
                (Body::Media { small, .. }, Some(Ready::Media(_))) => small.take(),
                _ => None,
            };
            self.place(cx, looked);
            if let (Content::Media(stage), Some(Ready::Media(opened))) = (&mut self.content, &ready)
            {
                stage.info = Some(opened.info.clone());
            }
            if let Some(thumb) = thumb {
                self.bring_small(cx, thumb);
            }
            self.wait(cx);
            match (ready, &mut self.content) {
                (Some(Ready::Media(opened)), _) => self.open_up(cx, *opened),
                (Some(Ready::Page(page, print, pixels)), Content::Pages(pages)) => {
                    pages.begun(page, print, Cancel::default());
                    self.bring_page(cx, page, print, pixels);
                }
                _ => {}
            }
        }
        // also what was ready is looked at again: it may have been written since
        self.look(cx);
    }

    /// Says what is known of a file that isn't there to be read, a member of an archive: its
    /// sign, `facts` and `words`. Nothing at its path is opened.
    pub fn listed<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        facts: Facts,
        words: &'static str,
    ) where
        A::Msg: Send,
    {
        self.clear(cx);
        self.path = Some(facts.path.clone());
        self.facts = Some(facts);
        self.set_content(cx, Content::Words(words.to_owned()));
    }

    /// For a file that was written since it was shown. What is on the screen stays until the new
    /// content is there, a text where it was scrolled to, and a video that only got longer plays
    /// on. It may be called at every write: a look under way is never cut short by the next.
    pub fn look_again<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        self.stale = self.busy;
        if !self.busy {
            self.look(cx);
        }
    }

    fn look<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        let Some(path) = self.path.clone() else { return };
        let (types, thumbs) = (Arc::clone(&self.types), self.thumbs.clone());
        self.start(cx, move |cancel| {
            Answer::Looked(load::look(&path, &types, &thumbs, cancel).map(Box::new))
        });
    }

    /// What tells its files' types and has their small pictures.
    pub(super) fn sources(&self) -> (Types, Thumbs) {
        (Arc::clone(&self.types), self.thumbs.clone())
    }

    /// The files likely to be asked for next, the likeliest first: they are made ready while
    /// nothing else is to do, so that [`Preview::show`] has them at once.
    pub fn ahead<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, paths: &[PathBuf])
    where
        A::Msg: Send,
    {
        self.likely = paths.iter().take(AHEAD).cloned().collect();
        self.near.retain(|near| paths.contains(&near.path));
        if self.prepared.as_ref().is_some_and(|path| !paths.contains(path)) {
            self.leave_off_preparing();
        }
        self.make_ready(cx);
    }

    fn leave_off_preparing(&mut self) {
        // a job given up answers nothing
        self.preparing.cancel();
        self.prepared = None;
    }

    /// Makes the next of the likely files ready, unless something is to do for this one.
    fn make_ready<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        if self.busy || self.settling.is_some() || self.prepared.is_some() {
            return;
        }
        let is_ready = |path: &PathBuf| self.near.iter().any(|near| near.path == *path);
        let mut likely = self.likely.iter();
        let next = likely.find(|&path| Some(path) != self.path.as_ref() && !is_ready(path));
        let Some(path) = next.cloned() else { return };
        let (types, thumbs) = (Arc::clone(&self.types), self.thumbs.clone());
        let rect = cx.ui.rect();
        let room = self.room(&mut cx.ui, rect);
        let sheet = self.paper_areas(Size::new(rect.w, rect.h), 0).content;
        let is_full = cx.ui.pictures_can().colors == Colors::Full;
        let (zoom, whole, viewer) = (self.next_zoom(), rect.w, self.viewer);
        self.prepared = Some(path.clone());
        self.preparing = cx.ui.spawn(move |cancel| {
            let near = load::look(&path, &types, &thumbs, cancel).ok().map(|looked| {
                let ready = match &looked.body {
                    Body::Media { format, small } if !room.is_empty() => {
                        let small = small.as_ref();
                        let opened = open(&path, *format, None, small, &room, cancel);
                        opened.ok().map(|opened| Ready::Media(Box::new(opened)))
                    }
                    Body::Paper { paper, contents, .. } if is_full && sheet.h > 0 => {
                        let list = contents.as_ref().map_or(0, |list| list.columns(whole));
                        let area = Rect { w: sheet.w - list, ..sheet };
                        let left = match thumbs.shelf().known(&path) {
                            Some(Mark::Paper(stand)) => stand.within(paper.pages.len()),
                            _ => Stand::default(),
                        };
                        let zoom = left.zooms[usize::from(viewer)].unwrap_or(zoom);
                        let places =
                            pages::lay_out(&paper.pages, zoom, pages::room(area), room.set.cell);
                        let print = places[left.page].print;
                        let page = pdf::page(&path, paper, left.page, print, cancel);
                        page.ok().map(|pixels| Ready::Page(left.page, print, pixels))
                    }
                    _ => None,
                };
                Box::new(Near { path: path.clone(), looked, ready })
            });
            Box::new(Said::Near(path, near))
        });
    }

    /// Whether what shows is read, a text or a paper, rather than looked at.
    pub fn is_read(&self) -> bool {
        matches!(
            self.content,
            Content::Code(_) | Content::Prose(_) | Content::Book(_) | Content::Pages(_)
        )
    }

    /// It is to have `size` cells, all of the window if it is to be `whole`. What is on the screen
    /// stays as it is until there is a picture for that, a few milliseconds and [`HOLDS`] at
    /// most: then [`PreviewEvent::Filled`] says so. Asked again before that, all stays as it is.
    pub fn fill<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, whole: bool, size: Size) {
        let Rect { w, h, .. } = self.areas(size).content;
        let Content::Media(stage) = &mut self.content else { return self.fill_now(cx, whole) };
        if let Some(ahead) = self.ahead.take() {
            cx.ui.cancel(ahead.limit);
            return stage.stay();
        }
        if stage.loupe.is_none() || w < 1 || h < 1 {
            return self.fill_now(cx, whole);
        }
        let limit = cx.ui.after(HELD, HOLDS);
        self.ahead = Some(Ahead { whole, cells: Size::new(w, h), limit });
        cx.ui.repaint();
    }

    /// Has the room it waits for, whether there is a picture for that or not.
    fn filled<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        if let Some(ahead) = self.ahead.take() {
            cx.ui.cancel(ahead.limit);
            self.fill_now(cx, ahead.whole);
        }
    }

    fn fill_now<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, whole: bool) {
        self.whole = whole;
        cx.ui.emit(PreviewEvent::Filled(whole));
    }

    /// Shows nothing, and ends all that plays or is being read.
    pub fn clear<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        self.leave_mark();
        self.job.cancel();
        self.turn += 1;
        (self.busy, self.stale) = (false, false);
        self.leave_off_preparing();
        self.likely.clear();
        self.near.clear();
        (self.path, self.facts) = (None, None);
        self.set_content(cx, Content::None);
        cx.ui.repaint();
    }

    /// The file asked for last.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    #[cfg(test)]
    pub fn expected(&self) -> &[PathBuf] {
        &self.likely
    }

    /// The file on the screen, which is an earlier one while the one asked for is being read.
    pub fn facts(&self) -> Option<&Facts> {
        match &self.left {
            Some(left) => left.facts.as_ref(),
            None => self.facts.as_ref(),
        }
    }

    /// How loud what plays is, of 100, and whether it is heard at all.
    pub fn volume(&self) -> (i32, bool) {
        (self.volume, !self.muted)
    }

    pub fn set_volume(&mut self, volume: i32, heard: bool) {
        (self.volume, self.muted) = (volume.clamp(0, 100), !heard);
        if let Some(run) = self.run() {
            run.set_volume(self.volume, self.muted);
        }
    }

    #[cfg(test)]
    pub fn stage(&self) -> Option<&Stage> {
        if let Content::Media(stage) = &self.content { Some(stage) } else { None }
    }

    /// As if what is on its way never came.
    #[cfg(test)]
    pub fn lose_coming(&mut self) {
        let Content::Media(stage) = &mut self.content else { return };
        let loupe = stage.coming.as_mut().and_then(|coming| coming.loupe.as_mut()).unwrap();
        *loupe = Arc::new(loupe.moved(loupe.room));
    }

    fn run(&self) -> Option<&Run> {
        match &self.content {
            Content::Media(stage) => stage.run(),
            _ => None,
        }
    }

    /// Whether the file asked for is the one that was read last.
    fn is_shown(&self) -> bool {
        self.facts.as_ref().map(|facts| &facts.path) == self.path.as_ref()
    }

    // ---- jobs ------------------------------------------------------------------------------

    /// Runs `work` in place of the job before it.
    fn start<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        work: impl FnOnce(&Cancel) -> Answer + Send + 'static,
    ) where
        A::Msg: Send,
    {
        self.job.cancel();
        // what is made ready has the machine again once this is done
        self.leave_off_preparing();
        self.turn += 1;
        self.busy = true;
        let turn = self.turn;
        self.job = cx.ui.spawn(move |cancel| Box::new(Said::Job(turn, work(cancel))));
    }

    fn set_content<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, content: Content) {
        self.zoom = self.next_zoom();
        self.part += 1;
        self.whole_read.cancel();
        self.aside = None;
        self.illustrating.drain(..).for_each(|drawing| drawing.cancel());
        let timers = [
            self.clock.take(),
            self.refit.take(),
            self.leaves.take(),
            self.fading.take(),
            self.leaving.take(),
            self.close_reading(),
        ];
        for timer in timers.into_iter().flatten() {
            cx.ui.cancel(timer);
        }
        self.left = None;
        self.search.cancel();
        self.search_turn += 1;
        self.searching = false;
        self.find = None;
        self.content = content;
    }

    /// Says why there is nothing to see of the file.
    fn fail<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, why: &Failed) {
        let first = self.left.is_some();
        self.set_content(cx, Content::Words(why.to_string()));
        if first {
            self.told(cx);
        }
    }

    // ---- from one file to the next ---------------------------------------------------------

    /// Gives the file before its time, from now on.
    fn wait<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        if let Some(timer) = self.leaving.take() {
            cx.ui.cancel(timer);
        }
        self.leaving = self.left.is_some().then(|| cx.ui.after(LEFT, STAYS));
    }

    /// Shows this file from now on, and no longer the one before.
    fn go_over<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        if let Some(timer) = self.leaving.take() {
            cx.ui.cancel(timer);
        }
        if self.left.take().is_some() {
            self.told(cx);
            cx.ui.repaint();
        }
    }

    /// Takes a picture to the terminal; it is shown once it is there.
    fn bring<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        still: Still,
        look: Look,
        fit: Option<Fit>,
    ) {
        self.pictures += 1;
        let number = self.pictures;
        // a small one that isn't as large as they get is the whole picture
        let longest = look.width.max(look.height);
        let is_small =
            fit.is_none() && Edge::ALL.iter().any(|edge| f64::from(edge.pixels()) == longest);
        if !matches!(self.content, Content::Media(_)) {
            return;
        }
        // one that was decoded for this room says itself what it covers
        let cells = match fit {
            Some(fit) => fit.cells,
            None => {
                let rect = cx.ui.rect();
                let Room { area, set, .. } = self.room(&mut cx.ui, rect);
                let Content::Media(stage) = &self.content else { return };
                // one that stands for a file of a known size shows as large as that will
                let known = stage.info.as_ref().and_then(|info| info.picture);
                stage.will_take(&known.unwrap_or(look), is_small && known.is_none(), area, &set)
            }
        };
        self.take_there(cx, still, cells, move |picture| {
            Said::There(number, Seen { picture, look, fit, is_small })
        });
    }

    /// Takes a picture that will cover `cells` to the terminal: once it is there, `said` arrives.
    fn take_there<A: App>(
        &self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        still: Still,
        cells: Size,
        said: impl FnOnce(Picture) -> Said + 'static,
    ) {
        #[cfg(test)]
        let coming = Arc::clone(&self.coming);
        cx.ui.picture_then(still, cells, move |picture| {
            #[cfg(test)]
            drop(coming);
            Box::new(said(picture))
        });
    }

    fn there<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, number: u64, seen: Seen) {
        let Content::Media(stage) = &mut self.content else { return };
        if number <= stage.number {
            return;
        }
        stage.number = number;
        stage.picture = Some(seen.picture);
        // the loupe goes by the shape of the file itself, which is known once there is one
        // nor does a thumbnail that comes late change the size a file is known to have
        let known = stage.info.as_ref().and_then(|info| info.picture);
        if stage.loupe.is_none() {
            stage.look = known.or(Some(seen.look));
        }
        (stage.fit, stage.is_small) = (seen.fit, seen.is_small && known.is_none());
        self.go_over(cx);
        cx.ui.repaint();
    }

    /// Says what is known of the file on the screen.
    fn told<A: App>(&self, cx: &mut Cx<'_, A, PreviewEvent>) {
        if let Some(facts) = self.facts.as_ref().filter(|_| self.left.is_none()) {
            cx.ui.emit(PreviewEvent::Shown(facts.clone()));
        }
    }

    /// Puts what a look at the file found on the screen, from where it was left.
    fn place<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, looked: Looked)
    where
        A::Msg: Send,
    {
        self.leave_mark();
        self.put(cx, looked);
        self.stands = self.mark();
    }

    fn put<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, looked: Looked)
    where
        A::Msg: Send,
    {
        let mark = self.thumbs.shelf().known(&looked.facts.path);
        let facts = self.facts.replace(looked.facts);
        let mut small = None;
        let content = match looked.body {
            Body::Paper { paper, contents, unread, small } => {
                let left = self.leave_behind(cx, facts);
                let stand =
                    if let Some(Mark::Paper(stand)) = mark { stand } else { Stand::default() };
                self.place_paper(cx, paper, contents, unread, small, stand);
                self.left = left;
                return self.told(cx);
            }
            Body::Nothing(why) => Content::Words(why.to_owned()),
            Body::Prose(document) => Content::Prose(Prose::new(document)),
            Body::Book { source, doc, code } => {
                let goal = if let Some(Mark::Book(place)) = mark { Some(place) } else { None };
                let book = Book::new(source, doc, goal);
                self.set_content(cx, Content::Book(Box::new(book)));
                self.aside = code.map(|(text, language)| Content::Code(Code::new(text, language)));
                self.read_whole(cx);
                return self.told(cx);
            }
            Body::Text { text, language, whole } => {
                let wraps = language.is_none();
                let mut code = Code::new(text, language);
                code.whole = whole;
                code.set_wrap(wraps);
                Content::Code(code)
            }
            Body::Media { format, small: thumb } => {
                small = thumb;
                Content::Media(Box::new(Stage::new(format, self.pictures)))
            }
        };
        let left =
            matches!(content, Content::Media(_)).then(|| self.leave_behind(cx, facts)).flatten();
        self.set_content(cx, content);
        self.left = left;
        if let Some(thumb) = small {
            self.bring_small(cx, thumb);
        }
        self.told(cx);
    }

    /// The small picture there was of a file before anything opened it.
    fn bring_small<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, thumb: Thumb) {
        if let Content::Media(stage) = &mut self.content {
            stage.thumb = Some(thumb.clone());
        }
        let (width, height) = (thumb.size.w.into(), thumb.size.h.into());
        self.bring(cx, thumb.still(), Look { width, height, rate: None, tiles: None }, None);
    }

    /// What is on the screen, if it is to be seen until there is a picture of the next file.
    fn leave_behind<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        facts: Option<Facts>,
    ) -> Option<Left> {
        if self.left.is_some() {
            return self.left.take();
        }
        self.zoom = self.next_zoom();
        let mut content = std::mem::replace(&mut self.content, Content::None);
        match &mut content {
            Content::None => return None,
            Content::Media(stage) => stage.stop(),
            Content::Pages(pages) => pages.leave_off(),
            _ => {}
        }
        Some(Left { facts, content, reading: self.lay_aside(cx) })
    }

    /// Puts `left` in the place of what is to come, and the other way round.
    fn swap(&mut self, left: &mut Left) {
        std::mem::swap(&mut self.facts, &mut left.facts);
        std::mem::swap(&mut self.content, &mut left.content);
        std::mem::swap(&mut self.reading, &mut left.reading);
    }

    /// Puts what is new of the file in the place of what is on the screen of it.
    fn renew<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, looked: Looked)
    where
        A::Msg: Send,
    {
        let before = self.facts.as_ref().map_or(0, |facts| facts.size);
        let Looked { facts, body } = looked;
        // while the source of a page is read, its other view takes in what is new, and it
        match (&mut self.aside, &mut self.content, &body) {
            (Some(Content::Book(book)), Content::Code(code), Body::Book { .. })
            | (Some(Content::Code(code)), Content::Book(book), Body::Book { .. }) => {
                let Body::Book { source, doc, code: text } = body else { return };
                book.replace(Some(source), doc);
                if let Some((text, _)) = text {
                    code.grow(text);
                }
                self.facts = Some(facts);
                return self.told(cx);
            }
            _ => {}
        }
        match (&mut self.content, body) {
            (Content::Book(book), Body::Book { source, doc, .. }) => {
                book.replace(Some(source), doc);
                self.facts = Some(facts);
                self.read_whole(cx);
                self.told(cx);
            }
            (Content::Code(code), Body::Text { text, whole, .. }) => {
                // a long one is there to its end already: that stays until the new end is read
                let cut = code.whole && !whole;
                self.facts = Some(facts);
                if cut {
                    code.whole = false;
                } else {
                    self.grown(cx, text, whole);
                }
            }
            (Content::Prose(prose), Body::Prose(document)) => {
                prose.replace(document);
                self.facts = Some(facts);
                self.told(cx);
            }
            (Content::Media(stage), Body::Media { format, small }) if stage.format == format => {
                let plays = stage.run().map(Run::standing).is_some_and(|now| !now.over);
                if plays && facts.size > before {
                    let content = self.facts.take().map(|facts| facts.content);
                    self.facts = Some(Facts { content: content.unwrap_or_default(), ..facts });
                    return self.told(cx);
                }
                self.place(cx, Looked { facts, body: Body::Media { format, small } });
            }
            (_, Body::Paper { paper, contents, unread, .. }) if self.reading.is_some() => {
                self.facts = Some(facts);
                self.renew_paper(cx, paper, contents, unread);
                self.told(cx);
            }
            (_, body) => self.place(cx, Looked { facts, body }),
        }
    }

    /// Reads the rest of a book of which the first screen is there.
    fn read_whole<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        self.whole_read.cancel();
        let Content::Book(book) = &self.content else { return };
        if book.is_whole() {
            return;
        }
        let (source, part) = (Arc::clone(book.source()), self.part);
        self.whole_read = cx.ui.spawn(move |cancel| {
            // a book that can't be read on stays as far as it is
            let doc = source.read(0, true, cancel).unwrap_or_default();
            Box::new(Said::Whole(part, Box::new(doc)))
        });
    }

    /// The book or page, also while its source shows in its place.
    fn book_mut(&mut self) -> Option<&mut Book> {
        let both = [Some(&mut self.content), self.aside.as_mut()];
        both.into_iter().flatten().find_map(|content| match content {
            Content::Book(book) => Some(&mut **book),
            _ => None,
        })
    }

    /// Has the pictures drawn that a book shows.
    fn illustrate<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        let rect = cx.ui.rect();
        let area = self.areas(Size::new(rect.w, rect.h)).content;
        let colors = cx.ui.pictures_can().colors;
        let cell = picture_cell(colors, cx.ui.cell_pixels());
        let Content::Book(book) = &mut self.content else { return };
        if area.h < 1 || area.w < 4 {
            return;
        }
        book.fit(area, cell);
        for wanted in book.wants() {
            let (source, part) = (Arc::clone(book.source()), self.part);
            let thumbs = self.thumbs.clone();
            self.illustrating.push(cx.ui.spawn(move |cancel| {
                // a screen of pictures is a screen of ffmpegs: they take turns as thumbnails do
                let turn = thumbs.turn(cancel);
                let bytes = turn.as_ref().and_then(|_| source.picture(&wanted.name));
                let pixels = bytes.and_then(|bytes| doc::pixels(bytes, wanted.size, cancel).ok());
                Box::new(Said::Illustration(part, wanted.name, wanted.size, pixels))
            }));
        }
    }

    /// Takes in more of the text on the screen.
    fn grown<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, text: Arc<Text>, whole: bool)
    where
        A::Msg: Send,
    {
        if let Content::Code(code) = &mut self.content {
            code.grow(text);
            code.whole = whole;
        }
        if self.find.is_some() {
            self.look_for(cx);
        }
        self.told(cx);
    }

    fn looked<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, looked: Looked)
    where
        A::Msg: Send,
    {
        let same = |facts: &Facts| {
            let new = &looked.facts;
            (&facts.path, facts.size, facts.modified) == (&new.path, new.size, new.modified)
        };
        if !self.facts.as_ref().is_some_and(same) {
            if self.is_shown() {
                self.renew(cx, looked);
            } else {
                self.place(cx, looked);
                self.wait(cx);
            }
        }
        match &self.content {
            Content::Code(code) if !code.whole => {
                let Some(path) = self.path.clone() else { return };
                self.start(cx, move |cancel| Answer::Rest(load::rest(&path, cancel)));
            }
            Content::Media(_) if !self.hurried => self.decode(cx),
            _ => {}
        }
    }

    // ---- where it was left -----------------------------------------------------------------

    /// Where one is in what is read.
    fn mark(&self) -> Option<Mark> {
        if self.reading.is_some() {
            return self.stand().map(Mark::Paper);
        }
        let both = [Some(&self.content), self.aside.as_ref()];
        both.into_iter().flatten().find_map(|content| match content {
            Content::Book(book) => Some(Mark::Book(book.place())),
            _ => None,
        })
    }

    /// Remembers where somebody went since it was painted last. What only moved with its room, or
    /// because the file was written anew, is where nobody went: in a second window it would
    /// replace the place one reads at in the first.
    fn leave_mark(&mut self) {
        let mark = self.mark();
        if let (Some(mark), Some(facts)) = (mark, &self.facts)
            && self.stands != Some(mark)
        {
            self.thumbs.shelf().tell(&facts.path, mark);
        }
        self.stands = mark;
    }

    // ---- finding ---------------------------------------------------------------------------

    fn open_find<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) -> bool
    where
        A::Msg: Send,
    {
        let is_text = matches!(
            self.content,
            Content::Code(_) | Content::Prose(_) | Content::Pages(_) | Content::Book(_)
        );
        if is_text {
            self.find.get_or_insert_default().select_all();
            self.need_words(cx);
        }
        is_text
    }

    /// Looks for the words in the field.
    fn look_for<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        self.search.cancel();
        self.search_turn += 1;
        let words = self.find.as_ref().map_or(String::new(), |find| find.words().to_owned());
        match &mut self.content {
            Content::Prose(prose) => prose.find(&words),
            Content::Book(book) => book.find(&words),
            Content::Code(code) if words.is_empty() => {
                self.searching = false;
                code.set_matches(Vec::new());
            }
            Content::Code(code) => {
                self.searching = true;
                let (text, turn) = (Arc::clone(code.text()), self.search_turn);
                self.search = cx.ui.spawn(move |cancel| {
                    let stop = || cancel.is_cancelled();
                    let found = code::find(&text, &words, find::MOST, stop);
                    Box::new(Said::Found(turn, Found::Lines(found)))
                });
            }
            Content::Pages(pages) => {
                self.searching = !words.is_empty();
                match pages.words() {
                    _ if words.is_empty() => pages.set_found(Vec::new()),
                    // it goes on once they are read
                    None => self.need_words(cx),
                    Some(all) => {
                        let (all, turn) = (Arc::clone(all), self.search_turn);
                        self.search = cx.ui.spawn(move |_| {
                            let found = all.find(&words, find::MOST);
                            Box::new(Said::Found(turn, Found::Words(found)))
                        });
                    }
                }
            }
            _ => {}
        }
    }

    fn find_key<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, key: &KeyEvent) -> bool
    where
        A::Msg: Send,
    {
        let Some(find) = &mut self.find else { return false };
        match find.key(key) {
            Typed::Ignored => return false,
            Typed::Used => {}
            Typed::Words => self.look_for(cx),
            Typed::Go(by) => match &mut self.content {
                Content::Code(code) => code.next_match(by),
                Content::Prose(prose) => prose.next_found(by),
                Content::Book(book) => book.next_found(by),
                Content::Pages(pages) => pages.next_found(by),
                _ => {}
            },
            Typed::Paste => {
                if let Some(text) = cx.ui.read_clipboard()
                    && self.find.as_mut().is_some_and(|find| find.insert(&text))
                {
                    self.look_for(cx);
                }
            }
            Typed::Cut(text) => {
                cx.ui.copy_silently(&text);
                self.look_for(cx);
            }
            Typed::Close => {
                self.find = None;
                self.look_for(cx);
            }
        }
        true
    }

    // ---- painting --------------------------------------------------------------------------

    /// Where in its content it is, for the end of the caption.
    fn position(&self, size: Size) -> Option<String> {
        if self.reading.is_some() {
            // the row under it says so, if there is one
            let rows = self.areas(size).foot.filter(|_| self.find.is_none());
            return self.place_in_paper().filter(|_| rows.is_none());
        }
        let percent = match &self.content {
            Content::Code(code) => code.rows().percent(),
            Content::Prose(prose) => prose.rows().percent(),
            Content::Book(book) if book.is_whole() => book.rows().percent(),
            Content::Media(stage) if !stage.has_line() => {
                return stage
                    .run()
                    .filter(|run| run.standing().paused)
                    .map(|_| "paused".to_owned());
            }
            _ => None,
        };
        percent.map(|percent| format!("{percent} %"))
    }

    fn paint_caption(&self, canvas: &mut Canvas<'_>) {
        let facts = self.facts();
        let shown = facts.map(|facts| &facts.path).or(self.path.as_ref());
        let Some(path) = shown else { return };
        let bg = self.ground(canvas.theme());
        let dim = TextStyle { fg: canvas.color(ThemeRole::Dim), bg, bold: false };
        let mut right = canvas.width() - 1;
        if let Some(position) = self.position(Size::new(canvas.width(), canvas.height())) {
            right -= canvas.text_right(0, &position, dim, 1) + 2;
        }
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        let style = TextStyle { fg: canvas.color(ThemeRole::Text), bold: true, ..dim };
        let mut left = 1;
        if let Some(facts) = self.facts.as_ref().filter(|_| right > 12) {
            let is_code = matches!(&self.content, Content::Code(code) if code.is_code());
            let (sign, letter) = facts.kind.mark(is_code);
            let mark = Part::Mark { sign, ink: dim.fg, ground: bg };
            canvas.part(mark, Rect::new(left, 0, 2, 1), PartState::default());
            canvas.text(left, 0, letter, dim);
            left += 3;
        }
        let x = left + canvas.text_fit(left, 0, (right - left).max(0), &name, style) + 2;
        // a song has all of it written beside its cover
        let is_song = matches!(&self.content, Content::Media(stage) if stage.is_song());
        let known = facts.filter(|_| !is_song);
        let content = known.map_or_else(String::new, |facts| facts.content.join(" · "));
        if x + width::of_text(&content).min(8) <= right {
            canvas.text_fit(x, 0, right - x, &content, dim);
        }
        if canvas.height() >= SPACIOUS
            && let (Some(detail), Some(facts)) = (self.detail, facts)
        {
            canvas.text_fit(left, 1, canvas.width() - left - 1, &detail(facts), dim);
        }
    }

    /// Paints the file whose content it has.
    fn paint_shown(
        &mut self,
        app: &dyn Any,
        graphics: Graphics,
        masks: Option<Size>,
        canvas: &mut Canvas<'_>,
    ) {
        let bg = self.ground(canvas.theme());
        canvas.fill(bg);
        if self.caption {
            self.paint_caption(canvas);
        }
        let Areas { list, content: area, foot } =
            self.areas(Size::new(canvas.width(), canvas.height()));
        if area.h < 1 || area.w < 4 {
            return;
        }
        let set = Setting { masks, ..self.setting(canvas.theme(), graphics.colors, graphics.cell) };
        let surface = Surface { tones: set.tones, ground: bg, masks };
        match &mut self.content {
            Content::None => {}
            Content::Words(words) => {
                let style = TextStyle { fg: canvas.color(ThemeRole::Dim), bg, bold: false };
                // a row of air and one for the words under a sign
                let room = Rect::new(area.x, area.y, area.w, area.h - 2);
                let signed = self
                    .sign
                    .zip(self.facts.as_ref())
                    .and_then(|(sign, facts)| sign(app, facts, graphics, canvas, room));
                let y = signed.map_or(area.y + area.h / 2, |drawn| drawn.bottom() + 1);
                canvas.text_centered(y, words, style);
            }
            Content::Code(code) => code.paint(canvas, area, bg),
            Content::Prose(prose) => prose.paint(canvas, area, bg),
            Content::Book(book) => {
                let cell = picture_cell(graphics.colors, graphics.cell);
                book.paint(canvas, area, &surface, cell);
            }
            Content::Media(stage) => stage.paint(canvas, area, &set),
            Content::Pages(pages) => pages.paint(canvas, bg),
        }
        self.paint_reading(canvas, list, foot.filter(|_| self.find.is_none()), &surface);
        if let (Some(find), Some(y)) = (&mut self.find, foot) {
            let found = match &self.content {
                Content::Code(code) => (!self.searching).then(|| code.matches()),
                Content::Prose(prose) => Some(prose.found()),
                Content::Book(book) => Some(book.found()),
                Content::Pages(pages) => (!self.searching).then(|| pages.found()),
                _ => None,
            };
            find.paint(canvas, y, found);
        }
    }

    /// The rows of the caption and the gap under it.
    fn top(&self, size: Size) -> i32 {
        let spacious = size.h >= SPACIOUS;
        let detailed = spacious && self.detail.is_some();
        if self.caption { 1 + i32::from(spacious) + i32::from(detailed) } else { 0 }
    }

    /// Where the content goes in a preview of this size, and the row of what is under it.
    fn areas(&self, size: Size) -> Areas {
        if let Some(reading) = &self.reading {
            return self.paper_areas(size, reading.columns(size.w));
        }
        let top = self.top(size);
        let foot = self.find.is_some() && size.h > top + 2;
        let under = i32::from(foot);
        Areas {
            list: None,
            content: Rect::new(0, top, size.w, (size.h - top - under).max(0)),
            foot: foot.then_some(size.h - 1),
        }
    }

    /// The same for a paper, with `columns` for the list of its chapters.
    fn paper_areas(&self, size: Size, columns: i32) -> Areas {
        let top = self.top(size);
        let foot = size.h > top + 2;
        let high = (size.h - top - i32::from(foot)).max(0);
        Areas {
            list: (columns > 0).then_some(Rect::new(0, top, columns, high)),
            content: Rect::new(columns, top, size.w - columns, high),
            foot: foot.then_some(size.h - 1),
        }
    }
}

/// From this height on the caption has a gap under it, and its second line.
const SPACIOUS: i32 = 12;

/// A cell's pixels, for the pictures in a text; none where no picture shows at all.
fn picture_cell(colors: Colors, cell: Size) -> Option<Size> {
    let known = if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) };
    (colors != Colors::None).then_some(known)
}

struct Areas {
    /// Of the chapters, beside the content.
    list: Option<Rect>,
    content: Rect,
    foot: Option<i32>,
}

impl Preview {
    /// The key as the code here knows it, whichever the user presses for it.
    fn meant(&self, key: &KeyEvent) -> KeyEvent {
        let Some(keys) = &self.keys else { return *key };
        let media = matches!(self.content, Content::Media(_));
        let paper = self.reading.is_some();
        let place = IN_VIEW | if media { IN_MEDIA } else { 0 } | if paper { IN_PAPER } else { 0 };
        keys.translate(place, key)
    }
}

impl<A: App> Widget<A> for Preview
where
    A::Msg: Send,
{
    type Event = PreviewEvent;

    fn flags(&self) -> Flags {
        Flags {
            focusable: true,
            // it is what holds the pointer until the button is up, wherever that is
            clickable: true,
            captures_mouse: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        self.leave_mark();
        self.turn_pages(cx);
        self.dress(cx);
        self.illustrate(cx);
        self.stands = self.mark();
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let mut left = self.left.take();
        if let Some(left) = &mut left {
            self.swap(left);
        }
        self.paint_shown(cx.app, cx.graphics(), cx.mask_cell(), canvas);
        if let Some(left) = &mut left {
            self.swap(left);
        }
        self.left = left;
    }

    fn watch(&self, cx: &View<'_, A>) -> u64 {
        let graphics = cx.graphics();
        (graphics.cell.w as u64) << 32 | (graphics.cell.h as u64) << 2 | graphics.colors as u64
    }

    fn key(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, key: &KeyEvent) -> bool {
        self.wake(cx);
        // what is typed into the search stays as it is
        if self.find.is_some() && self.find_key(cx, key) {
            return true;
        }
        let key = &self.meant(key);
        if self.reading_key(cx, key) {
            return true;
        }
        if key.key == Key::Char
            && key.ch == 's'
            && !key.ctrl
            && !key.alt
            && let Some(aside) = &mut self.aside
        {
            std::mem::swap(&mut self.content, aside);
            self.find = None;
            cx.ui.repaint();
            return true;
        }
        // in the large view a text is read: up and down go through it, however short it is,
        // and never on to another file
        let is_read = self.viewer && self.is_read();
        let rises = matches!(key.key, Key::Up | Key::Down);
        let arrows = !self.steps || (is_read && rises);
        let used = match &mut self.content {
            Content::Code(code) => code.key(key, arrows),
            Content::Prose(prose) => prose.key(key, arrows),
            Content::Book(book) => book.key(key, arrows),
            Content::Pages(pages) => pages.key(key, arrows),
            _ => !key.ctrl && !key.alt && self.media_key(cx, key),
        };
        if used || (is_read && rises && !key.ctrl && !key.alt) {
            return true;
        }
        if key.is_ctrl('f') {
            return self.open_find(cx);
        }
        if key.ctrl || key.alt {
            return false;
        }
        let event = match key.key {
            Key::Up | Key::Left if self.steps => PreviewEvent::Step(-1),
            Key::Down | Key::Right if self.steps => PreviewEvent::Step(1),
            // from the whole window back into the smaller view first
            Key::Escape if self.ahead.map_or(self.whole, |ahead| ahead.whole) => {
                PreviewEvent::Whole
            }
            Key::Space | Key::Escape => PreviewEvent::Close,
            Key::Char if key.ch == 'q' => PreviewEvent::Quit,
            Key::Char if key.ch == '/' => return self.open_find(cx),
            _ => return false,
        };
        cx.ui.emit(event);
        true
    }

    fn paste(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, text: &str) -> bool {
        let Some(find) = &mut self.find else { return false };
        if find.insert(text) {
            self.look_for(cx);
        }
        true
    }

    fn hover_item(&self, cx: &View<'_, A>, x: i32, y: i32) -> Option<u64> {
        if self.viewer {
            // the library's lies on the bar: what a sign is for stands over it instead
            return None;
        }
        let rect = cx.rect();
        self.hint(Point::new(x - rect.x, y - rect.y)).map(|(does, _)| does as u64)
    }

    fn tooltip(&self, cx: &View<'_, A>, item: u64) -> Option<String> {
        let (rect, at) = (cx.rect(), cx.pointer()?);
        let (does, hint) = self.hint(Point::new(at.x - rect.x, at.y - rect.y))?;
        (does as u64 == item).then(|| hint.into_owned())
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, event: &MouseEvent) -> bool {
        if event.ctrl && matches!(event.kind, MouseKind::WheelUp | MouseKind::WheelDown) {
            // the terminal's, for its letters
            return false;
        }
        let rect = cx.ui.rect();
        let (origin, cell) = (Point::new(rect.x, rect.y), cx.ui.cell_pixels());
        if let Some(find) = &mut self.find
            && event.kind == MouseKind::Press
            && event.button == 0
            && event.y == rect.bottom() - 1
        {
            find.press(Point::new(event.x - origin.x, 0));
            return true;
        }
        if self.reading_mouse(cx, event, Point::new(event.x - origin.x, event.y - origin.y)) {
            return true;
        }
        match &mut self.content {
            Content::Code(code) => code.mouse(event, origin, cell.h),
            Content::Prose(prose) => prose.mouse(event, origin, cell.h),
            Content::Book(book) => book.mouse(event, origin, cell.h),
            Content::Media(_) => self.media_mouse(cx, event),
            Content::Pages(pages) => {
                let used = pages.mouse(event, origin, cell);
                if pages.needs_words() {
                    self.need_words(cx);
                }
                used
            }
            _ => false,
        }
    }

    // the buttons and lines of a video's or a sound's bar
    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        let at = Point::new(at.x - rect.x, at.y - rect.y);
        let on_sign = match &self.content {
            Content::Media(stage) => stage.at(at).is_some(),
            _ => self.find.is_none() && self.is_button(at),
        };
        on_sign.then_some(PointerShape::Hand)
    }

    /// Two clicks are on the same thing on one sign, on one row of a text, and on one picture.
    fn click_element(&self, _cx: &View<'_, A>, at: Point) -> u64 {
        match &self.content {
            Content::Media(stage) => stage.at(at).map_or(u64::MAX, |does| does as u64),
            _ => at.y as u64,
        }
    }

    fn double_click(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, at: Point) {
        let rect = cx.ui.rect();
        if !self.areas(Size::new(rect.w, rect.h)).content.contains(at.x, at.y) {
            return;
        }
        match &mut self.content {
            Content::Code(code) => code.select_word(at),
            Content::Prose(prose) => prose.select_word(at),
            Content::Book(book) => book.select_word(at),
            Content::Pages(pages) => {
                pages.select_word(at);
                if pages.needs_words() {
                    self.need_words(cx);
                }
            }
            Content::Media(_) => self.media_double_click(cx, at),
            _ => {}
        }
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, _to: WidgetId) {
        if self.pointer_left_reading() {
            cx.ui.repaint();
        }
        if let Content::Book(book) = &mut self.content
            && book.pointer_left()
        {
            cx.ui.repaint();
        }
        if let Content::Media(stage) = &mut self.content {
            stage.left();
            cx.ui.repaint();
        }
    }

    fn select_all(&mut self, _cx: &mut Cx<'_, A, PreviewEvent>) -> bool {
        if let Some(find) = &mut self.find {
            find.select_all();
            return true;
        }
        match &mut self.content {
            Content::Code(code) => code.select_all(),
            Content::Prose(prose) => prose.select_all(),
            Content::Book(book) => book.select_all(),
            Content::Pages(pages) => pages.select_all(),
            _ => false,
        }
    }

    fn selected_text<'a>(&'a self, _view: &View<'a, A>) -> Option<Cow<'a, str>> {
        if let Some(selected) = self.find.as_ref().and_then(Find::selected_text) {
            return Some(selected.into());
        }
        match &self.content {
            Content::Code(code) => code.selected_text(),
            Content::Prose(prose) => prose.selected_text(),
            Content::Book(book) => book.selected_text(),
            Content::Pages(pages) => pages.selected_text().map(Cow::Owned),
            _ => None,
        }
    }

    fn scrollable(&self, _cx: &View<'_, A>) -> bool {
        match &self.content {
            Content::Code(code) => code.rows().is_long(),
            Content::Prose(prose) => prose.rows().is_long(),
            Content::Pages(pages) => pages.rows().is_long(),
            Content::Book(book) => book.rows().is_long(),
            _ => false,
        }
    }

    fn tick(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, key: u32, _cycle: i64) {
        match key {
            SETTLED => {
                self.settling = None;
                if std::mem::take(&mut self.hurried) && self.is_shown() && !self.busy {
                    self.decode(cx);
                }
                self.make_ready(cx);
            }
            LEAVING => self.leave(cx),
            LEFT => {
                self.leaving = None;
                self.go_over(cx);
            }
            WHEELED => self.wheeled = None,
            HELD => self.filled(cx),
            LIT => self.light_up(cx),
            RESTED => {
                self.rests = None;
                self.tell();
                cx.ui.repaint();
            }
            READING => {
                self.waited();
                self.need_words(cx);
            }
            RESIZED => {
                self.refit = None;
                // what is ready was made for another room
                self.near.clear();
                cx.ui.repaint();
                if self.is_shown() && !self.busy {
                    self.decode(cx);
                }
            }
            _ => {
                self.keep_time(cx);
                cx.ui.repaint();
            }
        }
    }

    fn animate(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, key: u32, value: f32) {
        if key == FADING {
            self.set_light(cx, value);
        }
    }

    fn detached(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        let (standing, volume) = (self.standing(), self.volume());
        cx.ui.emit(PreviewEvent::Left { standing, volume });
    }

    fn resized(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, _from: Rect, _to: Rect) {
        if let Some(timer) = self.refit.take() {
            cx.ui.cancel(timer);
        }
        // the room that was to come isn't as it was
        self.filled(cx);
        if matches!(self.content, Content::Media(_) | Content::Pages(_)) {
            self.refit = Some(cx.ui.after(RESIZED, REFIT));
        }
        // the signs have moved away from under a pointer that stands still
        if let Content::Media(stage) = &mut self.content {
            stage.left();
        }
    }

    fn received(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, what: Box<dyn Any + Send>) {
        let Ok(said) = what.downcast::<Said>() else { return };
        self.leave_mark();
        // what was found is gone to because somebody looked for it
        let is_found = matches!(*said, Said::Found(..));
        self.hear(cx, *said);
        if !is_found {
            self.stands = self.mark();
        }
    }
}

impl Preview {
    fn hear<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, said: Said)
    where
        A::Msg: Send,
    {
        let answer = match said {
            Said::Job(turn, answer) if turn == self.turn => answer,
            Said::Job(..) => return,
            Said::Found(turn, found) => {
                if turn != self.search_turn {
                    return;
                }
                self.searching = false;
                match (&mut self.content, found) {
                    (Content::Code(code), Found::Lines(found)) => code.set_matches(found),
                    (Content::Pages(pages), Found::Words(found)) => pages.set_found(found),
                    _ => {}
                }
                return;
            }
            Said::Whole(part, doc) => {
                if let Content::Book(book) = &mut self.content
                    && part == self.part
                    && !doc.blocks.is_empty()
                {
                    book.replace(None, *doc);
                    if let Some(find) = &self.find {
                        book.find(find.words());
                    }
                    cx.ui.repaint();
                }
                return;
            }
            Said::Illustration(part, name, size, pixels) => {
                if part != self.part {
                    return;
                }
                match pixels {
                    Some(pixels) => {
                        let colors = cx.ui.pictures_can().colors;
                        let cell = picture_cell(colors, cx.ui.cell_pixels()).unwrap_or(size);
                        let cells = Size::new(size.w / cell.w.max(1), size.h / cell.h.max(1));
                        let still = Still::pixels(size, Pixels::Rgba, pixels);
                        self.bring_read(cx, still, cells, move |picture| {
                            Read::Illustration(name, picture)
                        });
                    }
                    None => {
                        if let Some(book) = self.book_mut() {
                            book.drawn(&name, None);
                        }
                    }
                }
                return;
            }
            Said::Read(part, read) => {
                if part == self.part {
                    self.was_read(cx, read);
                }
                return;
            }
            Said::Playing(number, note) => return self.playing(cx, number, note),
            Said::There(number, seen) => return self.there(cx, number, seen),
            Said::Drawn(loupe) => return self.seen(cx, &loupe),
            Said::Moving(part, _) | Said::Sharp(part, _) | Said::Letters(part, _)
                if part != self.part =>
            {
                return;
            }
            Said::Moving(_, picture) => return self.moved(cx, picture),
            Said::Sharp(_, levels) => return self.sharp(levels),
            Said::Letters(_, drawn) => {
                self.letters(cx, drawn);
                return cx.ui.repaint();
            }
            Said::Near(path, near) => {
                if self.prepared.as_ref() != Some(&path) {
                    return;
                }
                self.prepared = None;
                match near {
                    Some(near) => self.near.push(*near),
                    // it can't be read, and is not to be tried for ever
                    None => self.likely.retain(|likely| *likely != path),
                }
                return self.make_ready(cx);
            }
        };
        self.busy = false;
        let failed = match answer {
            Answer::Looked(Ok(looked)) => {
                self.looked(cx, *looked);
                None
            }
            Answer::Rest(Ok((text, content))) => {
                if let Some(facts) = &mut self.facts {
                    facts.content = content;
                }
                self.grown(cx, Arc::new(text), true);
                None
            }
            Answer::Opened(Ok(opened)) => {
                self.open_up(cx, opened);
                self.decode(cx);
                None
            }
            Answer::Looked(Err(failed)) => {
                // what is on the screen is another file
                self.facts = None;
                Some(failed)
            }
            // what there is of the text stays
            Answer::Rest(Err(_)) => None,
            Answer::Opened(Err(failed)) => Some(failed),
        };
        if let Some(failed) = failed.filter(|failed| *failed != Failed::Cancelled) {
            self.fail(cx, &failed);
            cx.ui.emit(PreviewEvent::Failed);
        }
        if self.stale && !self.busy {
            self.look_again(cx);
        }
        self.make_ready(cx);
    }
}

#[cfg(test)]
mod tests;
