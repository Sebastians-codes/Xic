//! Text as it is drawn on a picture: the fonts, and how their letters cover pixels.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};

use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont, VariableFont, point};

use crate::pixels::{Rgb, over};
use crate::view::At;

/// Those taken first: clear ones that most machines have.
const FONTS: [(&str, &str); 6] = [
    ("Noto Sans", "/usr/share/fonts/noto/NotoSans-Bold.ttf"),
    ("DejaVu Sans", "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf"),
    ("Liberation Sans", "/usr/share/fonts/liberation/LiberationSans-Bold.ttf"),
    ("Noto Sans", "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"),
    ("DejaVu Sans", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
    ("Liberation Sans", "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"),
];
/// What one asks for where there is none of them.
const ANY: &str = "sans";

/// How a text is written.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Script {
    /// The font by its name, where that is not the usual one.
    pub font: Option<String>,
    pub is_bold: bool,
    pub leans: bool,
    /// Where each of its lines stands between its sides.
    pub stands: Stands,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Stands {
    #[default]
    Left,
    Middle,
    Right,
}

pub const STANDS: [(Stands, &str); 3] =
    [(Stands::Left, "left"), (Stands::Middle, "middle"), (Stands::Right, "right")];

impl Stands {
    /// How much of what is free of a line is before it.
    pub fn before(self) -> f32 {
        self as u8 as f32 / 2.0
    }
}

impl Default for Script {
    /// What is to be read on a picture is bold.
    fn default() -> Self {
        Self { font: None, is_bold: true, leans: false, stands: Stands::Left }
    }
}

/// How far a letter leans, and how much wider its lines get, where a font has none that do so itself.
const LEANS: f32 = 0.2;
const BOLDER: f32 = 0.035;
/// From here on a font is bold, as they are counted.
const BOLD: f32 = 160.0;

/// The fonts of this machine: the usual one, and the others as soon as they are written with.
pub struct Letters {
    usual: Arc<Face>,
    /// What that is called.
    name: &'static str,
    others: Mutex<HashMap<Script, Arc<Face>>>,
}

/// One font as it is written with.
pub struct Face {
    font: Arc<FontVec>,
    /// What this one has no letter for is taken from there.
    more: Option<Arc<Face>>,
    /// What is made of its letters, as it has no such itself.
    is_bolder: bool,
    leans: bool,
    stands: Stands,
}

/// How much of each pixel a text covers, 0 to 1.
struct Cover {
    /// Where its first pixel lies, and how many there are.
    at: [i32; 2],
    w: usize,
    h: usize,
    of: Vec<f32>,
}

/// What a program says, if it is there and has anything to say.
fn asked(name: &str, args: &[&str]) -> Option<String> {
    let asked = Command::new(name).args(args).output().ok()?;
    String::from_utf8(asked.stdout).ok()
}

/// The names of all fonts there are that can be written with, in their order: first those that have
/// the letters from A to Z, as there are many for one other script each.
pub fn families() -> Vec<String> {
    let mut names = of_them(":scalable=true:lang=en");
    let others = of_them(":scalable=true").into_iter().filter(|name| !names.contains(name));
    let others: Vec<String> = others.collect();
    names.extend(others);
    names
}

fn of_them(which: &str) -> Vec<String> {
    let form = "%{fontformat}|%{family[0]}\n";
    let all = asked("fc-list", &[which, "--format", form]).unwrap_or_default();
    let can = |line: &str| {
        let (kind, name) = line.split_once('|')?;
        // one that begins with a dot is a part of something else
        let is_one = matches!(kind, "TrueType" | "CFF") && !name.starts_with('.');
        (is_one && !name.is_empty()).then(|| name.to_owned())
    };
    let mut names: Vec<String> = all.lines().filter_map(can).collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names
}

/// A font that is to be read: its file, which one of it, and how bold it is and whether it leans.
struct Found {
    path: PathBuf,
    nth: u32,
    bold: f32,
    leans: bool,
}

/// The font that is nearest to what is asked for, if it is of that name.
fn found(name: &str, script: &Script) -> Option<Found> {
    // these mean something where one asks
    let name: String = name
        .chars()
        .flat_map(|c| r"\-:,=".contains(c).then_some('\\').into_iter().chain([c]))
        .collect();
    let bold = if script.is_bold { ":bold" } else { ":medium:regular" };
    let asks = format!("{name}{bold}{}", if script.leans { ":italic" } else { "" });
    let form = "%{index}|%{weight}|%{slant}|%{family}|%{file}";
    let says = asked("fc-match", &["-f", form, &asks])?;
    let mut parts = says.trim().splitn(5, '|');
    let (nth, bold, slant) = (parts.next()?, parts.next()?, parts.next()?);
    let (families, path) = (parts.next()?, parts.next()?);
    let plain = name.replace('\\', "");
    let is_it = plain == ANY || families.split(',').any(|of| of.eq_ignore_ascii_case(&plain));
    is_it.then(|| Found {
        path: path.into(),
        // above that it says which of the shapes one has that it can take
        nth: nth.parse::<u32>().unwrap_or(0) & 0xffff,
        // one that can take any says from where to where
        bold: bold.parse().unwrap_or(0.0),
        leans: slant.parse::<f32>().is_ok_and(|slant| slant > 0.0),
    })
}

impl Letters {
    /// A bold font of this machine. None where it has no font that can be read.
    pub fn find() -> Option<Self> {
        let script = Script::default();
        let read = |path: &Path| Face::read(path, 0);
        let first = FONTS.iter().find_map(|(name, path)| Some((*name, read(Path::new(path))?)));
        let (name, usual) = first.or_else(|| Some((ANY, read(&found(ANY, &script)?.path)?)))?;
        Some(Self { usual: Arc::new(Face::plain(usual)), name, others: Mutex::default() })
    }

    /// The font for that. Where there is none of that name it is the usual one.
    pub fn face(&self, script: &Script) -> Arc<Face> {
        if *script == Script::default() {
            return Arc::clone(&self.usual);
        }
        let mut others = self.others.lock().unwrap_or_else(PoisonError::into_inner);
        let made = || Arc::new(Face::of(script, &self.usual, self.name));
        Arc::clone(others.entry(script.clone()).or_insert_with(made))
    }
}

impl Face {
    fn read(path: &Path, nth: u32) -> Option<FontVec> {
        FontVec::try_from_vec_and_index(std::fs::read(path).ok()?, nth).ok()
    }

    fn plain(font: FontVec) -> Self {
        Self::held(Arc::new(font))
    }

    fn held(font: Arc<FontVec>) -> Self {
        Self { font, more: None, is_bolder: false, leans: false, stands: Stands::Left }
    }

    fn of(script: &Script, usual: &Arc<Face>, name: &str) -> Self {
        let read = |name: &str| {
            let found = found(name, script)?;
            Some((Self::read(&found.path, found.nth)?, found))
        };
        let own = read(script.font.as_deref().unwrap_or(name));
        let Some((mut font, found)) = own.or_else(|| read(name)) else {
            let font = Arc::clone(&usual.font);
            return Self { stands: script.stands, leans: script.leans, ..Self::held(font) };
        };
        let axes: Vec<[u8; 4]> = font.variations().iter().map(|axis| axis.tag).collect();
        let has = |tag: &[u8; 4]| axes.contains(tag);
        if has(b"wght") {
            font.set_variation(b"wght", if script.is_bold { 700.0 } else { 400.0 });
        }
        if script.leans && !found.leans && has(b"slnt") {
            font.set_variation(b"slnt", -10.0);
        }
        Self {
            font: Arc::new(font),
            more: Some(Arc::clone(usual)),
            is_bolder: script.is_bold && found.bold < BOLD && !has(b"wght"),
            leans: script.leans && !found.leans && !has(b"slnt"),
            stands: script.stands,
        }
    }

    /// The letter, and the font that has it.
    fn glyph(&self, letter: char) -> (&FontVec, GlyphId) {
        let id = self.font.glyph_id(letter);
        let other = self.more.as_ref().filter(|_| id.0 == 0).map(|more| &*more.font);
        match other.map(|font| (font, font.glyph_id(letter))) {
            Some((font, id)) if id.0 != 0 => (font, id),
            _ => (&self.font, id),
        }
    }

    /// Where each letter of a line begins, and where the last one ends.
    fn steps(&self, line: &str, high: f32) -> Vec<f32> {
        let (mut x, mut before): (f32, Option<(*const FontVec, GlyphId)>) = (0.0, None);
        let mut steps = vec![0.0];
        for letter in line.chars() {
            let (of, id) = self.glyph(letter);
            let font = of.as_scaled(PxScale::from(high));
            let is_same = before.filter(|(was, _)| std::ptr::eq(*was, of));
            x += is_same.map_or(0.0, |(_, before)| font.kern(before, id)) + font.h_advance(id);
            x += if self.is_bolder { high * BOLDER } else { 0.0 };
            before = Some((of, id));
            steps.push(x);
        }
        steps
    }

    /// How far one line is from the next.
    fn row(&self, high: f32) -> f32 {
        let font = self.font.as_scaled(PxScale::from(high));
        font.height() + font.line_gap()
    }

    /// How far a line goes.
    fn long(&self, line: &str, high: f32) -> f32 {
        self.steps(line, high).last().copied().unwrap_or(0.0)
    }

    /// How wide and how high it is.
    pub fn room(&self, says: &str, high: f32) -> At {
        let rows = says.split('\n').count() as f32;
        let wide = says.split('\n').map(|line| self.long(line, high)).fold(0.0, f32::max);
        [wide, rows * self.row(high)]
    }

    /// The line that stands before the `nth` letter of it all, from its head to its foot.
    pub fn caret(&self, says: &str, nth: usize, high: f32) -> [At; 2] {
        let before: String = says.chars().take(nth).collect();
        let row = before.matches('\n').count();
        let line = before.rsplit('\n').next().unwrap_or("");
        let free =
            self.room(says, high)[0] - self.long(says.split('\n').nth(row).unwrap_or(""), high);
        let x = self.long(line, high) + free * self.stands.before();
        let top = row as f32 * self.row(high);
        [[x, top + high * 0.08], [x, top + self.row(high) - high * 0.08]]
    }

    fn cover(&self, says: &str, high: f32, at: At, more: i32) -> Cover {
        let ascent = self.font.as_scaled(PxScale::from(high)).ascent();
        let room = self.room(says, high);
        // letters may reach a little further than their places
        let more = more + (high * 0.3).ceil() as i32;
        let from = at.map(|v| v.floor() as i32 - more);
        let [w, h] = [0, 1].map(|side| room[side].ceil() as usize + 2 * more as usize + 1);
        let mut cover = Cover { at: from, w, h, of: vec![0.0; w * h] };
        for (row, line) in says.split('\n').enumerate() {
            let base = at[1] + row as f32 * self.row(high) + ascent;
            let steps = self.steps(line, high);
            let free = room[0] - steps.last().copied().unwrap_or(0.0);
            let begin = at[0] + free * self.stands.before();
            // once more a little beside it, and its lines are wider
            let again = if self.is_bolder { (high * BOLDER / 0.7).ceil() as i32 } else { 0 };
            for (letter, step) in line.chars().zip(steps) {
                let (font, id) = self.glyph(letter);
                for nth in 0..=again {
                    let by = high * BOLDER * nth as f32 / again.max(1) as f32;
                    let place = point(begin + step + by, base);
                    let Some(outline) = font.outline_glyph(id.with_scale_and_position(high, place))
                    else {
                        continue;
                    };
                    let first = outline.px_bounds().min;
                    let first = [first.x as i32 - from[0], first.y as i32 - from[1]];
                    outline.draw(|x, y, part| {
                        let y = first[1] + y as i32;
                        let up = base - from[1] as f32 - y as f32 - 0.5;
                        let lean = if self.leans { up * LEANS } else { 0.0 };
                        let x = first[0] + x as i32 + lean.floor() as i32;
                        for (x, part) in
                            [(x, 1.0 - lean.rem_euclid(1.0)), (x + 1, lean.rem_euclid(1.0))]
                                .map(|(x, of)| (x, of * part))
                        {
                            if (0..w as i32).contains(&x) && (0..h as i32).contains(&y) {
                                let covered = &mut cover.of[y as usize * w + x as usize];
                                // the same letter once more is no more of it, and another one is
                                *covered = match nth {
                                    0 => (*covered + part).min(1.0),
                                    _ => covered.max(part),
                                };
                            }
                        }
                    });
                }
            }
        }
        cover
    }

    /// Lays a text with its first corner at `at`, its shadow reaching `shadow` around it.
    pub fn lay(
        &self,
        sheet: &mut crate::draw::Sheet<'_>,
        (says, high): (&str, f32),
        at: At,
        (color, shadow): (Rgb, f32),
    ) {
        let reach = shadow.ceil().max(0.0) as i32;
        let cover = self.cover(says, high, at, reach * 2);
        let soft = cover.soft(reach as usize);
        for (nth, (&part, &shade)) in cover.of.iter().zip(&soft).enumerate() {
            if shade <= 0.0 {
                continue;
            }
            let x = cover.at[0] + (nth % cover.w) as i32;
            let y = cover.at[1] + (nth / cover.w) as i32;
            if (0..sheet.w as i32).contains(&x) && (0..sheet.h as i32).contains(&y) {
                let pixel = &mut sheet.of[y as usize * sheet.w + x as usize];
                if part < 1.0 {
                    over(pixel, [0, 0, 0], (shade * 1.5).min(1.0) * 0.5);
                }
                over(pixel, color, part);
            }
        }
    }
}

impl Cover {
    /// The same spread `by` so many pixels to each side.
    fn soft(&self, by: usize) -> Vec<f32> {
        if by == 0 {
            return self.of.clone();
        }
        let long = (2 * by + 1) as f32;
        let mut across = vec![0.0; self.of.len()];
        for (from, to) in self.of.chunks_exact(self.w).zip(across.chunks_exact_mut(self.w)) {
            let mut sum: f32 = from[..by.min(self.w)].iter().sum();
            for (x, to) in to.iter_mut().enumerate() {
                sum += from.get(x + by).copied().unwrap_or(0.0);
                *to = sum / long;
                sum -= x.checked_sub(by).map_or(0.0, |x| from[x]);
            }
        }
        let mut out = vec![0.0; self.of.len()];
        for x in 0..self.w {
            let at = |y: usize| across.get(y * self.w + x).copied().unwrap_or(0.0);
            let mut sum: f32 = (0..by.min(self.h)).map(at).sum();
            for y in 0..self.h {
                sum += at(y + by);
                out[y * self.w + x] = (sum / long).max(0.0);
                sum -= y.checked_sub(by).map_or(0.0, at);
            }
        }
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::draw::Sheet;

    /// A machine without any font has no letters to test.
    #[test]
    fn a_text_has_its_room_and_stays_in_it() {
        let Some(all) = Letters::find() else { return };
        let letters = all.face(&Script::default());
        let [wide, high] = letters.room("Look", 20.0);
        let [both, rows] = letters.room("Look\nhere, you", 20.0);
        assert!(wide > 20.0 && both > wide && (rows - 2.0 * high).abs() < 0.01);
        let [head, foot] = letters.caret("Look\nhere", 5, 20.0);
        assert!(head[0] == 0.0 && head[1] >= high && foot[1] <= rows);
        assert!((letters.caret("Look", 4, 20.0)[0][0] - wide).abs() < 0.01);

        let (w, h) = (80, 40);
        let mut of = vec![u32::MAX; w * h];
        letters.lay(
            &mut Sheet { w, h, of: &mut of },
            ("Look", 20.0),
            [10.0, 5.0],
            ([255, 0, 0], 0.0),
        );
        let inked: Vec<usize> = (0..of.len()).filter(|&at| of[at] != u32::MAX).collect();
        assert!(inked.iter().all(|at| (9..11 + wide as usize).contains(&(at % w))));
        assert!(inked.len() > 60, "{}", inked.len());
        // at the edge of the picture nothing breaks
        letters.lay(&mut Sheet { w, h, of: &mut of }, ("Ä\n", 30.0), [-9.0, 30.0], ([0; 3], 3.0));
    }

    #[test]
    fn a_text_is_written_as_it_is_to_be() {
        let Some(all) = Letters::find() else { return };
        let inked = |script: &Script, says: &str| {
            let (w, h) = (160, 80);
            let mut of = vec![0u32; w * h];
            let sheet = &mut Sheet { w, h, of: &mut of };
            all.face(script).lay(sheet, (says, 30.0), [10.0, 5.0], ([255; 3], 0.0));
            let is_on = |nth: &usize| of[*nth] >> 24 > 127;
            (0..of.len()).filter(is_on).map(|nth| (nth % w, nth / w)).collect::<Vec<_>>()
        };
        let usual = Script::default();
        let thin = Script { is_bold: false, ..usual.clone() };
        assert!(inked(&usual, "Illi").len() > inked(&thin, "Illi").len() + 20);
        // what leans is further to the right the higher it is
        let leans = Script { leans: true, ..usual.clone() };
        let middle = |of: &[(usize, usize)], rows: std::ops::Range<usize>| {
            let of: Vec<f32> =
                of.iter().filter(|at| rows.contains(&at.1)).map(|at| at.0 as f32).collect();
            of.iter().sum::<f32>() / of.len() as f32
        };
        let of = inked(&leans, "l");
        let (top, foot) = (of.iter().map(|at| at.1).min(), of.iter().map(|at| at.1).max());
        let (top, foot) = (top.unwrap(), foot.unwrap());
        assert!(middle(&of, top..top + 4) > middle(&of, foot - 4..foot) + 2.0);
        // the short line stands where the long one ends, and its caret too
        let right = Script { stands: Stands::Right, ..usual.clone() };
        let face = all.face(&right);
        let wide = face.room("wide\ni", 30.0)[0];
        assert!((face.caret("wide\ni", 6, 30.0)[0][0] - wide).abs() < 0.01);
        let foot = |of: &[(usize, usize)]| of.iter().filter(|at| at.1 > 50).map(|at| at.0).min();
        assert!(foot(&inked(&right, "wide\ni")) > foot(&inked(&usual, "wide\ni")).map(|x| x + 20));
        // one that nobody has is the usual one
        let none = Script { font: Some("No such, font-of:all".into()), ..usual.clone() };
        assert_eq!(inked(&none, "Illi"), inked(&usual, "Illi"));
    }

    #[test]
    fn fonts_are_found_by_their_names() {
        let all = families();
        let of: std::collections::HashSet<&String> = all.iter().collect();
        assert!(of.len() == all.len() && all.iter().all(|name| !name.is_empty()), "each once");
        let Some(letters) = Letters::find() else { return };
        // each that is told can be written with
        for name in all.iter().step_by(all.len() / 12 + 1) {
            let script = Script { font: Some(name.clone()), ..Script::default() };
            let found = found(name, &script).unwrap_or_else(|| panic!("{name}"));
            assert!(Face::read(&found.path, found.nth).is_some(), "{name}");
            assert!(letters.face(&script).room("Look", 20.0)[0] > 10.0, "{name}");
        }
    }

    #[test]
    fn a_shadow_spreads_and_loses_nothing() {
        let mut of = vec![0.0; 49];
        of[24] = 1.0;
        let soft = Cover { at: [0, 0], w: 7, h: 7, of }.soft(1);
        assert!((soft.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert!(soft[16] > 0.1 && soft[32] > 0.1 && soft[8] < 1e-4);
    }
}
