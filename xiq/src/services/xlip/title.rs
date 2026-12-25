//! Text on the picture. It is drawn here, once, for the player and for the
//! copy: ffmpeg is only given the picture of it, so that both look the same.

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::{Mutex, OnceLock};

use super::edit::{Edit, Source};
use crate::config::{Rgba, SANS_FONTS, TITLE_FONTS};
use crate::ui::render::fb::{premul, Buf, Rect};
use crate::ui::render::font::Painter;

/// How high it can be, in percent of the picture's shorter side.
pub const SIZES: [u32; 12] = [3, 4, 5, 6, 7, 8, 10, 12, 15, 18, 22, 28];
/// What it stands on.
pub const LOOKS: [&str; 4] = ["Shadow", "Outline", "Plate", "Label"];
pub const COLOURS: [[u8; 3]; 7] = [[255, 255, 255], [255, 214, 64], [255, 122, 60], [255, 76, 92], [232, 110, 255], [84, 170, 255], [92, 226, 126]];
/// How long it can take to come and to go, in tenths of a second.
pub const FADES: [u32; 6] = [0, 2, 3, 5, 10, 20];
/// Longer is no title.
pub const LONGEST: usize = 240;
/// Of the picture's width; longer lines go on in the next.
const WIDEST: f64 = 0.92;

#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    /// In seconds of the clip.
    pub from: f64,
    pub to: f64,
    pub text: String,
    /// Its middle, in shares of the picture that is made.
    pub x: f64,
    pub y: f64,
    /// In percent, as `SIZES` are.
    pub size: u32,
    /// Of `LOOKS` and `COLOURS`.
    pub look: u8,
    pub colour: u8,
    /// In tenths of a second.
    pub fade: u32,
}

impl Default for Text {
    fn default() -> Self {
        Text { from: 0.0, to: 0.0, text: "Text".into(), x: 0.5, y: 0.8, size: 8, look: 0, colour: 0, fade: 2 }
    }
}

/// All but when and where: what looks the same is drawn once.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Looks {
    text: String,
    size: u32,
    look: u8,
    colour: u8,
    /// The picture it is on.
    on: (u32, u32),
}

/// A picture of it, premultiplied.
#[derive(Debug, PartialEq)]
pub struct Drawn {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u32>,
}

impl Text {
    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    pub fn looks(&self, on: (u32, u32)) -> Looks {
        Looks { text: self.text.trim_end().into(), size: self.size, look: self.look, colour: self.colour, on }
    }

    /// The seconds it comes in, and goes in: both fit in it.
    fn slope(&self) -> f64 {
        (self.fade as f64 / 10.0).min((self.to - self.from) / 2.0)
    }

    /// How much of it is seen at `t`, 0 to 1.
    pub fn there(&self, t: f64) -> f64 {
        if !(self.from..self.to).contains(&t) {
            return 0.0;
        }
        let slope = self.slope();
        if slope <= 0.0 { 1.0 } else { ((t - self.from).min(self.to - t) / slope).clamp(0.0, 1.0) }
    }

    /// Where the left top of its picture is on one so large.
    pub fn place(&self, drawn: &Drawn, on: (u32, u32)) -> (i32, i32) {
        let side = |share: f64, all: u32, own: u32| (share * all as f64 - own as f64 / 2.0).round() as i32;
        (side(self.x, on.0, drawn.w), side(self.y, on.1, drawn.h))
    }
}

/// The one that draws them, for whoever asks.
fn with_painter<T>(draw: impl FnOnce(&Painter) -> T) -> Option<T> {
    static PAINTER: OnceLock<Option<Mutex<Painter>>> = OnceLock::new();
    let open = || TITLE_FONTS.iter().chain(&SANS_FONTS).find_map(|f| Painter::new(f).ok()).map(Mutex::new);
    let painter = PAINTER.get_or_init(open).as_ref()?.lock().ok()?;
    let done = draw(&painter);
    // Letters that large are not kept: the picture of them is.
    painter.forget();
    Some(done)
}

/// `text` in lines no wider than `most`, broken between words where it can be.
fn lines(text: &str, most: u32, wide: impl Fn(&str) -> u32) -> Vec<String> {
    let mut lines = Vec::new();
    for given in text.lines() {
        let mut line = String::new();
        for word in given.split_inclusive(' ') {
            if !line.is_empty() && wide(&format!("{line}{}", word.trim_end())) > most {
                lines.push(std::mem::take(&mut line));
            }
            for letter in word.chars() {
                // One word may be wider than all there is.
                line.push(letter);
                if line.chars().count() > 1 && wide(line.trim_end()) > most {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(letter);
                }
            }
        }
        lines.push(line);
    }
    lines.iter().map(|l| l.trim_end().to_string()).collect()
}

/// `mask` spread by `r` in all directions.
fn spread(mask: &[u8], (w, h): (usize, usize), r: f32) -> Vec<u8> {
    let mut wide = mask.to_vec();
    let steps = 24;
    let ring = |r: f32| (0..steps).map(move |k| (k as f32 / steps as f32 * std::f32::consts::TAU).sin_cos()).map(move |(s, c)| ((c * r).round() as isize, (s * r).round() as isize));
    for (dx, dy) in ring(r).chain(ring(r * 0.55)) {
        for y in 0..h {
            let Some(from) = y.checked_add_signed(dy).filter(|y| *y < h) else { continue };
            let (a, b) = (dx.max(0) as usize, (w as isize + dx.min(0)).max(0) as usize);
            if a >= b {
                continue;
            }
            let (to, of) = (&mut wide[y * w..][..w], &mask[from * w..][..w]);
            let shifted = &of[(a as isize - dx) as usize..];
            for (to, of) in to[a..b].iter_mut().zip(shifted) {
                *to = (*to).max(*of);
            }
        }
    }
    wide
}

/// `mask` blurred over about `r`.
fn blurred(mask: &[u8], (w, h): (usize, usize), r: usize) -> Vec<u8> {
    let mut now = mask.to_vec();
    let along = |now: &[u8], count: usize, each: usize, next: usize, step: usize| {
        let mut to = vec![0u8; now.len()];
        for n in 0..count {
            let at = |k: usize| now[n * next + k * step] as u32;
            let mut sum: u32 = (0..r.min(each)).map(at).sum();
            for k in 0..each {
                sum += if k + r < each { at(k + r) } else { 0 };
                to[n * next + k * step] = (sum / (2 * r as u32 + 1)) as u8;
                sum -= if k >= r { at(k - r) } else { 0 };
            }
        }
        to
    };
    for _ in 0..2 {
        now = along(&now, h, w, w, 1);
        now = along(&now, w, h, 1, w);
    }
    now
}

/// Draws it; `None` where there is no font, or nothing to be drawn.
pub fn draw(looks: &Looks) -> Option<Drawn> {
    if looks.text.trim().is_empty() {
        return None;
    }
    let side = looks.on.0.min(looks.on.1) as f32;
    let size = (looks.size as f32 / 100.0 * side).max(6.0);
    let most = (looks.on.0 as f64 * WIDEST) as u32;
    let [r, g, b] = COLOURS[looks.colour as usize % COLOURS.len()];
    let colour: Rgba = [r, g, b, 255];
    let label = looks.look == 3;
    // Dark on a light label, light on a dark one.
    let light = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32 > 130.0;
    let ink: Rgba = match (label, light) {
        (false, _) => colour,
        (true, true) => [16, 16, 20, 255],
        (true, false) => [255, 255, 255, 255],
    };
    with_painter(|painter| {
        let text = |c: &char| *c == '\n' || painter.has(*c);
        let clean: String = looks.text.chars().filter(text).collect();
        let lines = lines(&clean, most, |s| painter.measure(s, size, 0.0));
        let widths: Vec<u32> = lines.iter().map(|l| painter.measure(l, size, 0.0)).collect();
        let (ascent, high) = painter.metrics(size);
        let pad = (size * 0.42).ceil() as u32;
        let (w, h) = (widths.iter().max()? + 2 * pad, high * lines.len() as u32 + 2 * pad);
        let mut px = vec![0u32; (w * h) as usize];
        let write = |px: &mut [u32], ink: Rgba| {
            for (k, (line, wide)) in lines.iter().zip(&widths).enumerate() {
                let baseline = (pad + k as u32 * high) as i32 + ascent;
                painter.text(&mut Buf::new(px, w, h, w), ((w - wide) / 2) as i32, baseline, line, ink, size, 0.0, None);
            }
        };
        let whole = (w as usize, h as usize);
        if looks.look >= 2 {
            // As wide as the letters look, not as their line is.
            let (dx, dy) = ((size * 0.08) as u32, (size * 0.3) as u32);
            let plate = Rect::new(dx, dy, w - 2 * dx, h - 2 * dy);
            let fill = if label { colour } else { [0, 0, 0, 165] };
            Buf::new(&mut px, w, h, w).blend_round_rect(plate, size * 0.28, premul(fill));
        } else {
            write(&mut px, [255, 255, 255, 255]);
            let mask: Vec<u8> = px.iter().map(|p| (p >> 24) as u8).collect();
            let (under, down, dark) = match looks.look {
                1 => (spread(&mask, whole, (size * 0.075).max(1.0)), 0, 255.0),
                _ => (blurred(&spread(&mask, whole, (size * 0.02).max(0.6)), whole, (size * 0.06).ceil() as usize), (size * 0.035).round() as usize, 215.0),
            };
            for (k, p) in px.iter_mut().enumerate() {
                let there = k.checked_sub(down * whole.0).map_or(0, |k| under[k]);
                *p = ((there as f32 / 255.0 * dark) as u32) << 24;
            }
        }
        write(&mut px, ink);
        Some(Drawn { w, h, px })
    })?
}

/// Puts `drawn` on a picture `(w, h)` large with its left top at `(x, y)`, so
/// much of it as is `there`.
pub fn put(picture: &mut [u32], (w, h): (u32, u32), drawn: &Drawn, (x, y): (i32, i32), there: f64) {
    let cov = (there * 255.0).round() as u8;
    let mut buf = Buf::new(picture, w, h, w);
    for row in (0.max(-y) as u32)..drawn.h.min((h as i32 - y).max(0) as u32) {
        for column in (0.max(-x) as u32)..drawn.w.min((w as i32 - x).max(0) as u32) {
            let px = drawn.px[(row * drawn.w + column) as usize];
            if px >> 24 != 0 {
                buf.blend_cov((x + column as i32) as u32, (y + row as i32) as u32, px, cov);
            }
        }
    }
}

/// One as ffmpeg gets it: a file that is only in memory, gone with this.
pub struct Title {
    text: Text,
    file: File,
    w: u32,
    h: u32,
    x: i32,
    y: i32,
}

impl Title {
    fn new(text: &Text, on: (u32, u32)) -> Option<Self> {
        let drawn = draw(&text.looks(on))?;
        // SAFETY: a name for it, and no other memory of ours.
        let fd = unsafe { libc::memfd_create(c"xlip-title".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        // SAFETY: a descriptor the kernel just gave us.
        let mut file = unsafe { File::from_raw_fd(fd) };
        let bytes: Vec<u8> = drawn.px.iter().flat_map(|p| apart(*p)).collect();
        file.write_all(&bytes).ok()?;
        let (x, y) = text.place(&drawn, on);
        Some(Title { text: text.clone(), file, w: drawn.w, h: drawn.h, x, y })
    }

    pub fn arguments(&self) -> Vec<String> {
        let size = format!("{}x{}", self.w, self.h);
        let path = format!("/proc/{}/fd/{}", std::process::id(), self.file.as_raw_fd());
        ["-f", "rawvideo", "-pix_fmt", "rgba", "-video_size", &size, "-i", &path].map(String::from).into()
    }

    /// The input `k`, which this is, over what a graph has made so far of the
    /// clip from `from` to `to`; `name` is for what is in between.
    pub fn over(&self, k: usize, (from, to): (f64, f64), name: &str) -> String {
        let Text { from: a, to: b, .. } = self.text;
        if a >= to || b <= from {
            return String::new();
        }
        let (lasts, slope) = (b - a, self.text.slope());
        let fade = if slope > 0.0 { format!(",fade=t=in:st=0:d={slope:.3}:alpha=1,fade=t=out:st={:.3}:d={slope:.3}:alpha=1", lasts - slope) } else { String::new() };
        // Its own time from where it begins; then the part's. (A still has a
        // clock of 25 a second, on which a fade goes in steps.)
        format!(
            "[{name}u];[{k}:v]loop=-1:1:0,settb=AVTB,setpts=N/60/TB,trim=end={lasts:.3}{fade},trim=start={:.3},setpts=PTS+({:.3})/TB[{name}t];[{name}u][{name}t]overlay={}:{}:eof_action=pass",
            (from - a).max(0.0),
            a - from,
            self.x,
            self.y
        )
    }
}

/// A premultiplied pixel as red, green, blue and how much of it there is.
fn apart(px: u32) -> [u8; 4] {
    let [a, r, g, b] = px.to_be_bytes();
    let whole = |c: u8| (c as u32 * 255 / (a as u32).max(1)).min(255) as u8;
    [whole(r), whole(g), whole(b), a]
}

impl Edit {
    /// The texts of a copy as ffmpeg gets them.
    pub fn titles(&self, of: &Source) -> Vec<Title> {
        self.texts.iter().filter_map(|t| Title::new(t, self.size(of))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_between_words_and_a_long_word_where_it_must() {
        let wide = |s: &str| s.chars().count() as u32;
        assert_eq!(lines("one two three", 7, wide), ["one two", "three"]);
        assert_eq!(lines("one\n\ntwo ", 7, wide), ["one", "", "two"]);
        assert_eq!(lines("incomprehensible it", 6, wide), ["incomp", "rehens", "ible", "it"]);
        assert_eq!(lines("", 6, wide), [""; 0]);
    }

    #[test]
    fn it_comes_and_goes_and_is_there_in_between() {
        let text = Text { from: 2.0, to: 4.0, fade: 5, ..Default::default() };
        assert_eq!([1.9, 2.0, 2.25, 3.0, 3.75, 4.0].map(|t| text.there(t)), [0.0, 0.0, 0.5, 1.0, 0.5, 0.0]);
        // As fast as it has to where there is little time.
        let short = Text { to: 2.4, ..text.clone() };
        assert!((short.there(2.1) - 0.5).abs() < 1e-9 && (short.there(2.2) - 1.0).abs() < 1e-9);
        assert_eq!(Text { fade: 0, ..text }.there(2.0), 1.0);
    }

    #[test]
    fn every_look_is_drawn_and_fits_the_picture() {
        for look in 0..LOOKS.len() as u8 {
            let text = Text { text: "What a shot, that one was".into(), look, colour: 1, size: 12, ..Default::default() };
            let drawn = draw(&text.looks((640, 400))).unwrap();
            assert!(drawn.w <= 640 + 48 && drawn.h < 400 && drawn.px.len() == (drawn.w * drawn.h) as usize);
            // Some of it in its colour, some darker around that, and the
            // corners are not cut off.
            let yellow = drawn.px.iter().filter(|p| **p == 0xFFFF_D640).count();
            let dark = drawn.px.iter().filter(|p| (*p >> 24) > 60 && (*p >> 16 & 0xFF) < 40).count();
            assert!(yellow > 500 && dark > 500, "{look}: {yellow} {dark}");
            assert_eq!((drawn.px[0] >> 24, drawn.px[drawn.px.len() - 1] >> 24), (0, 0), "{look}");
        }
        assert_eq!(draw(&Text { text: " \n".into(), ..Default::default() }.looks((640, 400))), None);
    }

    #[test]
    fn it_is_put_where_it_belongs_and_cut_off_at_the_sides() {
        let drawn = Drawn { w: 4, h: 2, px: vec![0xFFFF_FFFF; 8] };
        let on = (8, 4);
        let text = |x: f64, y: f64| Text { x, y, ..Default::default() }.place(&drawn, on);
        assert_eq!([text(0.5, 0.5), text(0.0, 1.0)], [(2, 1), (-2, 3)]);
        let mut picture = vec![0xFF00_0000u32; 32];
        put(&mut picture, on, &drawn, (-2, 3), 1.0);
        put(&mut picture, on, &drawn, (6, -1), 0.5);
        let lit: Vec<usize> = (0..32).filter(|k| picture[*k] != 0xFF00_0000).collect();
        assert_eq!((lit, picture[24], picture[6]), (vec![6, 7, 24, 25], 0xFFFF_FFFF, 0xFF80_8080));
    }
}
