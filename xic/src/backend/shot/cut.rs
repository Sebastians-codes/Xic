//! Which part of the picture handed over is wanted, as xic says it.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

use layout::{Rect, Size};

/// No monitor or window is larger.
const LARGEST: i32 = 1 << 15;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// The whole picture's.
    size: Size,
    pub part: Rect,
    /// Whether some of it may be seen through.
    pub clear: bool,
}

impl Cut {
    /// Of the arguments after `shot`: the picture's width and height, then
    /// the part's place and size, and `clear`.
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let wrong = || "shot is for xic to start".to_owned();
        let (numbers, rest) = args.split_at_checked(6).ok_or_else(wrong)?;
        let mut all = [0; 6];
        for (into, word) in all.iter_mut().zip(numbers) {
            let number = word.parse().ok();
            let number = number.filter(|n| (0..=LARGEST).contains(n));
            *into = number.ok_or_else(wrong)?;
        }
        let clear = match rest {
            [] => false,
            [word] if word == "clear" => true,
            _ => return Err(wrong()),
        };
        let [width, height, x, y, w, h] = all;
        if w == 0 || h == 0 || x + w > width || y + h > height {
            return Err(wrong());
        }
        Ok(Cut {
            size: Size {
                w: width,
                h: height,
            },
            part: Rect::new(x, y, w, h),
            clear,
        })
    }

    /// The part's pixels, of the picture in `from`.
    pub fn read(&self, from: &File) -> io::Result<Vec<u32>> {
        let [whole, x, y, w, h] = [
            self.size.w,
            self.part.loc.x,
            self.part.loc.y,
            self.part.size.w,
            self.part.size.h,
        ]
        .map(|n| n as usize);
        let end = ((y + h - 1) * whole + x + w) * 4;
        if from.metadata()?.len() < end as u64 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut words = Vec::with_capacity(w * h);
        let mut row = vec![0; w * 4];
        for line in y..y + h {
            from.read_exact_at(&mut row, ((line * whole + x) * 4) as u64)?;
            let (pixels, _) = row.as_chunks();
            words.extend(pixels.iter().map(|&p| u32::from_ne_bytes(p)));
        }
        Ok(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn parsed(text: &str) -> Result<Cut, String> {
        let args: Vec<_> = text.split_whitespace().map(str::to_owned).collect();
        Cut::parse(&args)
    }

    #[test]
    fn accepts_a_part_of_the_picture_or_all_of_it() {
        let all = parsed("40 30 0 0 40 30 clear").unwrap();
        assert_eq!((all.part, all.clear), (Rect::new(0, 0, 40, 30), true));
        let part = parsed("40 30 39 29 1 1").unwrap();
        assert_eq!((part.part, part.clear), (Rect::new(39, 29, 1, 1), false));
    }

    #[test]
    fn rejects_a_part_outside_the_picture_and_what_is_no_number() {
        for args in [
            "",
            "40 30 0 0 40",
            "40 30 0 0 41 30",
            "40 30 1 0 40 30",
            "40 30 0 0 0 30",
            "40 30 -1 0 4 3",
            "40 x 0 0 4 3",
            "40 40000 0 0 4 3",
            "40 30 0 0 4 3 opaque",
            "40 30 0 0 4 3 clear 1",
        ] {
            assert!(parsed(args).is_err(), "{args}");
        }
    }

    #[test]
    fn reads_the_rows_of_its_part_and_no_picture_too_short() {
        let dir = Scratch::beside_the_tests("cut");
        let path = dir.join("pixels");
        let bytes: Vec<u8> = (0..12_u32).flat_map(u32::to_ne_bytes).collect();
        std::fs::write(&path, bytes).unwrap();
        let file = File::open(&path).unwrap();
        let cut = parsed("4 3 1 1 2 2").unwrap();
        assert_eq!(cut.read(&file).unwrap(), [5, 6, 9, 10]);
        assert!(parsed("4 4 0 2 4 2").unwrap().read(&file).is_err());
    }
}
