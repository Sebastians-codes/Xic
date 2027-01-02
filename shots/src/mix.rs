//! How one layer lies over what is below it. Pure.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Soft,
    Darken,
    Lighten,
    Differ,
    Colour,
    Light,
}

/// By name, as they are offered.
pub const BLENDS: [(Blend, &str); 10] = [
    (Blend::Normal, "normal"),
    (Blend::Multiply, "multiply"),
    (Blend::Screen, "screen"),
    (Blend::Overlay, "overlay"),
    (Blend::Soft, "soft light"),
    (Blend::Darken, "darken"),
    (Blend::Lighten, "lighten"),
    (Blend::Differ, "difference"),
    (Blend::Colour, "colour"),
    (Blend::Light, "light"),
];

impl Blend {
    pub fn name(self) -> &'static str {
        BLENDS[self as usize].1
    }

    /// What comes of two colours, each part 0 to 1.
    fn of(self, below: [f32; 3], top: [f32; 3]) -> [f32; 3] {
        let each = |does: fn(f32, f32) -> f32| [0, 1, 2].map(|nth| does(below[nth], top[nth]));
        match self {
            Blend::Normal => top,
            Blend::Multiply => each(|a, b| a * b),
            Blend::Screen => each(|a, b| a + b - a * b),
            Blend::Overlay => each(|a, b| match a < 0.5 {
                true => 2.0 * a * b,
                false => 1.0 - 2.0 * (1.0 - a) * (1.0 - b),
            }),
            Blend::Soft => each(|a, b| (1.0 - 2.0 * b) * a * a + 2.0 * b * a),
            Blend::Darken => each(f32::min),
            Blend::Lighten => each(f32::max),
            Blend::Differ => each(|a, b| (a - b).abs()),
            Blend::Colour => lit(top, luma(below)),
            Blend::Light => lit(below, luma(top)),
        }
    }
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    r * 0.3 + g * 0.59 + b * 0.11
}

/// A colour as light as that, and no fuller than there is room for.
fn lit(of: [f32; 3], light: f32) -> [f32; 3] {
    let by = light - luma(of);
    let of = of.map(|part| part + by);
    let (least, most) = (of[0].min(of[1]).min(of[2]), of[0].max(of[1]).max(of[2]));
    of.map(|part| {
        let part = match least < 0.0 {
            true => light + (part - light) * light / (light - least),
            false => part,
        };
        match most > 1.0 {
            true => light + (part - light) * (1.0 - light) / (most - light),
            false => part,
        }
    })
}

/// A pixel with another over it, of which `much` of 255 is seen.
pub fn laid(below: u32, top: u32, much: u8, blend: Blend) -> u32 {
    let [over, of @ ..] = top.to_be_bytes();
    let seen = f32::from(over) * f32::from(much) / (255.0 * 255.0);
    if seen <= 0.0 {
        return below;
    }
    if seen >= 1.0 && blend == Blend::Normal {
        return top;
    }
    let [under, from @ ..] = below.to_be_bytes();
    let had = f32::from(under) / 255.0;
    let all = seen + had * (1.0 - seen);
    let [from, of] = [from, of].map(|rgb| rgb.map(|part| f32::from(part) / 255.0));
    let both = if had > 0.0 { blend.of(from, of) } else { of };
    let [r, g, b] = [0, 1, 2].map(|nth| {
        let top = of[nth] * (1.0 - had) + both[nth] * had;
        let part = (from[nth] * had * (1.0 - seen) + top * seen) / all;
        (part * 255.0 + 0.5) as u8
    });
    u32::from_be_bytes([(all * 255.0 + 0.5) as u8, r, g, b])
}

/// From one pixel so much of 255 of the way to another: it takes its place.
pub fn toward(from: u32, to: u32, much: u8) -> u32 {
    match much {
        0 => return from,
        255 => return to,
        _ => {}
    }
    let part = f32::from(much) / 255.0;
    let ([a, x @ ..], [b, y @ ..]) = (from.to_be_bytes(), to.to_be_bytes());
    let [had, has] = [f32::from(a) * (1.0 - part), f32::from(b) * part];
    let all = had + has;
    if all <= 0.0 {
        return 0;
    }
    let [r, g, b] = [0, 1, 2]
        .map(|nth| ((f32::from(x[nth]) * had + f32::from(y[nth]) * has) / all + 0.5) as u8);
    u32::from_be_bytes([(all + 0.5) as u8, r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    #[test]
    fn each_way_is_told_by_its_place() {
        for (nth, (blend, name)) in BLENDS.into_iter().enumerate() {
            assert_eq!((blend as usize, blend.name()), (nth, name));
        }
    }

    #[test]
    fn a_layer_lies_over_another_in_its_way() {
        let (grey, half) = (word([128; 3], 255), word([64; 3], 255));
        let of = |blend| laid(grey, half, 255, blend) & 0xff;
        assert_eq!((of(Blend::Normal), of(Blend::Multiply)), (64, 32));
        assert_eq!((of(Blend::Screen), of(Blend::Darken), of(Blend::Lighten)), (160, 64, 128));
        assert_eq!(of(Blend::Differ), 64);
        // white does nothing where light is taken away, and black nothing where it comes
        let (white, black) = (word([255; 3], 255), word([0; 3], 255));
        assert_eq!(laid(grey, white, 255, Blend::Multiply), grey);
        assert_eq!(laid(grey, black, 255, Blend::Screen), grey);
        let red = word([200, 40, 40], 255);
        let [_, r, g, b] = laid(grey, red, 255, Blend::Colour).to_be_bytes();
        assert!(r > 170 && g == b && g < 120, "{r} {g}");
        assert_eq!(laid(red, word([128; 3], 255), 255, Blend::Normal), grey);
    }

    #[test]
    fn what_lets_through_does_so_over_nothing_too() {
        let red = word([200, 0, 0], 255);
        assert_eq!(laid(0, red, 128, Blend::Multiply), word([200, 0, 0], 128));
        assert_eq!(laid(red, 0x00ff_ffff, 255, Blend::Normal), red);
        let both = laid(word([0; 3], 255), red, 128, Blend::Normal);
        assert_eq!(both, word([100, 0, 0], 255));
        assert_eq!(toward(red, 0, 128) >> 24, 127, "it goes");
        assert_eq!((toward(red, 7, 0), toward(red, 7, 255)), (red, 7));
    }
}
