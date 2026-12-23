//! How a colour temperature looks on a display: the share of red, green and
//! blue its white keeps, the table that has a CRTC keep only that, and the
//! glide from one temperature to another. Pure.
//!
//! Temperatures go by in mired (a million over kelvin): equal steps of those
//! look equal, where 100 K are a leap at 2500 K and nothing at 6500 K.

use super::NEUTRAL;

/// A temperature in mired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mired(u16);

/// The most a step of a glide changes: too little to be seen as one.
const STEP: u16 = 8;

impl Mired {
    pub const NEUTRAL: Mired = Mired::of(NEUTRAL);

    pub const fn of(kelvin: u32) -> Self {
        let kelvin = if kelvin == 0 { 1 } else { kelvin };
        let mired = (1_000_000 + kelvin / 2) / kelvin;
        Mired(if mired > 1000 { 1000 } else { mired as u16 })
    }

    pub fn kelvin(self) -> u32 {
        1_000_000 / u32::from(self.0.max(1))
    }

    /// One step of a glide on from here to `goal`.
    pub fn toward(self, goal: Mired) -> Mired {
        let least = self.0.saturating_sub(STEP);
        Mired(goal.0.clamp(least, self.0.saturating_add(STEP)))
    }
}

/// The chromaticity of daylight of `kelvin` (CIE illuminant D), carried on
/// below the 4000 K it is defined to.
fn daylight(kelvin: f64) -> (f64, f64) {
    let t = kelvin;
    let x = 0.244063 + 0.09911e3 / t + 2.9678e6 / t.powi(2) - 4.6070e9 / t.powi(3);
    (x, -3.0 * x * x + 2.870 * x - 0.275)
}

/// The chromaticity of a black body of `kelvin`, 2222 to 4000 (the cubic
/// approximation of the Planckian locus by Kim et al.).
fn black_body(kelvin: f64) -> (f64, f64) {
    let t = kelvin;
    let x = -0.2661239e9 / t.powi(3) - 0.2343589e6 / t.powi(2) + 0.8776956e3 / t + 0.179910;
    let y = -0.9549476 * x.powi(3) - 1.37418593 * x * x + 2.09137015 * x - 0.16748867;
    (x, y)
}

/// Daylight at 4000 K and above, a black body at 2500 K, smoothly from one
/// to the other between.
fn white(kelvin: f64) -> (f64, f64) {
    let (day, black) = (daylight(kelvin), black_body(kelvin.min(4000.0)));
    let along = ((4000.0 - kelvin) / 1500.0).clamp(0.0, 1.0);
    let share = (1.0 - (std::f64::consts::PI * along).cos()) / 2.0;
    let mix = |a: f64, b: f64| a + (b - a) * share;
    (mix(day.0, black.0), mix(day.1, black.1))
}

/// That white in sRGB's primaries, as values are encoded for a display.
fn encoded(kelvin: f64) -> [f64; 3] {
    let (x, y) = white(kelvin);
    let (big_x, big_z) = (x / y, (1.0 - x - y) / y);
    let linear = [
        3.2404542 * big_x - 1.5371385 - 0.4985314 * big_z,
        -0.9692660 * big_x + 1.8760108 + 0.0415560 * big_z,
        0.0556434 * big_x - 0.2040259 + 1.0572252 * big_z,
    ];
    linear.map(|c| c.max(0.0).powf(1.0 / 2.2))
}

/// The share of red, green and blue white keeps at `mired`; all of them at
/// the neutral one, which is a display left alone.
pub fn shares(mired: Mired) -> [f64; 3] {
    let kelvin = |m: Mired| 1_000_000.0 / f64::from(m.0.max(1));
    let (there, here) = (encoded(kelvin(mired)), encoded(kelvin(Mired::NEUTRAL)));
    let shares: [f64; 3] = std::array::from_fn(|c| there[c] / here[c]);
    let most = shares.iter().copied().fold(0.0, f64::max);
    shares.map(|s| s / most)
}

/// Writes into `into` the table of `size` entries that has a CRTC show white
/// at `mired`, as the kernel reads it (`struct drm_color_lut`: red, green,
/// blue and nothing, 16 bits each).
pub fn table(mired: Mired, size: usize, into: &mut Vec<u8>) {
    let shares = shares(mired);
    let last = size.saturating_sub(1).max(1) as f64;
    into.clear();
    for at in 0..size {
        let level = at as f64 / last * f64::from(u16::MAX);
        for share in shares {
            into.extend(((level * share).round() as u16).to_ne_bytes());
        }
        into.extend([0; 2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(table: &[u8]) -> Vec<[u16; 4]> {
        let entry =
            |e: &[u8]| std::array::from_fn(|c| u16::from_ne_bytes([e[2 * c], e[2 * c + 1]]));
        table.chunks(8).map(entry).collect()
    }

    #[test]
    fn neutral_keeps_all_of_every_colour() {
        assert_eq!(shares(Mired::NEUTRAL), [1.0; 3]);
    }

    #[test]
    fn the_warmer_the_less_blue_then_green_and_never_less_red() {
        let mut before = [1.0; 3];
        for kelvin in (2500..6450).rev().step_by(50) {
            let now = shares(Mired::of(kelvin));
            assert_eq!(now[0], 1.0, "{kelvin}");
            assert!(now[2] < now[1] && now[1] < 1.0, "{kelvin}: {now:?}");
            assert!(
                now[1] <= before[1] && now[2] <= before[2],
                "{kelvin}: {now:?}"
            );
            before = now;
        }
    }

    /// Against what others reckon a black body to be (Mitchell Charity's
    /// table: 3000 K is ffb46b, 2500 K ff9f46), relative to 6500 K.
    #[test]
    fn known_temperatures_have_their_known_colours() {
        for (kelvin, green, blue) in [(3000, 0.71, 0.43), (2500, 0.63, 0.28)] {
            let [_, g, b] = shares(Mired::of(kelvin));
            assert!((g - green).abs() < 0.06, "{kelvin}: green {g}");
            assert!((b - blue).abs() < 0.08, "{kelvin}: blue {b}");
        }
    }

    #[test]
    fn no_step_of_a_glide_is_a_leap() {
        let (mut at, warmest) = (Mired::NEUTRAL, Mired::of(2500));
        let mut steps = 0;
        while at != warmest {
            let next = at.toward(warmest);
            let (a, b) = (shares(at), shares(next));
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 0.04, "{at:?}: {a:?} {b:?}");
            }
            (at, steps) = (next, steps + 1);
        }
        assert_eq!(steps, 31);
        assert_eq!(at.toward(Mired::NEUTRAL), Mired(392));
        assert_eq!(at.toward(at), at);
    }

    #[test]
    fn a_table_rises_from_black_to_the_white_of_its_temperature() {
        let mut table = vec![7; 3];
        super::table(Mired::of(3400), 1024, &mut table);
        let entries = read(&table);
        assert_eq!((table.len(), entries[0]), (8 * 1024, [0; 4]));
        assert_eq!(entries[1023][0], u16::MAX);
        assert!(entries[1023][2] < entries[1023][1]);
        for pair in entries.windows(2) {
            assert!((0..3).all(|c| pair[0][c] <= pair[1][c]));
        }
    }

    #[test]
    fn a_neutral_table_changes_nothing() {
        let mut table = Vec::new();
        super::table(Mired::NEUTRAL, 256, &mut table);
        for (at, entry) in read(&table).into_iter().enumerate() {
            let same = at as u16 * 257;
            assert_eq!(entry, [same, same, same, 0]);
        }
    }

    #[test]
    fn kelvin_survive_as_well_as_mired_can_tell() {
        for kelvin in [2500, 3400, 4500, 6500] {
            assert!(Mired::of(kelvin).kelvin().abs_diff(kelvin) < 25, "{kelvin}");
        }
        assert_eq!(Mired::of(0), Mired(1000));
    }
}
