//! The light of the chosen wallpaper behind the cards: its colours, without
//! what is on it, which pass into those of the next one as that is chosen.

use super::{THUMB_H, THUMB_W};
use std::sync::Arc;

/// A wallpaper's light: few colours, each the mean of its place.
pub const SIZE: (u32, u32) = (32, 18);
pub type Light = Vec<[f32; 3]>;
/// How much of the way to the next one's is gone in a second (as `e` to that).
const PACE: f32 = 6.5;

/// The light of a thumbnail at half its size.
pub fn light(half: &[u32]) -> Light {
    let (w, h) = (THUMB_W / 2, THUMB_H / 2);
    let (bw, bh) = (w / SIZE.0, h / SIZE.1);
    let mean = |cx: u32, cy: u32| -> [f32; 3] {
        let mut sum = [0u32; 3];
        for y in cy * bh..(cy + 1) * bh {
            for x in cx * bw..(cx + 1) * bw {
                let p = half.get((y * w + x) as usize).copied().unwrap_or(0);
                sum = [sum[0] + (p >> 16 & 0xFF), sum[1] + (p >> 8 & 0xFF), sum[2] + (p & 0xFF)];
            }
        }
        sum.map(|s| s as f32 / (bw * bh) as f32)
    };
    let raw = (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))).map(|(x, y)| mean(x, y)).collect();
    // (Twice: no shape is left on it.)
    let mut soft = blurred(&blurred(&raw));
    for c in &mut soft {
        // Many colours make grey together: a little of them is given back.
        let grey = c.iter().sum::<f32>() / 3.0;
        *c = c.map(|v| (grey + (v - grey) * 1.35).clamp(0.0, 255.0));
    }
    soft
}

fn blurred(from: &Light) -> Light {
    let (w, h) = (SIZE.0 as i32, SIZE.1 as i32);
    let at = |x: i32, y: i32| from[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let mean = |x: i32, y: i32| {
        let mut sum = [0.0; 3];
        for (dy, dx) in (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dy, dx))) {
            let c = at(x + dx, y + dy);
            sum = [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]];
        }
        sum.map(|s| s / 25.0)
    };
    (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| mean(x, y)).collect()
}

/// The light as it is now.
#[derive(Default)]
pub struct Glow {
    now: Light,
    /// The same, to be drawn.
    pub px: Arc<Vec<u32>>,
    moves: bool,
}

impl Glow {
    /// Goes on towards `to`, the first one at once; whether it moved.
    pub fn step(&mut self, to: Option<&Light>, dt: f32) -> bool {
        let Some(to) = to else { return false };
        if self.now.len() != to.len() {
            self.now = to.clone();
        } else {
            let part = 1.0 - (-PACE * dt.clamp(0.0, 0.1)).exp();
            let mut far = 0.0f32;
            for (now, to) in self.now.iter_mut().flatten().zip(to.iter().flatten()) {
                far = far.max((to - *now).abs());
                *now += (to - *now) * part;
            }
            if far < 0.6 {
                self.moves = false;
                return false;
            }
        }
        self.moves = true;
        let whole = |c: &[f32; 3]| c.iter().fold(0xFF, |p, v| p << 8 | *v as u32);
        self.px = Arc::new(self.now.iter().map(whole).collect());
        true
    }

    pub fn moves(&self) -> bool {
        self.moves
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_leaves_its_colours_where_they_were() {
        let (w, h) = (THUMB_W / 2, THUMB_H / 2);
        let half: Vec<u32> = (0..w * h).map(|i| if i % w < w / 2 { 0xFFC0_2020 } else { 0xFF20_20C0 }).collect();
        let l = light(&half);
        assert_eq!(l.len(), (SIZE.0 * SIZE.1) as usize);
        let (left, right) = (l[SIZE.0 as usize * 9 + 3], l[SIZE.0 as usize * 9 + 28]);
        assert!(left[0] > 180.0 && left[2] < 40.0 && right[2] > 180.0 && right[0] < 40.0, "{left:?} {right:?}");
        assert_eq!(light(&[]).len(), l.len(), "one that is not there is dark");
    }

    #[test]
    fn it_passes_from_one_to_the_next_and_then_rests() {
        let of = |v: f32| vec![[v; 3]; (SIZE.0 * SIZE.1) as usize];
        let mut g = Glow::default();
        assert!(!g.step(None, 0.01) && !g.moves());
        assert!(g.step(Some(&of(200.0)), 0.01), "the first is there at once");
        assert_eq!(g.px[0], 0xFFC8_C8C8);
        assert!(!g.step(Some(&of(200.0)), 0.01) && !g.moves());
        let mut last = 200;
        let mut frames = 0;
        while g.step(Some(&of(20.0)), 0.01) {
            let now = g.px[0] & 0xFF;
            assert!(now <= last && last - now < 16, "{last} {now}");
            (last, frames) = (now, frames + 1);
        }
        assert!((20..=21).contains(&last) && (30..150).contains(&frames) && !g.moves(), "{last} {frames}");
    }
}
