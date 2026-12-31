//! Words drawn into pixels, for pictures that carry some. Each letter most names are made of is
//! drawn once, and set beside the next as a terminal does; a name with others is drawn as a
//! whole, in a font that has them.

use std::collections::HashMap;
use std::ops::Range;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};

use qxtui::core::Cancel;
use qxtui::render::width;

use crate::preview::media::quoted;
use crate::preview::tool::{self, Limits};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Plain,
    Bold,
}

/// How much some words cover of each pixel, row by row.
#[derive(Clone, Debug)]
pub struct Words {
    pub w: usize,
    pub h: usize,
    /// The row under the letters' feet.
    pub base: usize,
    pub cover: Vec<u8>,
}

/// The letters of one size and weight, drawn beside each other.
struct Sheet {
    words: Words,
    /// The middle of the first one, and how far apart the middles are: two columns.
    first: f32,
    step: f32,
}

type Sheets = HashMap<(Weight, u32), Arc<Sheet>>;

/// Clones share the letters.
#[derive(Clone, Default)]
pub struct Letters(Arc<Mutex<Sheets>>);

/// What the sheet holds: what Western names are made of.
fn drawn() -> impl Iterator<Item = char> {
    ('!'..='~').chain('\u{a1}'..='\u{ac}').chain('\u{ae}'..='\u{ff}').chain(['\u{2026}'])
}

impl Letters {
    /// Has the letters of this size drawn, so that the first words don't wait for them.
    pub fn draw(&self, weight: Weight, pixels: u32) {
        _ = self.sheet(weight, pixels, &Cancel::default());
    }

    /// `line` in letters `pixels` high. For a job: some start two programs. `None` where they
    /// aren't there or can't draw it.
    pub fn say(&self, line: &str, weight: Weight, pixels: u32, cancel: &Cancel) -> Option<Words> {
        let place = |c: char| drawn().position(|one| one == c);
        // `None` inside: a gap
        let places: Option<Vec<Option<usize>>> = line
            .chars()
            .map(|c| if c == ' ' || c.is_control() { Some(None) } else { place(c).map(Some) })
            .collect();
        match places {
            Some(places) => Some(self.sheet(weight, pixels, cancel)?.set(&places)),
            None => whole(line, weight, pixels, cancel),
        }
    }

    /// A second one who wants it waits here for the first to have made it.
    fn sheet(&self, weight: Weight, pixels: u32, cancel: &Cancel) -> Option<Arc<Sheet>> {
        let mut sheets = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sheet) = sheets.get(&(weight, pixels)) {
            return Some(Arc::clone(sheet));
        }
        let sheet = Arc::new(Sheet::made(weight, pixels, cancel)?);
        sheets.insert((weight, pixels), Arc::clone(&sheet));
        Some(sheet)
    }
}

/// A letter as wide in its column as any font's, with no curve at its feet: what stands before
/// and after a line tells from it where that begins and what it stands on.
const POST: char = 'H';

impl Sheet {
    fn made(weight: Weight, pixels: u32, cancel: &Cancel) -> Option<Self> {
        // with a gap after each: some fonts draw two that stand together as one
        let mut line = String::new();
        for c in drawn() {
            line.extend([c, ' ']);
        }
        let (words, post) = Words::drawn(&format!("{line}{POST}"), &[], weight, pixels, cancel)?;
        // the post at the end, by its first column
        let back = words.ink(0..words.w).rev().skip_while(|&(_, inked)| !inked);
        let end = back.take_while(|&(_, inked)| inked).last()?.0;
        let count = drawn().count() as f32 + 1.0;
        let step = (end as f32 - post.start as f32) / count;
        let first = (post.start + post.end) as f32 / 2.0 + step;
        (step >= 2.0).then_some(Self { words, first, step })
    }

    fn set(&self, places: &[Option<usize>]) -> Words {
        let Words { h, base, .. } = self.words;
        let w = (places.len() as f32 * self.step / 2.0).ceil() as usize;
        let mut out = Words { w, h, base, cover: vec![0; w * h] };
        let wide = self.step.round() as i32;
        for (column, place) in places.iter().enumerate() {
            let Some(place) = *place else { continue };
            let from = (self.first + (place as f32 - 0.5) * self.step).round() as i32;
            let to = ((column as f32 / 2.0 - 0.25) * self.step).round() as i32;
            for x in 0..wide {
                let (Ok(from), Ok(to)) = (usize::try_from(from + x), usize::try_from(to + x))
                else {
                    continue;
                };
                if from >= self.words.w || to >= w {
                    continue;
                }
                for y in 0..h {
                    let under = &mut out.cover[y * w + to];
                    *under = (*under).max(self.words.cover[y * self.words.w + from]);
                }
            }
        }
        out
    }
}

/// A line drawn in one piece, cut to its ink.
fn whole(line: &str, weight: Weight, pixels: u32, cancel: &Cancel) -> Option<Words> {
    let mut others: Vec<char> = line.chars().filter(|c| !c.is_ascii()).collect();
    others.sort_unstable();
    others.dedup();
    let (words, post) = Words::drawn(line, &others, weight, pixels, cancel)?;
    let mut ink = words.ink(post.end..words.w).filter(|&(_, inked)| inked);
    let (first, last) = (ink.next()?.0, ink.next_back()?.0);
    let w = last + 1 - first;
    let rows = words.cover.chunks_exact(words.w).flat_map(|row| &row[first..=last]);
    Some(Words { w, cover: rows.copied().collect(), ..words })
}

impl Words {
    /// [`POST`], a gap and `line` in the user's own font for text, or one that has the `others`.
    /// Answers the columns the post takes, too.
    fn drawn(
        line: &str,
        others: &[char],
        weight: Weight,
        pixels: u32,
        cancel: &Cancel,
    ) -> Option<(Self, Range<usize>)> {
        let font = font(others, weight, cancel)?;
        // a letter is a good half as wide as it is high, and the post takes two
        let columns = width::of_text(line).max(0) as usize + 6;
        let (w, h) = (columns * pixels as usize * 3 / 4, pixels as usize * 2);
        let ground = format!("color=c=white@0:s={w}x{h},format=rgba");
        let filter = format!(
            "drawtext=fontfile={}:expansion=none:text={}:fontsize={pixels}:fontcolor=white:\
             x={}:y={}",
            quoted(&font),
            quoted(&format!("{POST} {line}")),
            pixels / 2,
            pixels / 3,
        );
        let arguments = |command: &mut Command| {
            command.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", &ground]);
            command.args(["-vf", &filter, "-frames:v", "1"]);
            command.args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
        };
        let limits = Limits { bytes: w * h * 4, ..Limits::default() };
        let rgba = tool::output("ffmpeg", arguments, limits, cancel).ok()?;
        if rgba.len() != w * h * 4 {
            return None;
        }
        let cover = rgba.as_chunks::<4>().0.iter().map(|pixel| pixel[3]).collect();
        let mut words = Self { w, h, base: 0, cover };
        let start = words.ink(0..w).find(|&(_, inked)| inked)?.0;
        let end = words.ink(start..w).find(|&(_, inked)| !inked)?.0;
        let stands = |y: &usize| words.cover[y * w + start..y * w + end].iter().any(|&c| c > 127);
        words.base = (0..h).rev().find(stands)? + 1;
        Some((words, start..end))
    }

    /// Which of these columns have ink.
    fn ink(&self, columns: Range<usize>) -> impl DoubleEndedIterator<Item = (usize, bool)> {
        let inked = |x: usize| self.cover.iter().skip(x).step_by(self.w).any(|&cover| cover > 24);
        columns.map(move |x| (x, inked(x)))
    }
}

/// The file of the font the user reads text in, or of one like it that has the `others`.
fn font(others: &[char], weight: Weight, cancel: &Cancel) -> Option<String> {
    let mut pattern = String::from("monospace");
    if weight == Weight::Bold {
        pattern += ":bold";
    }
    if !others.is_empty() {
        let codes = others.iter().map(|&c| format!("{:x}", u32::from(c)));
        pattern = format!("{pattern}:charset={}", codes.collect::<Vec<_>>().join(" "));
    }
    let arguments = |command: &mut Command| {
        command.args(["-f", "%{file}", &pattern]);
    };
    let found = tool::output("fc-match", arguments, Limits::default(), cancel).ok()?;
    String::from_utf8(found).ok().filter(|file| !file.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_set_in_columns_and_others_are_drawn_whole() {
        let letters = Letters::default();
        let say = |line: &str| letters.say(line, Weight::Plain, 16, &Cancel::default()).unwrap();
        let [short, long, gap] = ["not", "notes", "n tes"].map(say);
        // five columns to three, to within the rounding
        assert!((short.w * 5).abs_diff(long.w * 3) <= 5, "{} and {}", short.w, long.w);
        assert_eq!((gap.w, gap.h, gap.base), (long.w, long.h, long.base));
        // the same letters, but for the one left out
        let column = |words: &Words, at: usize| {
            let (from, to) = (at * words.w / 5, (at + 1) * words.w / 5);
            words.ink(from + 1..to - 1).any(|(_, inked)| inked)
        };
        assert_eq!([0, 1, 2, 3, 4].map(|at| column(&long, at)), [true; 5]);
        assert_eq!([0, 1, 2, 3, 4].map(|at| column(&gap, at)), [true, false, true, true, true]);

        // not on the sheet: its ink from edge to edge, and nothing of the post before it
        let other = say("Ωμέγα");
        assert!(other.ink(0..1).all(|(_, inked)| inked));
        assert!(other.ink(other.w - 1..other.w).all(|(_, inked)| inked));
        assert!(other.w < long.w * 5 / 4, "{} beside {}", other.w, long.w);
    }
}
