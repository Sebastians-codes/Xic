//! Text as it is drawn on a picture: the font, and how its letters cover pixels.

use std::path::{Path, PathBuf};
use std::process::Command;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};

use crate::pixels::{Rgb, over};
use crate::view::At;

/// Those taken first: clear ones that most machines have.
const FONTS: [&str; 6] = [
    "/usr/share/fonts/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
];

pub struct Letters(FontVec);

/// How much of each pixel a text covers, 0 to 1.
struct Cover {
    /// Where its first pixel lies, and how many there are.
    at: [i32; 2],
    w: usize,
    h: usize,
    of: Vec<f32>,
}

impl Letters {
    /// A bold font of this machine. None where it has no font that can be read.
    pub fn find() -> Option<Self> {
        FONTS.iter().find_map(|path| Self::read(Path::new(path))).or_else(|| {
            let asked = Command::new("fc-match").args(["-f", "%{file}", "sans:bold"]).output();
            let path = String::from_utf8(asked.ok()?.stdout).ok()?;
            Self::read(&PathBuf::from(path.trim()))
        })
    }

    fn read(path: &Path) -> Option<Self> {
        FontVec::try_from_vec(std::fs::read(path).ok()?).ok().map(Self)
    }

    /// Where each letter of a line begins, and where the last one ends.
    fn steps(&self, line: &str, high: f32) -> Vec<f32> {
        let font = self.0.as_scaled(PxScale::from(high));
        let (mut x, mut before) = (0.0, None);
        let mut steps = vec![0.0];
        for letter in line.chars() {
            let id = font.glyph_id(letter);
            x += before.map_or(0.0, |before| font.kern(before, id)) + font.h_advance(id);
            before = Some(id);
            steps.push(x);
        }
        steps
    }

    /// How far one line is from the next.
    fn row(&self, high: f32) -> f32 {
        let font = self.0.as_scaled(PxScale::from(high));
        font.height() + font.line_gap()
    }

    /// How wide and how high it is.
    pub fn room(&self, says: &str, high: f32) -> At {
        let wide = |line: &str| self.steps(line, high).last().copied().unwrap_or(0.0);
        let rows = says.split('\n').count() as f32;
        [says.split('\n').map(wide).fold(0.0, f32::max), rows * self.row(high)]
    }

    /// The line that stands before the `nth` letter of it all, from its head to its foot.
    pub fn caret(&self, says: &str, nth: usize, high: f32) -> [At; 2] {
        let before: String = says.chars().take(nth).collect();
        let row = before.matches('\n').count() as f32;
        let line = before.rsplit('\n').next().unwrap_or("");
        let x = self.steps(line, high).last().copied().unwrap_or(0.0);
        let top = row * self.row(high);
        [[x, top + high * 0.08], [x, top + self.row(high) - high * 0.08]]
    }

    fn cover(&self, says: &str, high: f32, at: At, more: i32) -> Cover {
        let font = self.0.as_scaled(PxScale::from(high));
        let room = self.room(says, high);
        // letters may reach a little further than their places
        let more = more + (high * 0.3).ceil() as i32;
        let from = at.map(|v| v.floor() as i32 - more);
        let [w, h] = [0, 1].map(|side| room[side].ceil() as usize + 2 * more as usize + 1);
        let mut cover = Cover { at: from, w, h, of: vec![0.0; w * h] };
        for (row, line) in says.split('\n').enumerate() {
            let base = at[1] + row as f32 * self.row(high) + font.ascent();
            for (letter, step) in line.chars().zip(self.steps(line, high)) {
                let place = point(at[0] + step, base);
                let glyph = font.glyph_id(letter).with_scale_and_position(high, place);
                let Some(outline) = self.0.outline_glyph(glyph) else { continue };
                let first = outline.px_bounds().min;
                let first = [first.x as i32 - from[0], first.y as i32 - from[1]];
                outline.draw(|x, y, part| {
                    let (x, y) = (first[0] + x as i32, first[1] + y as i32);
                    if (0..w as i32).contains(&x) && (0..h as i32).contains(&y) {
                        let covered = &mut cover.of[y as usize * w + x as usize];
                        *covered = (*covered + part).min(1.0);
                    }
                });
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
        let Some(letters) = Letters::find() else { return };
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
    fn a_shadow_spreads_and_loses_nothing() {
        let mut of = vec![0.0; 49];
        of[24] = 1.0;
        let soft = Cover { at: [0, 0], w: 7, h: 7, of }.soft(1);
        assert!((soft.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert!(soft[16] > 0.1 && soft[32] > 0.1 && soft[8] < 1e-4);
    }
}
