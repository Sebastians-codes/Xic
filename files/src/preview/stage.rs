//! How a picture, a video or a song is laid out, with the one bar that floats on all of them.

use std::borrow::Cow;
use std::sync::Arc;

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::ThemeRole;
use qxtui::core::{Picture, PictureId};
use qxtui::render::{Kind as ShapeKind, Shape, TextStyle};
use qxtui::terminal::pictures::Colors;
use qxtui::terminal::{MouseEvent, MouseKind};
use qxtui::{Color, Point, Rect, Size};

use super::bar::{self, Brush, Does, Plan, SMALL, Shows, TALL, Way};
use super::blend::{Area, Laid};
use super::kind::Format;
use super::loupe::{self, Level, Loupe};
use super::media::{self, Fit, Info, Look};
use super::play::Run;
use super::thumbs::Thumb;
use super::tones::Tones;

mod song;

pub use song::{Pill, SQUARE, drawn_cover, finish};

/// A wheel's step changes the volume by this much.
pub const LOUDER: i32 = 5;

/// What a stage is painted for.
#[derive(Clone, Copy)]
pub struct Setting {
    pub colors: Colors,
    /// A cell in pixels.
    pub cell: Size,
    /// A cell's size where signs can be drawn into the cells.
    pub masks: Option<Size>,
    pub tones: Tones,
    /// What it stands on.
    pub ground: Color,
    /// Over the window, not beside a list.
    pub viewer: bool,
    /// Nothing but it is in the viewer.
    pub whole: bool,
    /// There are others to go to.
    pub steps: bool,
    /// The bar's body is there for what is written on it.
    pub lit: bool,
    pub volume: i32,
    pub muted: bool,
}

/// Where everything is, in the widget's cells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    pub picture: Rect,
    /// The cells its frames have: the picture's, and those of a bar that is wider.
    pub frame: Rect,
    pub bar: Rect,
    pub plan: Plan,
}

pub struct Stage {
    pub format: Format,
    /// The picture stands at the top of its room, not in the middle of it.
    pub top: bool,
    /// Its shape; the small picture's until the file itself was opened.
    pub look: Option<Look>,
    pub info: Option<Info>,
    pub picture: Option<Picture>,
    /// How the picture is placed among its pixels; `None` for the small one.
    pub fit: Option<Fit>,
    /// What the file's picture was decoded for last, which may still be on its way to the terminal.
    pub made: Option<Fit>,
    /// It is the small one of a larger, whose size isn't known yet.
    pub is_small: bool,
    /// The number of the picture; one with a lower number comes too late.
    pub number: u64,
    /// What shows it next, until that is on the screen.
    pub coming: Option<Coming>,
    /// What plays, and its number.
    pub run: Option<(u64, Arc<Run>)>,
    /// A picture in the viewer: what draws it, in the cells its `fit` says.
    pub loupe: Option<Arc<Loupe>>,
    /// Its own size was asked for.
    pub sharpens: bool,
    /// Where the pointer went down on it.
    pub pressed: Option<[f32; 2]>,
    /// It stands at a frame from its middle, and begins at its beginning.
    pub poster: bool,
    /// A song's title in large letters, and the cells it takes.
    pub lettering: Option<(Picture, Size)>,
    /// The cells its letters were asked for.
    pub lettered: Option<Size>,
    /// The body of a bar that is in no frame, and what it was made for.
    pub pill: Option<(Picture, Pill)>,
    /// The small one as it was found.
    pub thumb: Option<Thumb>,
    /// Its pixels under what plays, until there are frames with the bar in them.
    pub small: Option<Level>,
    /// How much of the bar is there: it fades away while nobody needs it.
    pub light: f32,
    /// What was painted last, for the pointer.
    pub(super) placed: Placed,
    /// What of the bar is under the pointer, and where that is.
    over: Option<(Does, Point, i32)>,
    /// What the sign is for that the pointer rests on.
    pub tip: Option<(Does, Cow<'static, str>)>,
    held: Option<Held>,
}

/// A picture in frames that somebody draws: a run, or a loupe.
pub struct Coming {
    /// Which picture it is, also while it is away to the terminal.
    pub id: PictureId,
    /// `None` once it was sent there to be waited for.
    pub picture: Option<Picture>,
    pub fit: Fit,
    pub loupe: Option<Arc<Loupe>>,
}

/// What the pointer holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// The line; whether it goes on playing once that is let go.
    Line(bool),
    Loudness,
    /// The picture, last at this place in pixels, and whether it was moved.
    Picture([f32; 2], bool),
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.end();
    }
}

/// What the pointer asks for.
#[derive(Debug, PartialEq)]
pub enum Pointed {
    /// Nothing more than was done already.
    Done,
    Does(Does),
    /// So loud, of 100.
    Volume(i32),
    /// Louder by so much of 100.
    Louder(i32),
    /// Nothing of its own was hit.
    Nothing,
}

impl Stage {
    /// The pictures of it have higher numbers than `number`.
    pub fn new(format: Format, number: u64) -> Self {
        Self {
            format,
            top: false,
            look: None,
            info: None,
            picture: None,
            fit: None,
            is_small: false,
            number,
            made: None,
            coming: None,
            run: None,
            loupe: None,
            sharpens: false,
            pressed: None,
            poster: false,
            lettering: None,
            lettered: None,
            pill: None,
            thumb: None,
            small: None,
            light: 1.0,
            placed: Placed::default(),
            over: None,
            tip: None,
            held: None,
        }
    }

    /// Stops what plays and what draws.
    pub fn end(&mut self) {
        if let Some((_, run)) = self.run.take() {
            run.stop();
        }
        self.loupes().for_each(Loupe::stop);
    }

    /// The picture is no longer wanted at the size that is on its way. A video on its way stays
    /// on it: there is no other to come.
    pub fn stay(&mut self) {
        if let Some(loupe) =
            self.coming.take_if(|coming| coming.loupe.is_some()).and_then(|coming| coming.loupe)
        {
            loupe.stop();
        }
    }

    /// What it is looked at through: the one on the screen, and one for another room that is on
    /// its way.
    pub fn loupes(&self) -> impl Iterator<Item = &Loupe> {
        let coming = self.coming.as_ref().and_then(|coming| coming.loupe.as_ref());
        self.loupe.iter().chain(coming).map(|loupe| &**loupe)
    }

    pub fn run(&self) -> Option<&Run> {
        self.run.as_ref().map(|(_, run)| &**run)
    }

    /// The picture, if it is one that moves.
    pub fn moving(&self) -> Option<(Look, f64)> {
        let look = self.info.as_ref()?.picture?;
        Some((look, look.rate?))
    }

    /// Whether there is anything to play.
    pub fn plays(&self) -> bool {
        self.moving().is_some() || self.info.as_ref().is_some_and(|info| info.sound)
    }

    /// Whether it is one with a line: a GIF goes round by itself, and that would only be unrest.
    pub fn has_line(&self) -> bool {
        self.format != Format::Gif && (self.plays() || self.is_heard())
    }

    /// Whether its kind alone says that it is a song.
    fn is_heard(&self) -> bool {
        matches!(self.format, Format::Mp3 | Format::Flac | Format::Wav | Format::Aac)
    }

    /// Whether it is there to be heard, with a cover at most to look at.
    pub fn is_song(&self) -> bool {
        let sounds = self.info.as_ref().map_or(self.is_heard(), |info| info.sound);
        self.moving().is_none() && sounds
    }

    pub fn length(&self) -> Option<f64> {
        self.info.as_ref()?.length
    }

    /// Ends what plays, for it is only looked at until the next file is there: nothing of it
    /// changes any more.
    pub fn stop(&mut self) {
        if let Some((_, run)) = &self.run {
            let now = run.standing();
            self.held = Some(Held::Line(!now.paused && !now.over));
            run.stop();
        }
    }

    /// Goes to `to` seconds, a moment before the end at most.
    pub fn seek(&self, to: f64) {
        let last = self.length().map_or(f64::MAX, |length| (length - 0.1).max(0.0));
        if let Some(run) = self.run() {
            run.seek(to.clamp(0.0, last));
        }
    }

    /// Whether it plays now, also while its line is held for a moment.
    pub fn goes(&self) -> bool {
        match self.held {
            Some(Held::Line(goes)) => goes,
            _ => self.run().map(Run::standing).is_some_and(|now| !now.paused && !now.over),
        }
    }

    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// What of its bar is under the pointer.
    pub fn pointed(&self) -> Option<Does> {
        self.over.map(|(does, ..)| does)
    }

    // ---- where things are ------------------------------------------------------------------

    /// What its bar says, if it has one.
    fn shows(&self, set: &Setting) -> Option<Shows> {
        if self.has_line() {
            let standing = self.run().map(Run::standing);
            let silent = standing.as_ref().is_some_and(|now| now.silent.is_some());
            return Some(Shows::Plays {
                at: standing.filter(|_| !self.poster).map_or(0.0, |now| now.at),
                whole: self.length().unwrap_or(0.0),
                paused: !self.goes(),
                volume: set.volume,
                muted: set.muted || silent,
                sound: self.info.as_ref().is_none_or(|info| info.sound),
            });
        }
        if !set.viewer {
            return None;
        }
        if self.moving().is_some() {
            return Some(Shows::Round { paused: !self.goes() });
        }
        Some(Shows::Still { percent: self.loupes().next()?.percent() })
    }

    /// The bar for something of `room` cells.
    fn planned(&self, room: Size, set: &Setting) -> Plan {
        let Some(shows) = self.shows(set) else { return Plan::default() };
        let tall = if room.w >= 48 && room.h >= 12 { TALL } else { SMALL };
        if room.h < tall + 4 {
            return Plan::default();
        }
        let louder = matches!(self.pointed(), Some(Does::Sound | Does::Loudness))
            || self.held == Some(Held::Loudness);
        Plan::new(&shows, room.w - 2, tall, set.cell, set.steps, louder)
    }

    /// Its first frame is on its way and brings the bar along, which has round ends only there.
    pub(super) fn has_yet_to_draw(&self) -> bool {
        self.loupe.is_none() && self.loupes().next().is_some()
    }

    /// Whether what is written on the bar would be there before the bar's body, which comes with
    /// the next frame.
    pub fn is_dark(&self) -> bool {
        let has_bar = match (&self.loupe, self.run()) {
            (Some(loupe), _) => loupe.has_bar(),
            // its frames are seen only once it has taken the thumbnail's place
            (None, Some(run)) => self.coming.is_none() && run.has_bar(),
            (None, None) => return false,
        };
        self.light < 0.5 && !has_bar && self.fit.is_some()
    }

    /// The part of `area` that what it is looked at through has: drawn for another room it keeps
    /// its size until there is one for this.
    pub fn stands(&self, area: Rect) -> Rect {
        let Some(Fit { cells, .. }) = self.fit.filter(|_| self.loupe.is_some()) else {
            return area;
        };
        let (x, y) = (area.x + (area.w - cells.w) / 2, area.y + (area.h - cells.h) / 2);
        Rect::new(x, y, cells.w, cells.h)
    }

    /// Where a picture and its bar go in `area`.
    pub fn place(&self, area: Rect, set: &Setting) -> Placed {
        let Some(look) = self.look else { return Placed::default() };
        let asked = self.asked(&look, self.is_small, area, set);
        let fit = media::fit(&look, asked, set.cell, None);
        let room = if set.viewer { area } else { inner(area) };
        let x = room.x + (room.w - fit.cells.w) / 2;
        let y = if self.top { room.y } else { room.y + (room.h - fit.cells.h) / 2 };
        let picture = Rect::new(x, y, fit.cells.w, fit.cells.h);
        // over the window it keeps its place whatever is looked at, else it is the picture's
        let of = if set.viewer { area } else { picture };
        let plan = self.planned(Size::new(of.w, of.h), set);
        let bar = if plan.is_empty() {
            Rect::default()
        } else {
            let mut y = of.bottom() - plan.tall - 1;
            // never half on the picture, half off it
            if (y + 1..y + plan.tall + 1).contains(&picture.bottom()) {
                y = picture.bottom() - plan.tall - 1;
            }
            Rect::new(of.x + (of.w - plan.wide) / 2, y, plan.wide, plan.tall)
        };
        let frame = match () {
            () if self.loupes().next().is_some() => area,
            () if bar.is_empty() || self.moving().is_none() => picture,
            // with the row the time at the pointer is in
            () => around(picture, Rect { y: bar.y - 2, h: bar.h + 2, ..bar }),
        };
        Placed { picture, frame, bar, plan }
    }

    /// The cells a picture may take of `area`: a small one keeps its size, but for a video that
    /// was given the whole window. The thumbnail of a larger one stands for one that fills it.
    fn asked(&self, look: &Look, is_small: bool, area: Rect, set: &Setting) -> Size {
        let room = if set.viewer { Size::new(area.w, area.h) } else { margins(area) };
        let fills = is_small || set.whole && self.moving().is_some();
        if fills { room } else { natural(look, room, set.cell) }
    }

    /// The cells a picture is going to take in `area`.
    pub fn will_take(&self, look: &Look, is_small: bool, area: Rect, set: &Setting) -> Size {
        if area.w < 4 || area.h < 1 {
            return Size::new(0, 0);
        }
        if self.is_song() {
            let cover = self.cover_cells(look, area, set);
            return cover.map_or(Size::new(0, 0), |at| Size::new(at.w, at.h));
        }
        let asked = self.asked(look, is_small, area, set);
        media::fit(look, asked, set.cell, None).cells
    }

    /// How the picture of what stands still is decoded for `area`; the loupe shows it in frames
    /// of `most` pixels.
    pub fn still(&self, area: Rect, set: &Setting, most: Size) -> Option<Fit> {
        if self.is_song() {
            let look = self.info.as_ref().and_then(|info| info.picture);
            return self.cover_fit(&look.unwrap_or(SQUARE), area, set);
        }
        let look = self.info.as_ref()?.picture.filter(|look| look.rate.is_none())?;
        if !set.viewer {
            return Some(media::fit(&look, self.asked(&look, false, area, set), set.cell, None));
        }
        let (room, fit) = closer(area, set, most);
        let size = loupe::fitted([look.width as f32, look.height as f32], room);
        Some(Fit { pixels: size, image: size, ..fit })
    }

    /// How the frames of what moves are made for `area`: at most `most` pixels.
    pub fn framed(&self, area: Rect, set: &Setting, most: Option<Size>) -> Option<Fit> {
        let look = self.look?;
        let fit = media::fit(&look, self.asked(&look, false, area, set), set.cell, most);
        let Placed { picture, frame, .. } = self.place(area, set);
        if frame == picture || frame.is_empty() {
            return Some(fit);
        }
        let along = |cells: i32, pixels: i32, of: i32| {
            (f64::from(cells) * f64::from(pixels) / f64::from(of.max(1))).round() as i32
        };
        let wide = |cells: i32| along(cells, fit.pixels.w, fit.cells.w);
        let high = |cells: i32| along(cells, fit.pixels.h, fit.cells.h);
        Some(Fit {
            cells: Size::new(frame.w, frame.h),
            pixels: Size::new(wide(frame.w), high(frame.h)),
            image: fit.image,
            at: Point::new(
                fit.at.x + wide(picture.x - frame.x),
                fit.at.y + high(picture.y - frame.y),
            ),
        })
    }

    /// What is painted into its frames, which are made as `fit` says.
    pub fn laid(&self, placed: &Placed, fit: &Fit, set: &Setting) -> Laid {
        let (frame, of) = (placed.frame, fit.pixels);
        if frame.is_empty() {
            return Laid::default();
        }
        let at = [fit.at.x as f32, fit.at.y as f32];
        let picture = [at[0], at[1], at[0] + fit.image.w as f32, at[1] + fit.image.h as f32];
        let scale = of.w as f32 / (frame.w * set.cell.w.max(1)) as f32;
        let round = if set.viewer { 14.0 } else { 8.0 };
        let alpha = (self.light * 2.0).min(1.0);
        let bubble = self.bubble(placed, set).filter(|_| self.light > 0.5);
        Laid {
            of,
            picture,
            radius: round * scale,
            bar: (!placed.bar.is_empty() && alpha > 0.0)
                .then(|| (within(placed.bar, frame, of), alpha)),
            bubble: bubble.map(|(at, _)| within(at, frame, of)),
            body: set.tones.body,
        }
    }

    /// Lays out the first frame of the loupe that is on its way.
    pub fn lay_coming(&self, set: &Setting) {
        let Some(Coming { fit, loupe: Some(loupe), .. }) = &self.coming else { return };
        let placed = self.place(Rect::new(0, 0, fit.cells.w, fit.cells.h), set);
        // the pointer is on what there is now
        loupe.lay(Laid { bubble: None, ..self.laid(&placed, fit, set) });
    }

    /// The time at the pointer or what the sign there is for, and the cells that takes above
    /// the bar.
    fn bubble(&self, placed: &Placed, set: &Setting) -> Option<(Rect, String)> {
        let (does, at, px) = self.over?;
        let cells = placed.plan.cells(does, placed.bar)?;
        let (middle, says) = if does == Does::Line {
            let part = bar::along(cells, at, px, set.cell);
            (cells.x + (part * f64::from(cells.w)) as i32, clock(self.length()? * part))
        } else {
            let (_, says) = self.tip.as_ref().filter(|(of, _)| *of == does)?;
            (cells.x + cells.w / 2, says.to_string())
        };
        let wide = qxtui::render::width::of_text(&says) + 2;
        let last = placed.bar.right() - 1 - wide;
        if last <= placed.bar.x {
            return None;
        }
        let x = (middle - wide / 2).clamp(placed.bar.x + 1, last);
        Some((Rect::new(x, placed.bar.y - 2, wide, 1), says))
    }

    // ---- painting --------------------------------------------------------------------------

    /// Paints it into `area`.
    pub fn paint(&mut self, canvas: &mut Canvas<'_>, area: Rect, set: &Setting) {
        self.placed = Placed::default();
        if self.is_song() {
            return self.paint_song(canvas, area, set);
        }
        let dim = TextStyle { fg: canvas.color(ThemeRole::Dim), bg: set.ground, bold: false };
        if set.colors == Colors::None {
            canvas.text_centered(area.y + area.h / 2, "This terminal can't show pictures", dim);
            return;
        }
        let mut placed = self.place(self.stands(area), set);
        if self.has_yet_to_draw() {
            (placed.plan, placed.bar) = Default::default();
        }
        if set.viewer {
            let (seen, frame) = match (&self.loupe, &self.fit) {
                (Some(loupe), _) => (loupe.seen(), placed.frame),
                (None, Some(fit)) => (on_screen(fit, placed.frame, set.cell), placed.frame),
                (None, None) => {
                    let Rect { w, h, .. } = placed.picture;
                    let all = [0, 0, w * set.cell.w, h * set.cell.h].map(|side| side as f32);
                    (all, placed.picture)
                }
            };
            shadow(canvas, seen, frame, set);
        }
        if let Some(picture) = &self.picture {
            let at = if self.fit.is_some() { placed.frame } else { placed.picture };
            canvas.picture(at, picture.id(), area, set.ground);
        }
        self.placed = placed;
        // its body is in the frames: until there are any it is a picture of its own
        if self.fit.is_none()
            && let (Some((picture, _)), false) = (&self.pill, self.placed.bar.is_empty())
        {
            canvas.picture(self.placed.bar, picture.id(), area, set.ground);
        }
        self.paint_bar(canvas, set);
    }

    /// What is written on the bar. The cells go when they have become as the bar's body, which
    /// the picture under them has too: from there on that fades.
    fn paint_bar(&self, canvas: &mut Canvas<'_>, set: &Setting) {
        let Some(shows) = self.shows(set).filter(|_| set.lit && self.light > 0.5) else { return };
        let Placed { bar, plan, .. } = &self.placed;
        if bar.is_empty() {
            return;
        }
        let ends = Plan::ends(plan.tall, set.cell);
        let tones = set.tones.at((self.light - 0.5) * 2.0);
        let body = tones.body;
        let inner = Rect { x: bar.x + ends, w: bar.w - 2 * ends, ..*bar };
        // the button, the line and the knob are shapes, which lie on a shape and not on cells
        canvas.shape(Shape { area: inner, fill: body, stands: Some(body), ..Shape::default() });
        canvas.fill_rect(inner, body);
        let mut brush = Brush { canvas, masks: set.masks, tones, bg: body };
        let over = match self.held {
            Some(Held::Line(_)) => Some(Does::Line),
            Some(Held::Loudness) => Some(Does::Loudness),
            _ => self.pointed(),
        };
        brush.bar(plan, *bar, &shows, Way { over, whole: set.whole });
        if let Some((at, says)) = self.bubble(&self.placed, set) {
            brush.write(at.x + 1, at.y, &says, tones.text);
        }
    }

    // ---- the pointer -----------------------------------------------------------------------

    /// A mouse event of the screen; `origin` is the widget's place there.
    pub fn mouse(&mut self, event: &MouseEvent, origin: Point, set: &Setting) -> Pointed {
        let at = Point::new(event.x - origin.x, event.y - origin.y);
        let px = if event.px >= 0 { event.px - origin.x * set.cell.w } else { -1 };
        match event.kind {
            MouseKind::Press if event.button == 0 => self.press(event, at, px, set),
            MouseKind::Motion => self.motion(event, at, px, set),
            MouseKind::Release => match self.held.take() {
                Some(Held::Line(goes)) => {
                    if let Some(run) = self.run() {
                        run.pause(!goes);
                    }
                    Pointed::Done
                }
                // a click: one of two, maybe
                Some(Held::Picture(_, false)) | None => Pointed::Nothing,
                Some(_) => Pointed::Done,
            },
            MouseKind::WheelUp | MouseKind::WheelDown => {
                let on_sound = matches!(self.at(at), Some(Does::Sound | Does::Loudness));
                let up = event.kind == MouseKind::WheelUp;
                if self.has_line() && (on_sound || !set.viewer) {
                    Pointed::Louder(if up { LOUDER } else { -LOUDER })
                } else {
                    Pointed::Nothing
                }
            }
            _ => Pointed::Nothing,
        }
    }

    #[cfg(test)]
    pub fn placed(&self) -> &Placed {
        &self.placed
    }

    /// What of the bar is at a cell.
    pub fn at(&self, at: Point) -> Option<Does> {
        self.placed.plan.at(self.placed.bar, at.x, at.y).filter(|_| self.light > 0.0)
    }

    fn press(&mut self, event: &MouseEvent, at: Point, px: i32, set: &Setting) -> Pointed {
        match self.at(at) {
            Some(Does::Line) if self.run().is_some() => {
                let goes = self.goes();
                self.held = Some(Held::Line(goes));
                if let Some(run) = self.run() {
                    run.pause(true);
                }
                return self.drag(at, px, set);
            }
            Some(Does::Loudness) => {
                self.held = Some(Held::Loudness);
                return self.drag(at, px, set);
            }
            Some(does) => return Pointed::Does(does),
            None if self.placed.bar.contains(at.x, at.y) => return Pointed::Done,
            None => {}
        }
        if self.loupe.as_ref().is_some_and(|loupe| loupe.is_cut()) {
            self.held = Some(Held::Picture(pixel(event, set.cell), false));
            return Pointed::Done;
        }
        if self.plays() && self.placed.picture.contains(at.x, at.y) {
            return Pointed::Does(Does::Toggle);
        }
        Pointed::Nothing
    }

    fn motion(&mut self, event: &MouseEvent, at: Point, px: i32, set: &Setting) -> Pointed {
        match self.held {
            Some(Held::Picture(last, moved)) => {
                let now = pixel(event, set.cell);
                for loupe in self.loupes() {
                    loupe.drag([now[0] - last[0], now[1] - last[1]]);
                }
                self.held = Some(Held::Picture(now, moved || now != last));
                return Pointed::Done;
            }
            Some(_) => return self.drag(at, px, set),
            None => {}
        }
        // of a bar that has faded away too: the pointer brings it back
        let over = self.placed.plan.at(self.placed.bar, at.x, at.y).map(|does| (does, at, px));
        if std::mem::replace(&mut self.over, over) == over {
            Pointed::Nothing
        } else {
            Pointed::Done
        }
    }

    /// The pointer went elsewhere.
    pub fn left(&mut self) {
        (self.over, self.tip) = (None, None);
    }

    /// The line or the volume follows the pointer.
    fn drag(&mut self, at: Point, px: i32, set: &Setting) -> Pointed {
        let does = if self.held == Some(Held::Loudness) { Does::Loudness } else { Does::Line };
        self.over = Some((does, at, px));
        let Some(cells) = self.placed.plan.cells(does, self.placed.bar) else {
            return Pointed::Done;
        };
        let part = bar::along(cells, at, px, set.cell);
        if does == Does::Loudness {
            return Pointed::Volume((part * 100.0).round() as i32);
        }
        if let Some(length) = self.length() {
            self.seek(length * part);
        }
        Pointed::Done
    }

    /// The pixel of the loupe's frame under the pointer.
    pub fn spot(&self, event: &MouseEvent, origin: Point, set: &Setting) -> Option<[f32; 2]> {
        let [x, y] = pixel(event, set.cell);
        let Rect { x: left, y: top, .. } = self.placed.frame;
        let from = [(origin.x + left) * set.cell.w, (origin.y + top) * set.cell.h];
        self.loupe.is_some().then(|| [x - from[0] as f32, y - from[1] as f32])
    }
}

/// The room a picture is looked at in, in frames of at most `most` pixels, and those frames.
pub fn closer(area: Rect, set: &Setting, most: Size) -> (loupe::Room, Fit) {
    let whole = [(area.w * set.cell.w).max(1) as f32, (area.h * set.cell.h).max(1) as f32];
    let scale = (most.w as f32 / whole[0]).min(most.h as f32 / whole[1]).clamp(0.01, 1.0);
    let [wide, high] = whole.map(|side| ((side * scale) as i32).max(1));
    let size = Size::new(wide, high);
    // half a cell is all that blocks can tell apart
    let blocks = [set.cell.w as f32 * scale, set.cell.h as f32 / 2.0 * scale];
    let grid = if set.colors == Colors::Full { [1.0; 2] } else { blocks };
    let home = [wide as f32 / 2.0, high as f32 / 2.0];
    let cells = Size::new(area.w, area.h);
    let fit = Fit { cells, pixels: size, image: size, at: Point::new(0, 0) };
    (loupe::Room { size, home, grid, scale }, fit)
}

/// Where the pointer is on the screen, in pixels.
fn pixel(event: &MouseEvent, cell: Size) -> [f32; 2] {
    let along = |pixel: i32, cells: i32, side: i32| {
        if pixel >= 0 { pixel as f32 } else { (cells as f32 + 0.5) * side as f32 }
    };
    [along(event.px, event.x, cell.w), along(event.py, event.y, cell.h)]
}

/// A soft shadow around a picture that is at `seen` within `frame`, in the screen's pixels.
fn shadow(canvas: &mut Canvas<'_>, seen: Area, frame: Rect, set: &Setting) {
    let area = outward(seen, frame, set.cell);
    if area.is_empty() || !canvas.has_shapes() {
        return;
    }
    // a picture seldom ends where a cell does
    let (x, y) = (area.x - frame.x, area.y - frame.y);
    let part =
        |pixels: f32, side: i32| (pixels * 16.0 / side as f32).round().clamp(0.0, 15.0) as u8;
    let inset = [
        part(seen[0] - (x * set.cell.w) as f32, set.cell.w),
        part(seen[1] - (y * set.cell.h) as f32, set.cell.h),
        part(((x + area.w) * set.cell.w) as f32 - seen[2], set.cell.w),
        part(((y + area.h) * set.cell.h) as f32 - seen[3], set.cell.h),
    ];
    canvas.shape(Shape {
        kind: ShapeKind::Shadow,
        area,
        inset,
        radius: 56,
        blur: 24,
        strength: 200,
        fill: Color::rgb(0, 0, 0),
        stands: Some(set.ground),
        ..Shape::default()
    });
}

/// Where the picture of frames made as `fit` says is within `frame`, in the screen's pixels.
fn on_screen(fit: &Fit, frame: Rect, cell: Size) -> Area {
    let wide = (frame.w * cell.w) as f32 / fit.pixels.w.max(1) as f32;
    let high = (frame.h * cell.h) as f32 / fit.pixels.h.max(1) as f32;
    let (left, top) = (fit.at.x as f32, fit.at.y as f32);
    let (right, bottom) = (left + fit.image.w as f32, top + fit.image.h as f32);
    [left * wide, top * high, right * wide, bottom * high]
}

/// The cells `area`, in pixels of `frame`, takes at least a part of.
fn outward(area: Area, frame: Rect, cell: Size) -> Rect {
    let (wide, high) = (cell.w.max(1) as f32, cell.h.max(1) as f32);
    let (left, top) = ((area[0] / wide).floor() as i32, (area[1] / high).floor() as i32);
    let (right, bottom) = ((area[2] / wide).ceil() as i32, (area[3] / high).ceil() as i32);
    Rect::new(frame.x + left, frame.y + top, right - left, bottom - top)
}

/// Cells within `frame` as pixels of it, when it has `of` of those.
fn within(cells: Rect, frame: Rect, of: Size) -> Area {
    let along = |cells: i32, all: i32, pixels: i32| cells as f32 * pixels as f32 / all as f32;
    let (x, y) = (cells.x - frame.x, cells.y - frame.y);
    [
        along(x, frame.w, of.w),
        along(y, frame.h, of.h),
        along(x + cells.w, frame.w, of.w),
        along(y + cells.h, frame.h, of.h),
    ]
}

fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// The cells a picture may take of `area`.
pub fn margins(area: Rect) -> Size {
    let room = inner(area);
    Size::new(room.w, room.h)
}

fn inner(area: Rect) -> Rect {
    Rect::new(area.x + 1, area.y, area.w - 2, area.h - i32::from(area.h > 4))
}

/// The cells a picture takes at its own size, at most `room`: blown up it only gets blurred.
/// A tiny one still has to be seen.
pub fn natural(look: &Look, room: Size, cell: Size) -> Size {
    let cell = if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) };
    let longest = look.width.max(look.height);
    let grow = if longest < 128.0 { (128.0 / longest).floor() } else { 1.0 };
    let cells = |pixels: f64, cell: i32| (pixels * grow / f64::from(cell)).ceil().max(1.0) as i32;
    Size::new(cells(look.width, cell.w).min(room.w), cells(look.height, cell.h).min(room.h))
}

/// Seconds as a player's clock shows them.
pub fn clock(seconds: f64) -> String {
    let all = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use qxtui::core::theme::Theme;

    use super::*;

    const AREA: Rect = Rect::new(3, 4, 106, 25);

    fn viewer() -> Setting {
        let tones = Tones::of(&Theme::default());
        Setting {
            colors: Colors::Full,
            cell: Size::new(12, 24),
            masks: None,
            tones,
            ground: tones.stage,
            viewer: true,
            whole: false,
            steps: true,
            lit: true,
            volume: 100,
            muted: false,
        }
    }

    /// A video of a minute, this wide and 1000 pixels high.
    fn video(width: i32) -> Stage {
        let look = Look { width: f64::from(width), height: 1000.0, rate: Some(25.0), tiles: None };
        let mut stage = Stage::new(Format::Matroska, 0);
        stage.look = Some(look);
        stage.info = Some(Info { picture: Some(look), length: Some(60.0), ..Info::default() });
        stage
    }

    #[test]
    fn beside_the_round_ends_of_a_bar_is_the_small_picture_it_floats_on() {
        let set = viewer();
        // red tells how far to the right a pixel is, green how far down
        let size = Size::new(200, 100);
        let pixel = |n: i32| [(n % 200) as u8, (n / 200) as u8, 0, 255];
        let level = || Level { size, bytes: (0..20_000).flat_map(pixel).collect() };
        for (width, is_on) in [(2000, true), (400, false)] {
            let mut stage = video(width);
            stage.small = Some(level());
            let Placed { picture, bar, .. } = stage.place(AREA, &set);
            assert_eq!(picture.x < bar.x && bar.right() < picture.right(), is_on);
            let (pill, bytes) = stage.new_pill(AREA, &set).unwrap();
            let at = |x: i32, y: i32| {
                let at = (y * pill.size.w + x) as usize * 4;
                <[u8; 4]>::try_from(&bytes[at..at + 4]).unwrap()
            };
            let Size { w, h } = pill.size;
            let body = set.tones.body;
            assert_eq!(at(w / 2, h / 2), [body.r(), body.g(), body.b(), 255]);
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                let [red, green, _, alpha] = at(x, y);
                assert_eq!(alpha, if is_on { 255 } else { 0 }, "{width}: at {x}, {y}");
                if is_on {
                    let across =
                        f64::from((bar.x - picture.x) * 12 + x) / f64::from(picture.w * 12);
                    let down = f64::from((bar.y - picture.y) * 24 + y) / f64::from(picture.h * 24);
                    let is_near = |seen: u8, is: f64| (f64::from(seen) - is).abs() < 2.0;
                    let place = (across * 200.0, down * 100.0);
                    assert!(
                        is_near(red, place.0) && is_near(green, place.1),
                        "{red}, {green} at {place:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_bar_lies_on_the_picture_or_below_it_and_never_on_its_edge() {
        let set = viewer();
        let (mut on, mut below) = (0, 0);
        for width in (200..4000).step_by(40) {
            let Placed { picture, bar, plan, .. } = video(width).place(AREA, &set);
            assert!(!plan.is_empty() && bar.bottom() < AREA.bottom(), "{width}: {bar:?}");
            if bar.y >= picture.bottom() {
                below += 1;
            } else {
                on += 1;
                assert!(bar.bottom() < picture.bottom(), "{width}: {bar:?} on {picture:?}");
            }
        }
        assert!(on > 9 && below > 9, "{on} and {below}");
    }
}
