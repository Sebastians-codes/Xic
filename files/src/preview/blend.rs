//! What is painted into a picture's own pixels: rounded corners, a shadow, the body of what
//! floats on it. So it has the same place and the same soft edges in every terminal that shows
//! the picture, also in one that has no shapes.

use qxtui::{Color, Size};

/// An area in pixels: left, top, right, bottom.
pub type Area = [f32; 4];

/// Pixels in rows from the top: red, green, blue and how much of them is there, not multiplied.
pub struct Pixels<'a> {
    pub bytes: &'a mut [u8],
    pub size: Size,
}

impl Pixels<'_> {
    /// Calls `change` with each pixel of `area` and how far its middle lies outside the rounded
    /// box `shape`.
    fn each(&mut self, area: Area, shape: Area, radius: f32, change: impl Fn(&mut [u8], f32)) {
        let wide = self.size.w.max(0) as usize;
        let end = |to: f32, most: i32| (to.ceil().max(0.0) as usize).min(most.max(0) as usize);
        let (left, top) = (end(area[0].floor(), self.size.w), end(area[1].floor(), self.size.h));
        let (right, bottom) = (end(area[2], self.size.w), end(area[3], self.size.h));
        for y in top..bottom {
            for x in left..right {
                let far = outside([x as f32 + 0.5, y as f32 + 0.5], shape, radius);
                let at = (y * wide + x) * 4;
                change(&mut self.bytes[at..at + 4], far);
            }
        }
    }

    /// Cuts the corners of `shape` round. Nothing is outside of it but what is see-through.
    pub fn round(&mut self, shape: Area, radius: f32) {
        let [left, top, right, bottom] = shape;
        for (x, y) in [(left, top), (right - radius, top), (left, bottom - radius)]
            .into_iter()
            .chain([(right - radius, bottom - radius)])
        {
            self.each([x, y, x + radius, y + radius], shape, radius, |pixel, far| {
                pixel[3] = (f32::from(pixel[3]) * (0.5 - far).clamp(0.0, 1.0)).round() as u8;
            });
        }
    }

    /// Lays a box over it.
    pub fn lay(&mut self, shape: Area, radius: f32, color: Color, alpha: f32) {
        self.each(shape, shape, radius, |pixel, far| {
            over(pixel, color, (0.5 - far).clamp(0.0, 1.0) * alpha);
        });
    }

    /// Lays the shadow of `shape` over it, or under it where it is see-through.
    pub fn shade(&mut self, shape: Area, radius: f32, blur: f32, strength: f32, below: bool) {
        let [left, top, right, bottom] = shape;
        let around = [left - blur, top - blur, right + blur, bottom + blur];
        self.each(around, shape, radius, |pixel, far| {
            let part = (1.0 - (far / blur + 1.0) / 2.0).clamp(0.0, 1.0);
            let alpha = part * part * (3.0 - 2.0 * part) * strength;
            if below { under(pixel, alpha) } else { over(pixel, Color::rgb(0, 0, 0), alpha) }
        });
    }
}

/// How far `at` is outside of a rounded box.
fn outside(at: [f32; 2], [left, top, right, bottom]: Area, radius: f32) -> f32 {
    let radius = radius.min((right - left) / 2.0).min((bottom - top) / 2.0);
    let x = (at[0] - (left + right) / 2.0).abs() - (right - left) / 2.0 + radius;
    let y = (at[1] - (top + bottom) / 2.0).abs() - (bottom - top) / 2.0 + radius;
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius
}

fn over(pixel: &mut [u8], color: Color, alpha: f32) {
    let there = f32::from(pixel[3]) / 255.0;
    let all = alpha + there * (1.0 - alpha);
    if all <= 0.0 {
        return;
    }
    for (value, new) in pixel.iter_mut().zip([color.r(), color.g(), color.b()]) {
        let old = f32::from(*value) * there * (1.0 - alpha);
        *value = ((f32::from(new) * alpha + old) / all).round() as u8;
    }
    pixel[3] = (all * 255.0).round() as u8;
}

/// Black behind what there is.
fn under(pixel: &mut [u8], alpha: f32) {
    let there = f32::from(pixel[3]) / 255.0;
    let all = there + alpha * (1.0 - there);
    if all <= 0.0 {
        return;
    }
    for value in &mut pixel[..3] {
        *value = (f32::from(*value) * there / all).round() as u8;
    }
    pixel[3] = (all * 255.0).round() as u8;
}

/// Lays `from` of `size` pixels over it with its top left at `at`, `alpha` of it.
pub fn paste(into: &mut Pixels<'_>, at: [i32; 2], from: &[u8], size: Size, alpha: f32) {
    let wide = into.size.w.max(0) as usize;
    let (first, last) = ((-at[0]).max(0), size.w.min(into.size.w - at[0]));
    if last <= first {
        return;
    }
    for y in (-at[1]).max(0)..size.h.min(into.size.h - at[1]) {
        let row = (y * size.w) as usize * 4;
        let source = &from[row + first as usize * 4..row + last as usize * 4];
        let to = ((y + at[1]) as usize * wide + (first + at[0]) as usize) * 4;
        let target = &mut into.bytes[to..to + source.len()];
        for (pixel, new) in target.as_chunks_mut::<4>().0.iter_mut().zip(source.as_chunks::<4>().0)
        {
            let part = alpha * f32::from(new[3]) / 255.0;
            if part >= 1.0 {
                pixel.copy_from_slice(new);
            } else if part > 0.0 {
                over(pixel, Color::rgb(new[0], new[1], new[2]), part);
            }
        }
    }
}

/// What is painted into a picture of its own: it is the same for one that moves, one that is
/// zoomed and one that only stands there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Laid {
    /// The size of the frame it is for: what is laid out for another one waits for that.
    pub of: Size,
    /// Where the picture itself is within the frame, and how round its corners are.
    pub picture: Area,
    pub radius: f32,
    /// The bar's body, and how much of it is there.
    pub bar: Option<(Area, f32)>,
    /// What tells the time at the pointer.
    pub bubble: Option<Area>,
    pub body: Color,
}

impl Laid {
    /// Whether all of the bar's body is in it.
    pub fn has_bar(&self) -> bool {
        self.bar.is_some_and(|(_, alpha)| alpha >= 1.0)
    }

    /// Paints it into a frame of the size it is for.
    pub fn paint(&self, frame: &mut Pixels<'_>) {
        if self.radius > 0.0 {
            frame.round(self.picture, self.radius);
        }
        if let Some((bar, alpha)) = self.bar {
            lay_bar(frame, bar, self.body, alpha);
        }
        if let Some(bubble) = self.bubble {
            frame.lay(bubble, f32::MAX, self.body, 1.0);
        }
    }
}

/// The body of a bar with its shadow, `alpha` of it.
pub fn lay_bar(frame: &mut Pixels<'_>, [left, top, right, bottom]: Area, body: Color, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    // of the large one's 72 pixels
    let part = (bottom - top) / 72.0;
    let low = 5.0 * part;
    frame.shade([left, top + low, right, bottom + low], f32::MAX, 22.0 * part, 0.6 * alpha, false);
    frame.lay([left, top, right, bottom], f32::MAX, body, alpha);
}

/// Puts `from` of `size` pixels in the place of what is there, its top left at `at`.
pub fn copy(into: &mut Pixels<'_>, at: [i32; 2], from: &[u8], size: Size) {
    let wide = into.size.w.max(0) as usize;
    let (first, last) = ((-at[0]).max(0), size.w.min(into.size.w - at[0]));
    if last <= first {
        return;
    }
    for y in (-at[1]).max(0)..size.h.min(into.size.h - at[1]) {
        let row = (y * size.w) as usize * 4;
        let source = &from[row + first as usize * 4..row + last as usize * 4];
        let to = ((y + at[1]) as usize * wide + (first + at[0]) as usize) * 4;
        into.bytes[to..to + source.len()].copy_from_slice(source);
    }
}
