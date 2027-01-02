//! Pictures made as small as they are shown: a list of them is quickly there, and a terminal is not
//! handed millions of pixels for a few cells. Pure.

use qxtui::Size;
use qxtui::terminal::pictures::{Format, Still};

/// The pixels of a picture, four bytes each.
pub struct Pixels {
    size: Size,
    bytes: std::sync::Arc<[u8]>,
}

impl Pixels {
    /// Takes its time. `None` where it is no PNG, or a damaged one.
    pub fn of(png: Vec<u8>) -> Option<Self> {
        match Still::png(png).decoded()? {
            // one without an alpha has a full one
            Still::Pixels { size, format: Format::Rgba | Format::Rgbx, bytes } => {
                Some(Self { size, bytes })
            }
            _ => None,
        }
    }

    /// All of it, as large as it is to be, at the top left of `room`, with corners rounded by `round`.
    pub fn within(&self, size: Size, room: Size, round: f32) -> Still {
        let all = [0.0, 0.0, self.size.w as f32, self.size.h as f32];
        let mut pixels = self.shrunk(all, size);
        rounded(&mut pixels, size, round);
        let mut out = vec![0; (room.w * room.h * 4) as usize];
        let (from, to) = ((size.w * 4) as usize, (room.w * 4) as usize);
        for (row, pixels) in out.chunks_exact_mut(to).zip(pixels.chunks_exact(from)) {
            row[..from].copy_from_slice(pixels);
        }
        Still::pixels(room, Format::Rgba, out)
    }

    /// The middle of it, as much as fills `room` but for `pad` above and below, with corners
    /// rounded by `round`.
    pub fn filling(&self, all: Size, pad: i32, round: f32) -> Still {
        let room = Size::new(all.w, (all.h - 2 * pad).max(1));
        let [w, h, rw, rh] = [self.size.w, self.size.h, room.w, room.h].map(|side| side as f32);
        let scale = (w / rw).min(h / rh);
        let [cut_w, cut_h] = [rw * scale, rh * scale];
        let mut out = self.shrunk([(w - cut_w) / 2.0, (h - cut_h) / 2.0, cut_w, cut_h], room);
        rounded(&mut out, room, round);
        let clear = vec![0; ((all.h - room.h) / 2 * all.w * 4) as usize];
        Still::pixels(all, Format::Rgba, [&*clear, &out, &clear].concat())
    }

    /// The part at `[x, y, w, h]`, each pixel the mean of those it stands for.
    fn shrunk(&self, [x, y, w, h]: [f32; 4], to: Size) -> Vec<u8> {
        let across = shares(x, w, to.w, self.size.w);
        let down = shares(y, h, to.h, self.size.h);
        let wide = self.size.w as usize;
        let mut out = Vec::with_capacity((to.w * to.h * 4) as usize);
        let mut row = vec![[0f32; 4]; to.w as usize];
        for (first, rows) in &down {
            row.fill([0.0; 4]);
            for (nth, share) in rows.iter().enumerate() {
                let from = &self.bytes[(first + nth) * wide * 4..][..wide * 4];
                let from = from.as_chunks::<4>().0;
                for (sum, (first, columns)) in row.iter_mut().zip(&across) {
                    for (pixel, column) in from[*first..].iter().zip(columns) {
                        let alpha = f32::from(pixel[3]) * share * column;
                        // a pixel that is not seen has no say in the colour
                        for (sum, color) in sum.iter_mut().zip(&pixel[..3]) {
                            *sum += f32::from(*color) * alpha;
                        }
                        sum[3] += alpha;
                    }
                }
            }
            for [r, g, b, a] in &row {
                let color = |sum: f32| if *a > 0.0 { (sum / a + 0.5) as u8 } else { 0 };
                out.extend([color(*r), color(*g), color(*b), (a + 0.5) as u8]);
            }
        }
        out
    }
}

/// Takes the corners away from pixels that are so many across and down.
fn rounded(pixels: &mut [u8], size: Size, round: f32) {
    let sides = [size.w as f32, size.h as f32];
    let wide = size.w.max(1) as usize;
    for (y, row) in pixels.chunks_exact_mut(wide * 4).enumerate() {
        let down = y as f32 + 0.5;
        if down.min(sides[1] - down) >= round {
            continue;
        }
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let at = [x as f32 + 0.5, down];
            let off = [0, 1].map(|i| (round - at[i].min(sides[i] - at[i])).max(0.0));
            let inside = (round.max(0.5) + 0.5 - off[0].hypot(off[1])).clamp(0.0, 1.0);
            pixel[3] = (f32::from(pixel[3]) * inside) as u8;
        }
    }
}

/// For each of `to` places the first pixel it stands for, and how much each from there on counts.
fn shares(from: f32, long: f32, to: i32, all: i32) -> Vec<(usize, Vec<f32>)> {
    let step = long / to as f32;
    let place = |at: i32| {
        let begin = (from + at as f32 * step).max(0.0);
        let end = (begin + step).min(all as f32);
        let first = (begin as usize).min(all as usize - 1);
        let last = (end.ceil() as usize).clamp(first + 1, all as usize);
        let held = |pixel: usize| (end.min(pixel as f32 + 1.0) - begin.max(pixel as f32)).max(0.0);
        let mut held: Vec<f32> = (first..last).map(held).collect();
        let sum: f32 = held.iter().sum();
        match sum > 0.0 {
            true => held.iter_mut().for_each(|share| *share /= sum),
            false => held = vec![1.0],
        }
        (first, held)
    };
    (0..to).map(place).collect()
}

/// How large a picture is in `room`: as large as it is, or as fits.
pub fn fitting(size: Size, room: Size) -> Size {
    let [w, h] = [size.w, size.h].map(|side| side.max(1) as f32);
    let scale = (room.w as f32 / w).min(room.h as f32 / h).min(1.0);
    Size::new(((w * scale) as i32).max(1), ((h * scale) as i32).max(1))
}

/// The cells it takes.
pub fn cells(size: Size, cell: Size) -> Size {
    let over = |side: i32, by: i32| (side + by.max(1) - 1) / by.max(1);
    Size::new(over(size.w, cell.w), over(size.h, cell.h))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [200, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 100, 255];
    const CLEAR: [u8; 4] = [9, 9, 9, 0];

    fn pixels(w: i32, of: &[[u8; 4]]) -> Pixels {
        Pixels { size: Size::new(w, of.len() as i32 / w), bytes: of.concat().into() }
    }

    fn bytes(still: Still) -> Vec<[u8; 4]> {
        let Still::Pixels { bytes, .. } = still else { panic!("these are pixels") };
        bytes.as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn a_smaller_one_has_the_mean_of_what_was_there() {
        let all = pixels(4, &[RED, BLUE, RED, RED, RED, BLUE, CLEAR, CLEAR]);
        let small = bytes(all.within(Size::new(2, 1), Size::new(3, 1), 0.0));
        // one that is not seen takes nothing from the colour
        assert_eq!(small, [[100, 0, 50, 255], [200, 0, 0, 128], [0; 4]]);
        let same = bytes(all.within(Size::new(4, 2), Size::new(4, 2), 0.0));
        assert_eq!((same[1], same[4]), (BLUE, RED));
        let thirds = pixels(3, &[RED, RED, BLUE]);
        let [left, right] = bytes(thirds.within(Size::new(2, 1), Size::new(2, 1), 0.0))[..] else {
            panic!()
        };
        assert_eq!((left, right), (RED, [67, 0, 67, 255]));
    }

    #[test]
    fn one_that_fills_its_room_loses_what_stands_out() {
        let wide = pixels(4, &[RED, BLUE, BLUE, RED, RED, BLUE, BLUE, RED]);
        assert_eq!(bytes(wide.filling(Size::new(2, 4), 1, 0.0))[2..6], [BLUE; 4]);
        let round = bytes(pixels(8, &[RED; 64]).filling(Size::new(8, 8), 0, 4.0));
        assert!(round[0][3] < 10 && round[8 * 4 + 4] == RED, "its corners are cut");
    }

    #[test]
    fn it_is_shown_no_larger_than_it_is() {
        let room = Size::new(100, 50);
        assert_eq!(fitting(Size::new(40, 20), room), Size::new(40, 20));
        assert_eq!(fitting(Size::new(400, 100), room), Size::new(100, 25));
        assert_eq!(fitting(Size::new(1, 4000), room), Size::new(1, 50));
        assert_eq!(cells(Size::new(41, 20), Size::new(8, 20)), Size::new(6, 1));
    }
}
