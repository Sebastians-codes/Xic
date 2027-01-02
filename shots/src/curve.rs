//! How light what has a light becomes: a line from dark to bright that one bends, for all colours and
//! for each of the three. Where it begins and ends is what is black and white. Pure.

use crate::draw::Sheet;
use crate::pixels::Pixels;
use crate::view::At;

/// What the lines are of.
pub const OF: [&str; 4] = ["all", "red", "green", "blue"];
/// As many places a line can be bent at, its ends with them.
pub const MOST: usize = 12;
/// How near two of them can be.
const APART: f32 = 0.01;

/// The places each line goes through, from 0 to 1, in their order. There are always two.
#[derive(Clone, Debug, PartialEq)]
pub struct Curves {
    pub of: [Vec<At>; 4],
}

impl Default for Curves {
    fn default() -> Self {
        Self { of: std::array::from_fn(|_| vec![[0.0; 2], [1.0; 2]]) }
    }
}

/// How many pixels there are of each light, for red, green and blue.
pub type Counts = [[u32; 256]; 3];

pub fn counted(of: &Pixels) -> Counts {
    let mut many = [[0; 256]; 3];
    for pixel in of.of.iter().filter(|pixel| **pixel >> 24 > 127) {
        let [_, rgb @ ..] = pixel.to_be_bytes();
        many.iter_mut().zip(rgb).for_each(|(many, part)| many[usize::from(part)] += 1);
    }
    many
}

/// Between which two lights nearly all of them are.
fn ends(many: &[u32; 256]) -> [f32; 2] {
    let few = many.iter().sum::<u32>() / 300;
    let past = |all: &mut u32, many: &u32| {
        *all += many;
        Some(*all > few)
    };
    let low = many.iter().scan(0, past).position(|is_past| is_past).unwrap_or(0);
    let high = many.iter().rev().scan(0, past).position(|is_past| is_past).unwrap_or(0);
    // what is nearly of one light is no reason to tear it apart
    let (low, high) = (low as f32 / 255.0, 1.0 - high as f32 / 255.0);
    if high - low < 0.1 { [0.0, 1.0] } else { [low, high] }
}

impl Curves {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// Has the line of `nth` go through one more place. Answers which one that is, or the one that is
    /// there already.
    pub fn add(&mut self, nth: usize, at: At) -> Option<usize> {
        let of = &mut self.of[nth];
        let at = at.map(|v| v.clamp(0.0, 1.0));
        if let Some(there) = of.iter().position(|place| (place[0] - at[0]).abs() < APART * 2.0) {
            return Some(there);
        }
        let after = of.iter().take_while(|place| place[0] < at[0]).count();
        (of.len() < MOST).then(|| {
            of.insert(after, at);
            after
        })
    }

    /// Moves a place, as far as there is room between those beside it.
    pub fn put(&mut self, nth: usize, place: usize, at: At) {
        let of = &mut self.of[nth];
        let least = place.checked_sub(1).map_or(0.0, |before| of[before][0] + APART);
        let most = of.get(place + 1).map_or(1.0, |next| next[0] - APART);
        if let Some(to) = of.get_mut(place) {
            *to = [at[0].clamp(least, most.max(least)), at[1].clamp(0.0, 1.0)];
        }
    }

    /// Takes a place out of the line. Its ends stay.
    pub fn remove(&mut self, nth: usize, place: usize) -> bool {
        let of = &mut self.of[nth];
        let can = place > 0 && place + 1 < of.len();
        if can {
            of.remove(place);
        }
        can
    }

    /// Nothing in it goes beyond what there is, also where somebody else wrote it.
    pub fn is_sound(&self) -> bool {
        self.of.iter().all(|of| {
            (2..=MOST).contains(&of.len())
                && of.iter().flatten().all(|v| (0.0..=1.0).contains(v))
                && of.windows(2).all(|two| two[0][0] < two[1][0])
        })
    }

    /// Where the line of `nth` is above a place. It bends from one to the next without going further
    /// than either.
    pub fn at(&self, nth: usize, x: f32) -> f32 {
        let of = &self.of[nth];
        let (first, last) = (of[0], of[of.len() - 1]);
        if x <= first[0] || x >= last[0] {
            return if x <= first[0] { first[1] } else { last[1] };
        }
        let next = of.iter().position(|place| place[0] > x).unwrap_or(of.len() - 1);
        let (a, b) = (of[next - 1], of[next]);
        let steep = |nth: usize| -> Option<f32> {
            let (a, b) = (of.get(nth)?, of.get(nth + 1)?);
            Some((b[1] - a[1]) / (b[0] - a[0]).max(1e-4))
        };
        // at each place as steep as what is on both sides of it lets it be
        let through = |nth: usize| match (nth.checked_sub(1).and_then(steep), steep(nth)) {
            (Some(a), Some(b)) if a * b <= 0.0 => 0.0,
            (Some(a), Some(b)) => 2.0 * a * b / (a + b),
            (a, b) => a.or(b).unwrap_or(1.0),
        };
        let wide = b[0] - a[0];
        let (from, to) = (through(next - 1) * wide, through(next) * wide);
        let t = (x - a[0]) / wide;
        let (t2, t3) = (t * t, t * t * t);
        let y = a[1] * (2.0 * t3 - 3.0 * t2 + 1.0)
            + from * (t3 - 2.0 * t2 + t)
            + b[1] * (3.0 * t2 - 2.0 * t3)
            + to * (t3 - t2);
        y.clamp(0.0, 1.0)
    }

    /// What becomes of each light, for red, green and blue.
    fn tables(&self) -> [[u8; 256]; 3] {
        [1, 2, 3].map(|nth| {
            std::array::from_fn(|from| {
                let own = self.at(nth, from as f32 / 255.0);
                (self.at(0, own) * 255.0 + 0.5) as u8
            })
        })
    }

    pub fn lay(&self, sheet: &mut Sheet<'_>) {
        if self.is_plain() {
            return;
        }
        let tables = self.tables();
        sheet.in_rows(|_, part| {
            for pixel in part {
                let [alpha, rgb @ ..] = pixel.to_be_bytes();
                let [r, g, b] = [0, 1, 2].map(|nth| tables[nth][usize::from(rgb[nth])]);
                *pixel = u32::from_be_bytes([alpha, r, g, b]);
            }
        });
    }

    /// Has the darkest there is be black and the brightest white, for all colours together, or for
    /// each by itself, which takes away what lies over all of it. The lines that are not of that stay.
    pub fn stretched(&self, many: &Counts, each: bool) -> Self {
        let ends = many.each_ref().map(ends);
        let mut curves = self.clone();
        let line = |[low, high]: [f32; 2]| vec![[low, 0.0], [high, 1.0]];
        match each {
            true => {
                for (of, ends) in curves.of[1..].iter_mut().zip(ends) {
                    *of = line(ends);
                }
            }
            false => {
                let low = ends.iter().map(|ends| ends[0]).fold(1.0, f32::min);
                let high = ends.iter().map(|ends| ends[1]).fold(0.0, f32::max);
                curves.of[0] = line([low, high]);
            }
        }
        curves
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    fn laid(curves: &Curves, color: [u8; 3]) -> [u8; 3] {
        let mut one = [word(color, 200)];
        curves.lay(&mut Sheet { w: 1, h: 1, of: &mut one });
        let [alpha, rgb @ ..] = one[0].to_be_bytes();
        assert_eq!(alpha, 200);
        rgb
    }

    #[test]
    fn a_plain_line_changes_nothing() {
        let mut curves = Curves::default();
        assert_eq!(laid(&curves, [0, 90, 255]), [0, 90, 255]);
        // also with a place on it
        assert_eq!(curves.add(0, [0.5, 0.5]), Some(1));
        for light in 0..=255 {
            assert_eq!(laid(&curves, [light; 3]), [light; 3]);
        }
        assert!(curves.remove(0, 1) && curves.is_plain() && !curves.remove(0, 1));
    }

    #[test]
    fn it_goes_through_its_places_and_never_back() {
        let mut curves = Curves::default();
        for at in [[0.25, 0.1], [0.75, 0.95], [0.8, 0.96]] {
            curves.add(0, at);
        }
        for at in [[0.0, 0.0], [0.25, 0.1], [0.75, 0.95], [1.0, 1.0]] {
            assert!((curves.at(0, at[0]) - at[1]).abs() < 1e-4, "{at:?}");
        }
        let of: Vec<f32> = (0..=500).map(|x| curves.at(0, x as f32 / 500.0)).collect();
        assert!(of.windows(2).all(|two| two[0] <= two[1] + 1e-5));
        let [dark, bright] = [60, 200].map(|light| laid(&curves, [light; 3])[0]);
        assert!(dark < 40 && bright > 225, "{dark} {bright}");
    }

    #[test]
    fn a_place_stays_between_those_beside_it() {
        let mut curves = Curves::default();
        curves.add(2, [0.5, 0.5]);
        curves.put(2, 1, [1.4, -3.0]);
        assert!(curves.of[2][1][0] < 1.0 && curves.of[2][1][1] == 0.0 && curves.is_sound());
        curves.put(2, 0, [0.3, 0.2]);
        assert_eq!(curves.at(2, 0.1), 0.2, "before it begins it is as where it does");
        // it is green alone that changes
        let [r, g, b] = laid(&curves, [200; 3]);
        assert!(r == 200 && b == 200 && g < 90, "{g}");
        for nth in 0..20 {
            curves.add(1, [nth as f32 / 20.0, 0.5]);
        }
        assert!(curves.of[1].len() == MOST && curves.is_sound());
        assert!(!Curves { of: std::array::from_fn(|_| vec![[0.5; 2]; 2]) }.is_sound());
    }

    #[test]
    fn a_dull_picture_is_stretched_from_black_to_white() {
        // from 60 to 180 in red, and less of blue
        let of = (0..=120).map(|nth| word([60 + nth, 60 + nth, 40 + nth / 2], 255)).collect();
        let many = counted(&Pixels { w: 121, h: 1, of });
        let all = Curves::default().stretched(&many, false);
        assert!(laid(&all, [40; 3])[0] < 3 && laid(&all, [180; 3])[0] > 252);
        let each = Curves::default().stretched(&many, true);
        let [r, g, b] = laid(&each, [180, 180, 100]);
        assert!(r > 252 && g > 252 && b > 252, "{r} {g} {b}");
        let even = counted(&Pixels { w: 9, h: 1, of: vec![word([90; 3], 255); 9] });
        assert!(Curves::default().stretched(&even, true).is_plain());
    }
}
