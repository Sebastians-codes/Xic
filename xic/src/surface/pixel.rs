//! A buffer of one pixel (`single-pixel-buffer-v1`): a colour, which is
//! drawn as one, without a texture. Pure.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pixel {
    /// `0xRRGGBB`, its alpha not multiplied in.
    pub colour: u32,
    /// 1 hides what is behind.
    pub opacity: f32,
}

impl Pixel {
    /// From the shares of [`u32::MAX`] a client gives, premultiplied. A
    /// colour brighter than its alpha allows counts as the brightest.
    pub fn new([r, g, b]: [u32; 3], alpha: u32) -> Self {
        let whole = u64::from(alpha);
        let channel = |c: u32| {
            let share = u64::from(c.min(alpha)) * 255 + whole / 2;
            share.checked_div(whole).unwrap_or(0) as u32
        };
        Pixel {
            colour: channel(r) << 16 | channel(g) << 8 | channel(b),
            opacity: (f64::from(alpha) / f64::from(u32::MAX)) as f32,
        }
    }

    /// As premultiplied ARGB.
    pub fn argb(&self) -> u32 {
        let alpha = (self.opacity * 255.0).round() as u32;
        let channel = |shift: u32| {
            let c = self.colour >> shift & 0xff;
            ((c * alpha + 127) / 255) << shift
        };
        alpha << 24 | channel(16) | channel(8) | channel(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: u32 = 0x8000_0000;

    #[test]
    fn the_alpha_is_taken_out_of_the_colour_and_put_back() {
        let white = Pixel::new([u32::MAX; 3], u32::MAX);
        assert_eq!((white.colour, white.opacity), (0xff_ffff, 1.0));
        let red = Pixel::new([HALF, 0, HALF / 2], HALF);
        assert_eq!(red.colour, 0xff_0080);
        assert!((red.opacity - 0.5).abs() < 0.001);
        assert_eq!(red.argb(), 0x8080_0040);
    }

    #[test]
    fn accepts_no_alpha_at_all_and_tames_a_colour_beyond_its_alpha() {
        let none = Pixel::new([u32::MAX; 3], 0);
        assert_eq!((none.colour, none.opacity, none.argb()), (0, 0.0, 0));
        assert_eq!(Pixel::new([u32::MAX, 0, 0], HALF).colour, 0xff_0000);
    }
}
