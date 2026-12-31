//! Pictures this program draws itself: outlines filled with a colour, row by row.

use qxtui::Color;

pub type Rgb = [u8; 3];

/// A picture, four bytes a pixel.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

pub fn rgb(c: Color) -> Rgb {
    let c = c.to_rgb();
    [c.r(), c.g(), c.b()]
}

pub type Point = (f32, f32);

/// Rows of the picture each row of pixels is sampled at.
const SUBROWS: usize = 4;

impl Image {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, rgba: vec![0; w * h * 4] }
    }

    /// Lays `colour` where the outlines hold the picture, an outline inside another a hole in it,
    /// and nothing at or below the row `floor`.
    pub fn fill(&mut self, outlines: &[&[Point]], floor: f32, colour: impl Fn(f32, f32) -> Rgb) {
        let mut cover = vec![0f32; self.w];
        let mut cuts = Vec::new();
        let points = || outlines.iter().flat_map(|outline| outline.iter());
        let top = points().map(|p| p.1).fold(f32::MAX, f32::min).max(0.0) as usize;
        let low = points().map(|p| p.1).fold(0.0, f32::max).min(floor).ceil() as usize;
        for y in top..low.min(self.h) {
            cover.fill(0.0);
            let (mut left, mut right) = (self.w, 0);
            for sub in 0..SUBROWS {
                let at = y as f32 + (sub as f32 + 0.5) / SUBROWS as f32;
                if at >= floor {
                    continue;
                }
                cuts.clear();
                for outline in outlines {
                    let mut last = outline[outline.len() - 1];
                    for &p in *outline {
                        if (p.1 > at) != (last.1 > at) {
                            cuts.push(p.0 + (at - p.1) / (last.1 - p.1) * (last.0 - p.0));
                        }
                        last = p;
                    }
                }
                cuts.sort_by(f32::total_cmp);
                for pair in cuts.as_chunks::<2>().0 {
                    let (from, to) = (pair[0].max(0.0), pair[1].min(self.w as f32));
                    if to <= from {
                        continue;
                    }
                    let (first, end) = (from as usize, (to.ceil() as usize).min(self.w));
                    (left, right) = (left.min(first), right.max(end));
                    for (x, share) in (first..end).zip(&mut cover[first..end]) {
                        let held = to.min(x as f32 + 1.0) - from.max(x as f32);
                        *share += held / SUBROWS as f32;
                    }
                }
            }
            for (x, share) in (left..).zip(cover.get(left..right).unwrap_or_default()) {
                let a = share.min(1.0);
                if a <= 0.0 {
                    continue;
                }
                let c = colour(x as f32 + 0.5, y as f32 + 0.5);
                let at = y * self.w + x;
                let pixel = &mut self.rgba.as_chunks_mut::<4>().0[at];
                *pixel = mixed(*pixel, c, a);
            }
        }
    }

    pub fn lay(&mut self, outline: &[Point], colour: Rgb) {
        self.fill(&[outline], f32::MAX, |_, _| colour);
    }

    /// Leaves the part `left` of it: over `ground` where there is one, else see-through.
    pub fn fade(&mut self, left: f32, ground: Option<Rgb>) {
        for pixel in self.rgba.as_chunks_mut::<4>().0 {
            match ground {
                Some([r, g, b]) => {
                    let [or, og, ob, a] = *pixel;
                    let under = mixed([r, g, b, 255], [or, og, ob], left);
                    *pixel = [under[0], under[1], under[2], a];
                }
                None => pixel[3] = (f32::from(pixel[3]) * left).round() as u8,
            }
        }
    }

    /// Puts `image` in the place of what is here, from `(x, y)` on.
    pub fn put(&mut self, image: &Image, x: usize, y: usize) {
        self.join(image, x, y, |_, pixel| pixel);
    }

    /// Lays `image` over what is here, from `(x, y)` on.
    pub fn blend(&mut self, image: &Image, x: usize, y: usize) {
        self.join(image, x, y, |under, [r, g, b, a]| mixed(under, [r, g, b], f32::from(a) / 255.0));
    }

    fn join(
        &mut self,
        image: &Image,
        x: usize,
        y: usize,
        how: impl Fn([u8; 4], [u8; 4]) -> [u8; 4],
    ) {
        let wide = image.w.min(self.w.saturating_sub(x));
        if wide == 0 {
            return;
        }
        let rows = self.rgba.chunks_exact_mut(self.w * 4).skip(y);
        for (row, from) in rows.zip(image.rgba.chunks_exact(image.w * 4)) {
            let row = row[x * 4..].as_chunks_mut::<4>().0;
            for (to, &from) in row.iter_mut().zip(&from.as_chunks::<4>().0[..wide]) {
                *to = how(*to, from);
            }
        }
    }
}

/// `under` with `colour` over the part `a` of it.
fn mixed(under: [u8; 4], colour: Rgb, a: f32) -> [u8; 4] {
    if a <= 0.0 {
        return under;
    }
    let [r, g, b, below] = under;
    let below = f32::from(below) / 255.0 * (1.0 - a);
    let out = a + below;
    let mix = |over: u8, under: u8| {
        ((f32::from(over) * a + f32::from(under) * below) / out).round() as u8
    };
    let [or, og, ob] = colour;
    [mix(or, r), mix(og, g), mix(ob, b), (out * 255.0).round() as u8]
}

/// The outline through `corners`, each with its corner rounded by its radius.
pub fn rounded(corners: &[(f32, f32, f32)]) -> Vec<Point> {
    let n = corners.len();
    let mut out = Vec::new();
    for i in 0..n {
        let (x, y, r) = corners[i];
        let toward = |(px, py, _): (f32, f32, f32)| {
            let long = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
            let cut = r.min(long / 2.0) / long.max(1e-3);
            (x + (px - x) * cut, y + (py - y) * cut)
        };
        let (from, to) = (toward(corners[(i + n - 1) % n]), toward(corners[(i + 1) % n]));
        for k in 0..=8 {
            let t = k as f32 / 8.0;
            let u = 1.0 - t;
            out.push((
                u * u * from.0 + 2.0 * u * t * x + t * t * to.0,
                u * u * from.1 + 2.0 * u * t * y + t * t * to.1,
            ));
        }
    }
    out
}

pub fn circle(x: f32, y: f32, r: f32) -> Vec<Point> {
    (0..24)
        .map(|i| {
            let a = i as f32 / 24.0 * std::f32::consts::TAU;
            (x + r * a.cos(), y + r * a.sin())
        })
        .collect()
}
