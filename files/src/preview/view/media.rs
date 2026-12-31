//! Pictures, videos and songs in the preview: decoding them, playing them, looking closer, and
//! the bar that comes and goes.

use std::borrow::Cow;
use std::thread;

use qxtui::anim::Transition;
use qxtui::core::Ui;
use qxtui::core::theme::Theme;

use super::super::bar::Does;
use super::super::blend::Laid;
use super::super::loupe::{self, Level, Loupe};
use super::super::media;
use super::super::stage::{self, Coming, SQUARE, Setting};
use super::super::tones::Tones;
use super::*;

/// The bar goes this long after the last key or movement, and takes this long for it.
const LEAVES: Duration = Duration::from_millis(2000);
/// How long the pointer stands on a sign before it is told what that is for.
const RESTS: Duration = Duration::from_millis(500);
const FADE: Duration = Duration::from_millis(300);
/// How far a key or a sign goes in something that plays, in seconds.
const LEAP: f64 = 10.0;
/// A turn of the wheel says more than once that it turns: it goes one file on in this time.
pub const NOTCH: Duration = Duration::from_millis(110);
/// The most pixels of a picture that are kept to look closer.
const PIXELS: f64 = 50e6;
/// How long it takes at least and at most until the time is painted again.
const TIME: (f64, f64) = (0.034, 0.25);

/// The room a picture is decoded for.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub area: Rect,
    pub set: Setting,
    /// The largest frame the terminal takes of what moves.
    pub most: Size,
}

impl Room {
    pub fn is_empty(&self) -> bool {
        self.area.w < 4 || self.area.h < 1
    }
}

pub(super) struct Opened {
    pub info: Info,
    /// Its picture's pixels, if it stands still.
    pub still: Option<(Fit, Vec<u8>)>,
    /// The small picture's pixels otherwise: the bar floats on them until there is a frame.
    pub small: Option<Level>,
}

/// Opens a file and decodes its picture for `room`, unless it is one that moves.
/// `thumb`: the small picture there is of it already.
pub(super) fn open(
    path: &Path,
    format: Format,
    known: Option<Info>,
    thumb: Option<&Thumb>,
    room: &Room,
    cancel: &Cancel,
) -> Result<Opened, Failed> {
    let info = match known {
        Some(info) => info,
        None => media::probe(path, format, cancel)?,
    };
    let mut stage = Stage::new(format, 0);
    stage.info = Some(info.clone());
    let set = &room.set;
    if set.colors == Colors::None {
        return Ok(Opened { info, still: None, small: None });
    }
    let Some(fit) = stage.still(room.area, set, room.most) else {
        let small = thumb.and_then(|thumb| media::unpacked(&thumb.png));
        let small = small.map(|(size, bytes)| Level { size, bytes: bytes.to_vec() });
        return Ok(Opened { info, still: None, small });
    };
    let drawn = |look: &Look| media::still(path, format, look, fit, 0.0, cancel);
    let pixels = if !stage.is_song() {
        info.picture.as_ref().map(drawn).transpose()?
    } else {
        // the song is heard also where its cover is broken
        let found = info.picture.as_ref().and_then(|look| drawn(look).ok());
        let mut pixels = found.unwrap_or_else(|| stage::drawn_cover(&fit, &set.tones));
        stage::finish(&mut pixels, &fit, set.cell);
        Some(pixels)
    };
    Ok(Opened { info, still: pixels.map(|pixels| (fit, pixels)), small: None })
}

/// What a file says of itself, for the line under its name. In the viewer a song's title stands
/// beside its cover already.
fn said(info: &Info, viewer: bool) -> Vec<String> {
    let is_song = info.sound && info.picture.is_none_or(|look| look.rate.is_none());
    let named = [&info.title, &info.artist, &info.album].into_iter().flatten();
    let named = named.filter(|_| !(viewer && is_song)).cloned();
    // a cover's size says nothing of the song
    let size = info.picture.filter(|_| !is_song);
    let size = size.map(|look| format!("{} × {}", look.width.round(), look.height.round()));
    named.chain(size).chain(info.length.map(clock)).collect()
}

/// Lets `loupe` draw a picture of its own, which is shown from its first frame on.
fn draw<A: App>(
    cx: &mut Cx<'_, A, PreviewEvent>,
    stage: &mut Stage,
    set: &Setting,
    loupe: Loupe,
    fit: Fit,
) where
    A::Msg: Send,
{
    let loupe = Arc::new(loupe);
    let (picture, frames) = cx.ui.video(fit.pixels, Pixels::Rgba);
    let id = picture.id();
    stage.coming =
        Some(Coming { id, picture: Some(picture), fit, loupe: Some(Arc::clone(&loupe)) });
    stage.lay_coming(set);
    let (me, sender) = (cx.ui.me(), cx.ui.sender());
    // for as long as the picture is looked at in this room
    _ = thread::Builder::new().name("loupe".into()).spawn(move || {
        loupe.show(frames, || sender.to(me, Said::Drawn(Arc::clone(&loupe))));
    });
}

impl Preview {
    pub(super) fn setting(&self, theme: &Theme, colors: Colors, cell: Size) -> Setting {
        let tones = Tones::of(theme);
        Setting {
            colors,
            cell: if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) },
            masks: None,
            tones,
            ground: self.ground(theme),
            viewer: self.viewer,
            whole: self.whole,
            steps: self.many,
            lit: self.lights.is_none(),
            volume: self.volume,
            muted: self.muted,
        }
    }

    /// What everything stands on.
    pub(super) fn ground(&self, theme: &Theme) -> Color {
        if self.viewer { Tones::of(theme).stage } else { theme.get(ThemeRole::PanelBg) }
    }

    pub(super) fn room<A: App>(&self, ui: &mut Ui<A>, rect: Rect) -> Room {
        let can = ui.pictures_can();
        let set = self.setting(ui.theme(), can.colors, ui.cell_pixels());
        Room { area: self.areas(Size::new(rect.w, rect.h)).content, set, most: can.video }
    }

    /// Opens what a decoder is needed for, decodes it for the room there is now, or lets it
    /// play: whatever is still to be done.
    pub(super) fn decode<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        let rect = cx.ui.rect();
        let room = self.room(&mut cx.ui, rect);
        let (Content::Media(stage), Some(path)) = (&mut self.content, self.path.clone()) else {
            return;
        };
        // without a place yet it comes once it has one
        if room.is_empty() {
            return;
        }
        if stage.moving().is_some() && stage.run.is_some() {
            let fit = stage.framed(room.area, &room.set, Some(room.most));
            if let (Some(fit), Some(run)) = (fit, stage.run()) {
                run.refit(fit);
                // the cells it has now are laid out for this
                match &mut stage.coming {
                    Some(coming) => coming.fit = fit,
                    None => stage.fit = Some(fit),
                }
            }
            return;
        }
        if stage.run.is_none() && stage.plays() {
            self.play(cx);
        }
        let Content::Media(stage) = &mut self.content else { return };
        let fit = stage.still(room.area, &room.set, room.most);
        if stage.info.is_some() && (fit.is_none() || fit == stage.made) {
            return;
        }
        let is_sharp = stage.loupes().any(Loupe::is_sharp);
        if is_sharp {
            stage.made = fit;
            return;
        }
        let (format, known, thumb) = (stage.format, stage.info.clone(), stage.thumb.clone());
        self.start(cx, move |cancel| {
            Answer::Opened(open(&path, format, known, thumb.as_ref(), &room, cancel))
        });
    }

    /// Takes in what a job found when it opened the file.
    pub(super) fn open_up<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        Opened { info, still, small }: Opened,
    ) where
        A::Msg: Send,
    {
        let Content::Media(stage) = &mut self.content else { return };
        if let Some(facts) = &mut self.facts {
            facts.content = said(&info, self.viewer);
        }
        let info_look = info.picture;
        stage.info = Some(info);
        stage.small = small;
        if stage.is_song()
            && let (Some(info), Some(path)) = (&mut stage.info, &self.path)
        {
            // a song nobody has named goes by its file
            let name = || path.file_stem().map(|name| name.to_string_lossy().into_owned());
            info.title = info.title.take().or_else(name);
        }
        let song = stage.is_song();
        let look = info_look.or(song.then_some(SQUARE));
        // without a cover to come, or a terminal without pictures: this is all there will be
        let none_to_come = still.is_none() && info_look.is_none();
        if let Some((fit, pixels)) = still {
            stage.made = Some(fit);
            if self.viewer && !song {
                stage.look = info_look.or(stage.look);
                stage.is_small = false;
                let level = Level { size: fit.pixels, bytes: pixels };
                if stage.loupes().next().is_some() {
                    let level = Arc::new(level);
                    stage.loupes().for_each(|loupe| loupe.renew(&level));
                } else {
                    self.look_through(cx, level);
                }
            } else {
                let still = Still::pixels(fit.pixels, Pixels::Rgba, pixels);
                if let Some(look) = look {
                    self.bring(cx, still, look, Some(fit));
                }
            }
        }
        if none_to_come || cx.ui.pictures_can().colors == Colors::None {
            self.go_over(cx);
        }
        self.told(cx);
        self.wake(cx);
    }

    // ---- looking closer --------------------------------------------------------------------

    /// Shows a picture so that one can go closer to it.
    fn look_through<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, level: Level)
    where
        A::Msg: Send,
    {
        let rect = cx.ui.rect();
        let Room { area, set, most } = self.room(&mut cx.ui, rect);
        let Content::Media(stage) = &mut self.content else { return };
        let Some(look) = stage.look else { return };
        let (room, fit) = stage::closer(area, &set, most);
        let side = [look.width as f32, look.height as f32];
        draw(cx, stage, &set, Loupe::new(side, room, level, Laid::default()), fit);
    }

    /// The first frame of `loupe` is there: from now on that is what is on the screen.
    pub(super) fn seen<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, loupe: &Arc<Loupe>) {
        let Content::Media(stage) = &self.content else { return };
        if loupe.has_bar() && stage.loupe.as_ref().is_some_and(|of| Arc::ptr_eq(of, loupe)) {
            return self.light_up(cx);
        }
        let is_it = |of: &&Coming| of.loupe.as_ref().is_some_and(|of| Arc::ptr_eq(of, loupe));
        let Some(cells) = stage.coming.as_ref().filter(is_it).map(|coming| coming.fit.cells) else {
            return;
        };
        let is_first = stage.loupe.is_none();
        self.take_over();
        if is_first {
            self.go_over(cx);
            self.wake(cx);
        }
        if self.ahead.is_some_and(|ahead| ahead.cells == cells) {
            self.filled(cx);
        }
        if loupe.has_bar() {
            self.light_up(cx);
        }
        cx.ui.repaint();
    }

    /// The first frame of the video is on its way. What is on the screen stays until the
    /// terminal has it: switching before that shows a blank.
    fn send_off<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        let Content::Media(stage) = &mut self.content else { return };
        let Some(coming) = &mut stage.coming else { return };
        let Some(picture) = coming.picture.take() else { return };
        let (cells, part) = (coming.fit.cells, self.part);
        cx.ui.when_there(picture, cells, move |picture| Box::new(Said::Moving(part, picture)));
    }

    /// The terminal has it.
    pub(super) fn moved<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, picture: Picture) {
        let Content::Media(stage) = &mut self.content else { return };
        // one that was waited for before another took its place comes too late
        let Some(coming) = stage.coming.as_mut().filter(|coming| coming.id == picture.id()) else {
            return;
        };
        coming.picture = Some(picture);
        self.take_over();
        self.go_over(cx);
        self.wake(cx);
        if let Content::Media(stage) = &self.content
            && stage.run().is_some_and(Run::has_bar)
        {
            self.light_up(cx);
        }
    }

    /// What was coming is what is on the screen from now on.
    fn take_over(&mut self) {
        if let Content::Media(stage) = &mut self.content
            && let Some(Coming { picture: Some(picture), fit, loupe, .. }) =
                stage.coming.take_if(|coming| coming.picture.is_some())
        {
            if let Some(before) = std::mem::replace(&mut stage.loupe, loupe) {
                before.stop();
            }
            stage.look = stage.info.as_ref().and_then(|info| info.picture);
            (stage.picture, stage.fit) = (Some(picture), Some(fit));
            stage.small = None;
            stage.is_small = false;
            // the small one may still be on its way
            stage.number = self.pictures;
        }
    }

    /// Changes how the picture is looked at; `false` if there is none to look closer at.
    fn closer<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        change: impl Fn(&Loupe, bool),
    ) -> bool
    where
        A::Msg: Send,
    {
        let gently = cx.ui.theme().shapes.glide > 0;
        let Content::Media(stage) = &self.content else { return false };
        if stage.loupes().next().is_none() {
            return false;
        }
        stage.loupes().for_each(|loupe| change(loupe, gently));
        self.sharpen(cx);
        true
    }

    /// Reads the picture at its own size once that is seen.
    fn sharpen<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        let Content::Media(stage) = &mut self.content else { return };
        let needs = stage.loupes().any(Loupe::needs_more);
        let (Some(look), Some(path)) = (stage.look, self.path.clone()) else { return };
        if !needs || stage.sharpens {
            return;
        }
        stage.sharpens = true;
        let least = stage.made.map_or(1, |fit| fit.pixels.w);
        let (format, part) = (stage.format, self.part);
        _ = cx.ui.spawn(move |cancel| {
            let shrink = (PIXELS / (look.width * look.height)).sqrt().min(1.0);
            let side = |side: f64| ((side * shrink).round() as i32).max(1);
            let size = Size::new(side(look.width), side(look.height));
            let fit = Fit { cells: size, pixels: size, image: size, at: Point::new(0, 0) };
            let whole = media::still(&path, format, &look, fit, 0.0, cancel).ok();
            let levels = whole.map(|bytes| loupe::halves(Level { size, bytes }, least));
            Box::new(Said::Sharp(part, levels.unwrap_or_default()))
        });
    }

    pub(super) fn sharp(&mut self, levels: Vec<Arc<Level>>) {
        if let Content::Media(stage) = &self.content
            && !levels.is_empty()
        {
            stage.loupes().for_each(|loupe| loupe.sharpen(&levels));
        }
    }

    // ---- playing ---------------------------------------------------------------------------

    /// Lets the video or the sound begin.
    fn play<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        let rect = cx.ui.rect();
        let room = self.room(&mut cx.ui, rect);
        let can = cx.ui.pictures_can();
        let (Content::Media(stage), Some(path)) = (&mut self.content, self.path.clone()) else {
            return;
        };
        let has_sound = stage.info.as_ref().is_some_and(|info| info.sound);
        let mut screen = None;
        if let Some((look, rate)) = stage.moving().filter(|_| can.colors != Colors::None) {
            (stage.look, stage.is_small) = (Some(look), false);
            if let Some(fit) = stage.framed(room.area, &room.set, Some(can.video)) {
                let (picture, frames) = cx.ui.video(fit.pixels, Pixels::Rgba);
                let id = picture.id();
                stage.coming = Some(Coming { id, picture: Some(picture), fit, loupe: None });
                let rate = rate.min(f64::from(can.rate.max(1)));
                screen = Some(Screen { frames, rate });
            }
        }
        if screen.is_none() && !has_sound {
            return;
        }
        let begins = self.begins.take().filter(|(of, _)| *of == path).map(|(_, at)| at);
        // many a video begins in black, which is not to stand there
        let long = stage.moving().is_some() && stage.length().is_some_and(|length| length > 6.0);
        stage.poster = !self.plays && begins.is_none();
        let from = begins.unwrap_or(if stage.poster && long { 3.0 } else { 0.0 });
        let fit = stage.coming.as_ref().map(|coming| coming.fit);
        let run = Arc::new(Run::new(fit, has_sound, from, !self.plays));
        run.set_volume(self.volume, self.muted);
        self.search_turn += 1;
        let number = self.search_turn;
        stage.run = Some((number, Arc::clone(&run)));
        let source = Source { path, format: stage.format };
        self.dress(cx);
        let (me, sender, players) = (cx.ui.me(), cx.ui.sender(), self.players);
        _ = cx.ui.spawn(move |_| {
            let say = |note| sender.to(me, Said::Playing(number, Ok(note)));
            let end = run.play(&source, screen, players, &say);
            Box::new(Said::Playing(number, end.map(|()| Note::Changed)))
        });
        self.keep_time(cx);
        self.wake(cx);
    }

    /// The time is painted for as long as it goes on and is seen.
    pub(super) fn keep_time<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        let every = match &self.content {
            Content::Media(stage) if stage.has_line() && stage.goes() && stage.light > 0.5 => {
                // about as often as the line gets a pixel longer
                let pixel = stage.length().unwrap_or(0.0) / 400.0;
                Some(Duration::from_secs_f64(pixel.clamp(TIME.0, TIME.1)))
            }
            _ => None,
        };
        match every {
            Some(every) if self.clock.is_none() => {
                self.clock = Some(cx.ui.every(CLOCK, every));
            }
            None => {
                if let Some(timer) = self.clock.take() {
                    cx.ui.cancel(timer);
                }
            }
            Some(_) => {}
        }
    }

    fn toggle<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) -> bool
    where
        A::Msg: Send,
    {
        let Content::Media(stage) = &mut self.content else { return false };
        if !stage.plays() {
            return false;
        }
        if std::mem::take(&mut stage.poster) {
            stage.seek(0.0);
        }
        match stage.run() {
            Some(run) => run.toggle(),
            None => self.play(cx),
        }
        self.keep_time(cx);
        true
    }

    /// Some seconds on, or back.
    fn leap(&mut self, by: f64) {
        if let Content::Media(stage) = &mut self.content
            && let Some(at) = stage.run().map(|run| run.standing().at)
        {
            stage.poster = false;
            stage.seek(at + by);
        }
    }

    pub(super) fn playing<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        number: u64,
        note: Result<Note, Failed>,
    ) where
        A::Msg: Send,
    {
        let Content::Media(stage) = &mut self.content else { return };
        if stage.run.as_ref().map(|(number, _)| *number) != Some(number) {
            return;
        }
        match note {
            Ok(Note::Seen) => {
                self.send_off(cx);
            }
            // until the video is on the screen its bar is not
            Ok(Note::Bar) if stage.coming.is_some() => return,
            Ok(Note::Bar) => return self.light_up(cx),
            Ok(Note::Changed) => {}
            Err(failed) => {
                self.fail(cx, &failed);
                return cx.ui.emit(PreviewEvent::Failed);
            }
        }
        self.keep_time(cx);
        self.wake(cx);
    }

    /// How far the file on the screen is, to go on there somewhere else.
    pub fn standing(&self) -> Option<(PathBuf, f64)> {
        let Content::Media(stage) = &self.content else { return None };
        let now = stage.run().filter(|_| stage.has_line())?.standing();
        Some((self.facts.as_ref()?.path.clone(), if now.over { 0.0 } else { now.at }))
    }

    /// The next time this file is shown it goes on there.
    pub fn go_on(&mut self, standing: Option<(PathBuf, f64)>) {
        self.begins = standing;
    }

    // ---- what is asked of it ---------------------------------------------------------------

    /// The keys of pictures and of what plays.
    pub(super) fn media_key<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        key: &KeyEvent,
    ) -> bool
    where
        A::Msg: Send,
    {
        let Content::Media(stage) = &self.content else { return false };
        let does = match key.key {
            Key::Enter => Does::Toggle,
            Key::Left if key.shift && stage.has_line() => Does::Back,
            Key::Right if key.shift && stage.has_line() => Does::On,
            Key::Left | Key::Right | Key::Up | Key::Down if key.shift => {
                let by = match key.key {
                    Key::Left => [1.0, 0.0],
                    Key::Right => [-1.0, 0.0],
                    Key::Up => [0.0, 1.0],
                    _ => [0.0, -1.0],
                };
                return self.closer(cx, |loupe, _| loupe.drag(by.map(|by| by * 96.0)));
            }
            Key::Char => match key.ch {
                'p' => Does::Toggle,
                'm' => Does::Sound,
                'r' => Does::Turn,
                'f' => Does::Whole,
                '0' => return self.closer(cx, |loupe, gently| loupe.set(0.0, gently)),
                '1' => return self.closer(cx, |loupe, gently| loupe.set(1.0, gently)),
                '+' | '=' if stage.loupes().next().is_some() => Does::More,
                '-' if stage.loupes().next().is_some() => Does::Less,
                '+' | '=' if stage.plays() => {
                    self.set_volume(self.volume + LOUDER, true);
                    return true;
                }
                '-' if stage.plays() => {
                    self.set_volume(self.volume - LOUDER, true);
                    return true;
                }
                _ => return false,
            },
            _ => return false,
        };
        self.does(cx, does)
    }

    /// What a sign of the bar is for; `false` if there is nothing here it could do it to.
    fn does<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, does: Does) -> bool
    where
        A::Msg: Send,
    {
        let Content::Media(stage) = &self.content else { return false };
        let used = match does {
            Does::Previous | Does::Next => {
                cx.ui.emit(PreviewEvent::Step(if does == Does::Next { 1 } else { -1 }));
                true
            }
            Does::Toggle => return self.toggle(cx),
            Does::Back | Does::On => {
                self.leap(if does == Does::On { LEAP } else { -LEAP });
                true
            }
            Does::Sound => {
                let has_sound = stage.info.as_ref().is_some_and(|info| info.sound);
                if has_sound {
                    self.set_volume(self.volume, self.muted);
                }
                has_sound
            }
            Does::Less => self.closer(cx, |loupe, gently| loupe.step(-1, None, gently)),
            Does::More => self.closer(cx, |loupe, gently| loupe.step(1, None, gently)),
            Does::Percent => self.closer(cx, |loupe, gently| loupe.toggle(None, gently)),
            Does::Turn => self.closer(cx, |loupe, gently| loupe.turn(gently)),
            Does::Whole => {
                cx.ui.emit(PreviewEvent::Whole);
                true
            }
            Does::At | Does::Line | Does::Length | Does::Loudness => true,
        };
        self.keep_time(cx);
        used
    }

    pub(super) fn media_mouse<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        event: &MouseEvent,
    ) -> bool
    where
        A::Msg: Send,
    {
        let rect = cx.ui.rect();
        let set = self.room(&mut cx.ui, rect).set;
        let Content::Media(stage) = &mut self.content else { return false };
        let origin = Point::new(rect.x, rect.y);
        let was = stage.light;
        if event.kind == MouseKind::Press {
            stage.pressed = stage.spot(event, origin, &set);
        }
        let used = match stage.mouse(event, origin, &set) {
            Pointed::Nothing if self.viewer => match event.kind {
                MouseKind::WheelUp | MouseKind::WheelDown => {
                    if self.wheeled.is_none() {
                        self.wheeled = Some(cx.ui.after(WHEELED, NOTCH));
                        let by = if event.kind == MouseKind::WheelDown { 1 } else { -1 };
                        cx.ui.emit(PreviewEvent::Step(by));
                    }
                    true
                }
                _ => false,
            },
            Pointed::Nothing => false,
            Pointed::Done => true,
            Pointed::Does(does) => self.does(cx, does),
            Pointed::Volume(volume) => {
                self.set_volume(volume, true);
                true
            }
            Pointed::Louder(by) => {
                self.set_volume(self.volume + by, true);
                true
            }
        };
        self.rest(cx);
        self.keep_time(cx);
        self.wake(cx);
        used || was < 1.0
    }

    pub(super) fn media_double_click<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, at: Point)
    where
        A::Msg: Send,
    {
        let Content::Media(stage) = &self.content else { return };
        if stage.at(at).is_some() {
            return;
        }
        let spot = stage.pressed;
        if !self.closer(cx, |loupe, gently| loupe.toggle(spot, gently)) {
            // the clicks it is made of have stopped it and let it go on
            cx.ui.emit(PreviewEvent::Whole);
        }
    }

    // ---- the bar ---------------------------------------------------------------------------

    /// Somebody is there: the bar comes back at once, and goes after a while.
    pub fn wake<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        for timer in [self.leaves.take(), self.fading.take()].into_iter().flatten() {
            cx.ui.cancel(timer);
        }
        if let Content::Media(stage) = &self.content {
            self.leaves = Some(cx.ui.after(LEAVING, LEAVES));
            if stage.is_dark() && self.lights.is_none() {
                self.lights = Some(cx.ui.after(LIT, HOLDS));
            }
        }
        self.set_light(cx, 1.0);
    }

    /// The bar's body is on the screen: what is written on it goes along, and so does all else
    /// that lights up with it.
    pub(super) fn light_up<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        if let Some(limit) = self.lights.take() {
            cx.ui.cancel(limit);
            cx.ui.emit(PreviewEvent::Light(1.0));
            cx.ui.repaint();
        }
    }

    /// It goes unless it is needed.
    pub(super) fn leave<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        self.leaves = None;
        let Content::Media(stage) = &self.content else { return };
        let is_used = stage.is_held() || stage.pointed().is_some() || stage.is_song();
        let stands = stage.plays() && !stage.goes();
        if is_used || stands || stage.fit.is_none() {
            return;
        }
        let shows = Transition { duration: FADE, ..Transition::default() };
        self.fading = Some(cx.ui.animate(FADING, stage.light, 0.0, shows));
    }

    pub(super) fn set_light<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, light: f32) {
        let Content::Media(stage) = &mut self.content else { return };
        if stage.light != light {
            stage.light = light;
            if self.lights.is_none() {
                cx.ui.emit(PreviewEvent::Light(light));
            }
            self.keep_time(cx);
            cx.ui.repaint();
        }
    }

    /// Makes what belongs to the picture for the place it has now: before every frame.
    pub(super) fn dress<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        if !matches!(self.content, Content::Media(_)) {
            return;
        }
        let rect = cx.ui.rect();
        let room = self.room(&mut cx.ui, rect);
        let part = self.part;
        let top = self.caption && self.detail.is_some();
        let ahead = self.ahead.map(|ahead| Rect::new(0, 0, ahead.cells.w, ahead.cells.h));
        let Content::Media(stage) = &mut self.content else { return };
        if room.is_empty() {
            return;
        }
        let Room { area, set, most } = room;
        stage.top = top;
        if let (Some(loupe), Some(fit)) = (&stage.loupe, stage.fit) {
            // a bar that comes back while another room is on its way comes with that
            if self.lights.is_none() || self.ahead.is_none() {
                loupe.lay(stage.laid(&stage.place(stage.stands(area), &set), &fit, &set));
            }
            // one after the other: a room that changes all the time would never see one
            let (room, next) = stage::closer(ahead.unwrap_or(area), &set, most);
            if stage.coming.is_none() && (loupe.room, fit) != (room, next) {
                let loupe = loupe.moved(room);
                draw(cx, stage, &set, loupe, next);
            }
        } else if let Some(run) = stage.run()
            && let Some(fit) = stage.coming.as_ref().map(|coming| coming.fit).or(stage.fit)
        {
            run.lay(stage.laid(&stage.place(area, &set), &fit, &set));
        }
        stage.lay_coming(&set);
        if let Some((pill, pixels)) = stage.new_pill(area, &set) {
            let still = Still::pixels(pill.size, Pixels::Rgba, pixels);
            stage.pill = Some((cx.ui.picture(still), pill));
        }
        let title = stage.info.as_ref().and_then(|info| info.title.clone());
        if let (Some(title), Some(cells)) = (title, stage.large_title(area, &set))
            && stage.lettered.replace(cells) != Some(cells)
        {
            let (cell, ink) = (set.cell, set.tones.text);
            _ = cx.ui.spawn(move |cancel| {
                let size = Size::new(cells.w * cell.w, cells.h * cell.h);
                let drawn = media::letters(&title, size, cell, ink, cancel);
                Box::new(Said::Letters(part, drawn))
            });
        }
    }

    pub(super) fn letters<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        drawn: Option<(Size, Vec<u8>)>,
    ) {
        if let Content::Media(stage) = &mut self.content {
            let cell = cx.ui.cell_pixels();
            stage.lettering = drawn.map(|(size, pixels)| {
                let cells = Size::new(size.w / cell.w.max(1), size.h / cell.h.max(1));
                (cx.ui.picture(Still::pixels(size, Pixels::Rgba, pixels)), cells)
            });
        }
    }

    /// Once the pointer rests on a sign it is told what that is for; at once if it has just been
    /// told of another.
    fn rest<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        if let Some(timer) = self.rests.take() {
            cx.ui.cancel(timer);
        }
        let Content::Media(stage) = &mut self.content else { return };
        if !self.viewer || stage.pointed().is_none() {
            stage.tip = None;
        } else if stage.tip.is_some() {
            self.tell();
        } else {
            self.rests = Some(cx.ui.after(RESTED, RESTS));
        }
    }

    pub(super) fn tell(&mut self) {
        let Content::Media(stage) = &self.content else { return };
        let tip = stage.pointed().and_then(|does| Some((does, self.says(does)?)));
        if let Content::Media(stage) = &mut self.content {
            stage.tip = tip;
        }
    }

    /// What the sign at a cell of the widget is for, and its key.
    pub(super) fn hint(&self, at: Point) -> Option<(Does, Cow<'static, str>)> {
        let Content::Media(stage) = &self.content else { return None };
        let does = stage.at(at)?;
        Some((does, self.says(does)?))
    }

    pub(super) fn says(&self, does: Does) -> Option<Cow<'static, str>> {
        let Content::Media(stage) = &self.content else { return None };
        if does == Does::Sound
            && let Some(why) = stage.run().and_then(|run| run.standing().silent)
        {
            return Some(format!("No sound: {why}").into());
        }
        let says = match does {
            Does::Previous => "The one before  ←",
            Does::Next => "The next one  →",
            Does::Back => "10 seconds back  Shift+←",
            Does::On => "10 seconds on  Shift+→",
            Does::Toggle if stage.goes() => "Pause  P",
            Does::Toggle => "Play  P",
            Does::Sound => "Sound  M   louder  +   lower  -",
            Does::Less => "Smaller  -",
            Does::Percent => "Whole  0,  its own size  1",
            Does::More => "Larger  +",
            Does::Turn => "Turn it  R",
            Does::Whole if !self.viewer => "Open it over the window  F",
            Does::Whole if self.whole => "Back to the smaller view  F",
            Does::Whole => "Fill the window  F",
            Does::At | Does::Line | Does::Length | Does::Loudness => return None,
        };
        Some(says.into())
    }
}
