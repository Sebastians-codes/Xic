//! A small audio spectrum for the wave player: the latest `FFT` samples
//! (mono, `RATE` Hz) -> Hann window -> radix-2 FFT -> `BANDS` log-spaced
//! bands in dB, mapped to 0..1, rising fast and falling slowly.

/// Sample rate the level reader records at.
pub const RATE: u32 = 16_000;
/// Window length (64 ms).
pub const FFT: usize = 1024;
/// Bands, log-spaced from `LO` to `HI` Hz.
pub const BANDS: usize = 32;
const LO: f32 = 45.0;
const HI: f32 = 7000.0;
/// dB range mapped to 0..1.
const FLOOR_DB: f32 = -62.0;
const CEIL_DB: f32 = -8.0;

/// In-place iterative radix-2 FFT (`re`, `im` of power-of-two length).
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        let (ws, wc) = ang.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                (cr, ci) = (cr * wc - ci * ws, cr * ws + ci * wc);
            }
        }
        len <<= 1;
    }
}

/// Rolling samples and smoothed band levels.
pub struct Spectrum {
    ring: Vec<f32>,
    at: usize,
    fresh: bool,
    pub bands: [f32; BANDS],
}

impl Default for Spectrum {
    fn default() -> Self {
        Self { ring: vec![0.0; FFT], at: 0, fresh: false, bands: [0.0; BANDS] }
    }
}

impl Spectrum {
    /// New audio to analyze, or bars still falling.
    pub fn busy(&self) -> bool {
        self.fresh || self.bands.iter().any(|b| *b > 0.0)
    }

    pub fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            self.ring[self.at] = s;
            self.at = (self.at + 1) % FFT;
        }
        self.fresh |= !samples.is_empty();
    }

    /// Band levels from the newest window (when new samples arrived), then
    /// ease toward them over `dt`. True if any band visibly moved.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut target = [0.0f32; BANDS];
        if self.fresh {
            self.fresh = false;
            let mut re: Vec<f32> = (0..FFT)
                .map(|i| {
                    let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (FFT - 1) as f32).cos();
                    self.ring[(self.at + i) % FFT] * w
                })
                .collect();
            let mut im = vec![0.0; FFT];
            fft(&mut re, &mut im);
            let bin_hz = RATE as f32 / FFT as f32;
            for (b, t) in target.iter_mut().enumerate() {
                let f0 = LO * (HI / LO).powf(b as f32 / BANDS as f32);
                let f1 = LO * (HI / LO).powf((b + 1) as f32 / BANDS as f32);
                let (k0, k1) = ((f0 / bin_hz) as usize, ((f1 / bin_hz).ceil() as usize).max((f0 / bin_hz) as usize + 1));
                let peak = (k0..k1.min(FFT / 2)).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt()).fold(0.0, f32::max);
                // Normalize to a full-scale sine (amplitude 1 -> N/4 with Hann).
                let db = 20.0 * (peak / (FFT as f32 / 4.0)).max(1e-9).log10();
                *t = ((db - FLOOR_DB) / (CEIL_DB - FLOOR_DB)).clamp(0.0, 1.0);
            }
        } // else: no new audio — fall as if silent (targets stay 0)
        let fall = 1.0 - (-dt * 5.0).exp();
        let mut moved = false;
        for (v, t) in self.bands.iter_mut().zip(target) {
            let nv = if t > *v { *v + (t - *v) * 0.7 } else { *v + (t - *v) * fall };
            let nv = if nv < 0.004 { 0.0 } else { nv };
            moved |= (nv - *v).abs() > 0.002;
            *v = nv;
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_sine() {
        let n = 64;
        let mut re: Vec<f32> = (0..n).map(|i| (std::f32::consts::TAU * 5.0 * i as f32 / n as f32).sin()).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mag: Vec<f32> = (0..n / 2).map(|k| re[k].hypot(im[k])).collect();
        let top = mag.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(top, 5);
        assert!((mag[5] - n as f32 / 2.0).abs() < 0.01);
    }

    #[test]
    fn a_tone_lights_its_band_and_silence_falls() {
        let mut s = Spectrum::default();
        // 1 kHz at half scale.
        let tone: Vec<f32> = (0..FFT).map(|i| 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / RATE as f32).sin()).collect();
        s.push(&tone);
        s.step(1.0 / 60.0);
        let loudest = s.bands.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        let f0 = LO * (HI / LO).powf(loudest as f32 / BANDS as f32);
        let f1 = LO * (HI / LO).powf((loudest + 1) as f32 / BANDS as f32);
        assert!(f0 <= 1000.0 && 1000.0 <= f1 * 1.05, "band {loudest}: {f0}..{f1}");
        assert!(s.bands[loudest] > 0.5);
        assert!(s.bands[0] < 0.2, "far bands stay low");
        for _ in 0..120 {
            s.step(1.0 / 60.0);
        }
        assert!(s.bands.iter().all(|b| *b == 0.0), "no audio: falls to rest");
    }
}
