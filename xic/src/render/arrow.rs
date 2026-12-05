//! The arrow xic has of its own, for where no cursor theme gives one: black
//! with a white edge, drawn as large as asked in whole steps. Pure.

use super::xcursor::Picture;

/// `#` black, `o` white, anything else clear. It points with the top left.
const ART: [&str; 19] = [
    "o           ",
    "oo          ",
    "o#o         ",
    "o##o        ",
    "o###o       ",
    "o####o      ",
    "o#####o     ",
    "o######o    ",
    "o#######o   ",
    "o########o  ",
    "o#########o ",
    "o######ooooo",
    "o###o##o    ",
    "o##o o##o   ",
    "o#o  o##o   ",
    "oo    o##o  ",
    "o     o##o  ",
    "       o##o ",
    "        oo  ",
];

/// The arrow for a nominal cursor size of `size` pixels.
pub fn arrow(size: u32) -> Picture {
    let times = (size / 24).clamp(1, 8) as usize;
    let (width, height) = (ART[0].len() * times, ART.len() * times);
    let at = |x: usize, y: usize| match ART[y / times].as_bytes()[x / times] {
        b'#' => 0xff00_0000,
        b'o' => 0xffff_ffff,
        _ => 0,
    };
    let pixels = (0..width * height).map(|i| at(i % width, i / width));
    Picture {
        width: width as i32,
        height: height as i32,
        hot: (0, 0),
        pixels: pixels.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_as_wide_and_it_grows_in_whole_steps() {
        assert!(ART.iter().all(|row| row.len() == ART[0].len()));
        let (one, two) = (arrow(24), arrow(48));
        assert_eq!((two.width, two.height), (2 * one.width, 2 * one.height));
        assert_eq!(one.pixels[0], 0xffff_ffff, "its tip points");
        assert_eq!(arrow(1), one);
    }
}
