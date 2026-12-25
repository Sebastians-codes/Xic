//! The column beside the player: what is picked on the timeline and what can
//! be done to it; with nothing picked, to all of the clip. At its foot what the
//! copy comes to, and the button that makes it. Pure.

use super::mixer::Picked;
use super::view::{size, title, Page};
use super::*;
use crate::services::xlip::frame::SHAPES;
use crate::services::xlip::song::BEATS;
use crate::ui::scene::HAlign;

/// How high what is set on one line is.
const LINE: u32 = 28;
const GAP: u32 = 6;
/// What has only the sound of it on the soundboard.
const BOARD: (&str, Act, bool) = ("To soundboard", Act::Board, false);
/// The button that copies, and what is said over it.
const COPY: u32 = 42;
const SAID: u32 = 22;

type Choice = (String, Option<Act>);

/// Lines under each other, from the top of the column down.
struct Lines<'a, 'b> {
    page: &'a mut Page<'b>,
    r: Rect,
}

impl<'a, 'b> Lines<'a, 'b> {
    fn new(page: &'a mut Page<'b>, r: Rect) -> Self {
        Lines { page, r }
    }

    fn next(&mut self, h: u32) -> Rect {
        let at = Rect { h, ..self.r };
        let taken = (h + GAP).min(self.r.h);
        self.r = Rect { y: self.r.y + taken, h: self.r.h - taken, ..self.r };
        at
    }

    /// What it is about.
    fn head(&mut self, what: &str, about: &str) {
        let at = self.next(24);
        self.page.text(at, what, N::fg(), 18.0, HAlign::Left);
        let at = self.next(18);
        self.page.text(Rect { y: at.y - 4, ..at }, about, N::dim(), 12.0, HAlign::Left);
    }

    /// How it is done by hand, where there is room to say so.
    fn hint(&mut self, what: &str) {
        if self.r.h < 16 {
            return;
        }
        let at = self.next(16);
        self.page.text(at, what, N::dim(), 12.0, HAlign::Left);
    }

    /// `label` before what is set, which has the rest.
    fn labelled(&mut self, label: &str, wide: u32) -> Rect {
        let at = self.next(LINE);
        self.page.text(Rect { w: at.w - wide - 4, ..at }, label, N::fg(), 13.0, HAlign::Left);
        Rect::new(at.right() - wide, at.y, wide, at.h)
    }

    fn stepper(&mut self, label: &str, value: &str, act: impl Fn(bool) -> Act) {
        let at = self.labelled(label, 136);
        self.page.stepper(at, "", value, act);
    }

    fn switch(&mut self, label: &str, on: bool, act: Act) {
        let at = self.labelled(label, 40);
        self.page.switch(at, on, act);
    }

    fn choices(&mut self, all: &[Choice], on: Option<usize>) {
        let at = self.next(LINE);
        self.page.choices(at, all, on);
    }

    /// Side by side, all as wide; one that is strong is what is mostly meant.
    fn buttons(&mut self, all: &[(&str, Act, bool)]) {
        let at = self.next(LINE);
        let each = (at.w + GAP) / all.len().max(1) as u32;
        for (k, (label, act, strong)) in all.iter().enumerate() {
            self.page.button(Rect::new(at.x + k as u32 * each, at.y, each - GAP, at.h), label, *act, *strong);
        }
    }
}

fn tenths(n: u32) -> String {
    if n == 0 { "off".into() } else { format!("{} s", n as f64 / 10.0) }
}

fn times(by: f64) -> String {
    format!("{by:.2}\u{d7}")
}

fn choices(all: impl Iterator<Item = String>, act: fn(u8) -> Act) -> Vec<Choice> {
    all.enumerate().map(|(k, label)| (label, Some(act(k as u8)))).collect()
}

pub fn column(page: &mut Page, p: &Panel, r: Rect) {
    let foot = Rect::new(r.x, r.bottom() - COPY - SAID - 8, r.w, COPY + SAID + 8);
    let Some(of) = p.source() else {
        let known = p.path().is_some_and(|path| p.found.contains_key(path));
        return page.text(Rect { h: 24, ..r }, if known { "This file cannot be read as a video." } else { "" }, N::dim(), 13.0, HAlign::Left);
    };
    let edit = p.edit(&of);
    copying(page, p, &edit, &of, foot);
    let mut lines = Lines::new(page, Rect { h: foot.y - 6 - r.y, ..r });
    let l = &mut lines;
    if p.sharing {
        l.head("Size and quality", "Of the copy; the clip stays as it is");
        let r = l.r;
        return share::options(page, p, &edit, &of, r, true);
    }
    match p.pick {
        Pick::Nothing => whole(l, &edit, &of),
        Pick::Part(a, b) => part(l, &edit, &of, (a, b)),
        Pick::Parts(_) => several(l, &edit, &of, &p.spans()),
        Pick::Cut(k) => cut(l, &edit, &of, k),
        Pick::Frame => frame(l, &edit),
        Pick::Block(Sort::Zooms, k) => zoom(l, &edit, k),
        Pick::Block(Sort::Texts, k) => edit.texts.get(k).into_iter().for_each(|text| written(l, p, text)),
        Pick::Block(Sort::Songs, k) => song(l, p, &edit, k),
        Pick::Sound(q) => sound(l, p, &edit, &of, q),
        Pick::Track(k) => track(l, &edit, &of, k),
    }
}

/// What the copy comes to, and what makes it.
fn copying(page: &mut Page, p: &Panel, edit: &Edit, of: &Source, r: Rect) {
    let said = Rect { h: SAID, ..r };
    let main = Rect::new(r.x, r.bottom() - COPY, r.w, COPY);
    if let Some(ask) = &p.ask {
        return share::asked(page, ask, said, main);
    }
    if let Some(far) = p.making {
        share::making(page, main, far);
        return page.text(said, "Making the copy", N::dim(), 12.0, HAlign::Center);
    }
    if p.note.is_empty() && of.is_sound() {
        page.text(said, &share::comes_out(edit, of), N::dim(), 12.0, HAlign::Left);
    } else if p.note.is_empty() {
        let (_, h) = edit.size(of);
        let result = format!("{:.1} s \u{b7} {h}p \u{b7} about {}", edit.length(), size(edit.bytes(of)));
        page.text(Rect { w: said.w - 76, ..said }, &result, N::dim(), 12.0, HAlign::Left);
        page.button(Rect::new(said.right() - 70, said.y, 70, said.h), if p.sharing { "Done" } else { "Change" }, Act::Share, p.sharing);
    } else {
        page.text(said, &p.note, N::fg(), 12.0, HAlign::Left);
    }
    let copy = Rect { w: main.w - 96, ..main };
    let fill = if page.over(Act::Copy) { N::fg() } else { N::accent() };
    page.panel(copy, fill, 14.0);
    page.text(copy, "Copy", N::on_accent(), 15.0, HAlign::Center);
    page.hit(copy, copy, Act::Copy);
    page.button(Rect::new(copy.right() + 8, main.y, 88, main.h), "Save file", Act::Make, false);
}

fn speeds(l: &mut Lines, now: f64) {
    let all = choices(SPEEDS.iter().map(|s| format!("{s}\u{d7}")), Act::Speed);
    l.choices(&all, SPEEDS.iter().position(|s| *s == now));
}

fn whole(l: &mut Lines, edit: &Edit, of: &Source) {
    let parts = edit.parts().len();
    l.head(if of.is_sound() { "The whole recording" } else { "The whole video" }, &if parts > 1 { format!("{:.1} s in {parts} parts", edit.length()) } else { format!("{:.1} s", edit.length()) });
    speeds(l, edit.speed);
    l.stepper("Fade in", &tenths(edit.opens), Act::Opens);
    l.stepper("Fade out", &tenths(edit.closes), Act::Closes);
    // (Nothing would be left of one track alone.)
    if of.tracks.len() > usize::from(of.is_sound()) {
        let quick = choices(mixer::quick(of).iter().map(|q| q.to_string()), Act::Quick);
        let at = l.labelled("Sound", 176);
        l.page.choices(at, &quick, Some(mixer::chosen(edit)).filter(|k| *k < 2));
    }
    if !edit.shots.is_empty() && !of.tracks.is_empty() {
        l.switch(if of.is_sound() { "All equally loud" } else { "Clips equally loud" }, edit.even, Act::Even);
    }
    let crop = ("Crop and shape", Act::Crop, false);
    match (of.is_sound(), edit.sounds()) {
        (false, true) => l.buttons(&[crop, BOARD]),
        (false, false) => l.buttons(&[crop]),
        (true, true) => l.buttons(&[BOARD]),
        (true, false) => {}
    }
    l.hint(if of.is_sound() { "Click a part, or drag over the wave," } else { "Click a part, or drag over the video," });
    l.hint("to change just that. B splits it.");
    l.hint("A track's sound is changed the same way.");
    l.hint("Press ? for all the keys.");
}

fn part(l: &mut Lines, edit: &Edit, of: &Source, (a, b): (f64, f64)) {
    let several = edit.shots.windows(2).any(|s| s[0].path != s[1].path);
    let name = edit.shot((a + b) / 2.0).filter(|_| several).map_or(if of.is_sound() { "A part of it" } else { "A part of the video" }.into(), |s| title(&s.0.path).0);
    l.head(&name, &format!("{:.2} s", b - a));
    l.buttons(&[("Cut out", Act::CutOut, true), ("Keep only this", Act::KeepOnly, false)]);
    speeds(l, edit.speed_at((a + b) / 2.0));
    if !of.tracks.is_empty() {
        l.buttons(&[(if mixer::hushed(edit, a, b) { "Hear it again" } else { "Mute" }, Act::Hush, false), ("Repeat it", Act::Twice, false)]);
    } else {
        l.buttons(&[("Repeat it", Act::Twice, false)]);
    }
    if edit.sounds() {
        l.buttons(&[BOARD]);
    }
    let there = [("Earlier", Act::Swap(false), false), ("Later", Act::Swap(true), false)];
    let there: Vec<_> = there.into_iter().filter(|t| edit.beside((a, b), t.1 == Act::Swap(true)).is_some()).collect();
    if !there.is_empty() {
        l.buttons(&there);
        l.hint("Click another with Ctrl held to pick both,");
        l.hint("or with Shift for all between them.");
    }
}

fn several(l: &mut Lines, edit: &Edit, of: &Source, spans: &[(f64, f64)]) {
    let long: f64 = spans.iter().map(|(a, b)| b - a).sum();
    l.head(&format!("{} parts", spans.len()), &format!("{long:.1} s together"));
    l.buttons(&[("Cut out", Act::CutOut, true), ("Keep only these", Act::KeepOnly, false)]);
    let speed = |s: &(f64, f64)| edit.speed_at((s.0 + s.1) / 2.0);
    speeds(l, spans.first().map(speed).filter(|v| spans.iter().all(|s| speed(s) == *v)).unwrap_or(0.0));
    let cuts: Vec<edit::Cut> = edit.meetings(spans).into_iter().map(|k| edit.cuts[k]).collect();
    if let Some(first) = cuts.first() {
        let one = cuts.iter().all(|c| (c.way, c.takes) == (first.way, first.takes));
        ways(l, "How long", one.then_some(*first), of);
    }
    let silent = spans.iter().all(|(a, b)| mixer::hushed(edit, *a, *b));
    let hush = (if silent { "Hear them again" } else { "Mute" }, Act::Hush, false);
    match (of.tracks.is_empty(), edit.sounds()) {
        (true, false) => {}
        (true, true) => l.buttons(&[BOARD]),
        (false, false) => l.buttons(&[hush]),
        (false, true) => l.buttons(&[hush, BOARD]),
    }
    let there = [("Earlier", Act::Swap(false), false), ("Later", Act::Swap(true), false)];
    let there: Vec<_> = there.into_iter().filter(|t| edit.step(spans, t.1 == Act::Swap(true)).is_some()).collect();
    if !there.is_empty() {
        l.buttons(&there);
    }
    l.hint("A fade is for both ends of each.");
    l.hint("Pull one by its name to move them all.");
}

/// How parts give way to each other, and for how long; `None` if not all do
/// it alike.
fn ways(l: &mut Lines, label: &str, cut: Option<edit::Cut>, of: &Source) {
    // What is heard fades in any but the first.
    let count = if of.is_sound() { 2 } else { join::WAYS.len() };
    l.choices(&choices(join::WAYS.iter().take(count).map(|w| w.1.to_string()), Act::Way), cut.and_then(|c| join::WAYS.iter().position(|w| w.0 == c.way)));
    let takes = match cut {
        None => "\u{2013}".into(),
        Some(c) if c.way == join::Way::Cut => "off".into(),
        Some(c) => tenths(c.takes),
    };
    l.stepper(label, &takes, Act::Takes);
}

fn cut(l: &mut Lines, edit: &Edit, of: &Source, k: usize) {
    let Some(cut) = edit.cuts.get(k) else { return };
    let split = cut.is_split();
    l.head(if split { "Where two parts meet" } else if of.is_sound() { "Cut out of it" } else { "Cut out of the video" }, &if split { "Nothing is missing between them".into() } else { format!("{:.2} s", cut.to - cut.from) });
    ways(l, "How long", Some(*cut), of);
    let seam = edit.seams().iter().any(|s| (s - cut.from).abs() < 0.01);
    if !(split && seam) {
        l.buttons(&[(if split { "Join them again" } else { "Put it back" }, Act::PutBack(k as u8), false)]);
    }
    l.hint("Pull the knob to fade over longer,");
    l.hint(if split { "or the line to cut some away." } else { "or an edge to cut out more or less." });
}

fn frame(l: &mut Lines, edit: &Edit) {
    let on = edit.frame.shape as usize;
    l.head("Crop and shape", "Of all of the video");
    l.choices(&choices(SHAPES.iter().map(|s| if s.1.is_none() { "As it is".into() } else { s.0.to_string() }), Act::Shape), Some(on));
    if on != 0 {
        l.switch("All of it, blurred around", edit.frame.whole, Act::Whole);
    }
    l.stepper("Closer", &times(edit.frame.by), Act::FrameBy);
    l.buttons(&[("Done", Act::Crop, true)]);
    l.hint("Drag the frame in the picture,");
    l.hint("or a corner of it to go closer.");
}

fn zoom(l: &mut Lines, edit: &Edit, k: usize) {
    let Some(zoom) = edit.zooms.get(k) else { return };
    l.head("Closer for a moment", &format!("{:.1} s", zoom.to - zoom.from));
    l.stepper("Closer", &times(zoom.by), Act::FrameBy);
    l.stepper("Takes to get there", &tenths(zoom.ease), Act::Ease);
    l.buttons(&[("Remove", Act::BlockGone, false)]);
    l.hint("Drag the frame to where to look,");
    l.hint("or a corner of it to go closer.");
}

fn song(l: &mut Lines, p: &Panel, edit: &Edit, k: usize) {
    let Some(song) = edit.songs.get(k) else { return };
    let skip = song.skip.round() as u64;
    l.head(&song.name(), &format!("Music, {:.1} s", song.to - song.from));
    l.stepper("Volume", &format!("{}%", song.volume), Act::SongLevel);
    l.stepper("Starts at", &format!("{}:{:02}", skip / 60, skip % 60), Act::SongSkip);
    l.stepper("Fades in and out", &tenths(song.fade), Act::SongFade);
    if p.found_in(song).is_some_and(|b| !b.is_empty()) {
        let at = l.labelled("Snap to its beats", 160);
        l.page.choices(at, &choices(BEATS.iter().map(|b| b.to_string()), Act::SongBeats), Some(song.beats as usize));
    }
    l.buttons(&[("Remove", Act::BlockGone, false), BOARD]);
    l.hint("Drag it over another song and");
    l.hint("one fades into the other.");
}

/// Of one track, a part.
fn sound(l: &mut Lines, p: &Panel, edit: &Edit, of: &Source, q: Picked) {
    let part = q.part(edit, p.fade);
    let name = of.tracks.get(q.track).map_or("", |n| n);
    l.head(name, &format!("{:.1} s of its sound", q.to - q.from));
    let mute = (if part.percent == 0 { "Hear it again" } else { "Mute" }, Act::Mute, false);
    match edit.voices.len() {
        0 | 1 => l.buttons(&[mute]),
        _ => l.buttons(&[mute, ("Only this", Act::Alone, q.alone(edit))]),
    }
    l.stepper("Volume", &format!("{}%", part.percent), Act::PartLevel);
    l.stepper("Gets there in", &tenths(part.fade), Act::PartFade);
    l.buttons(&[("Fade in", Act::FadeIn, false), ("Fade out", Act::FadeOut, false)]);
    l.buttons(&[BOARD]);
}

fn track(l: &mut Lines, edit: &Edit, of: &Source, k: usize) {
    let (Some(voice), Some(name)) = (edit.voices.get(k), of.tracks.get(k)) else { return };
    l.head(name, if of.is_sound() { "In all of the recording" } else { "Its sound in all of the video" });
    l.switch("Heard", voice.on, Act::Voice(k as u8));
    l.stepper("Volume", &format!("{}%", voice.volume), |up| Act::Louder(k as u8, up));
    l.buttons(&[BOARD]);
    l.hint("Drag over its lane to mute, raise");
    l.hint("or fade just that part.");
}

/// What `text` is written like.
fn written(l: &mut Lines, p: &Panel, text: &Text) {
    use crate::services::xlip::title::{COLOURS, LOOKS};
    l.head("Text", &format!("{:.1} s", text.to - text.from));
    let at = l.next(32);
    titling::field(l.page, p, text, at);
    l.stepper("Size", &text.size.to_string(), Act::TextSize);
    l.choices(&choices(LOOKS.iter().map(|k| k.to_string()), Act::TextLook), Some(text.look as usize));
    let at = l.labelled("Colour", COLOURS.len() as u32 * 26);
    titling::colours(l.page, at, text.colour);
    l.stepper("Fades in and out", &tenths(text.fade), Act::TextFade);
    l.buttons(&[("Remove", Act::BlockGone, false)]);
}
