//! Where the beats of a song are, for cuts to be on them. How much louder each
//! part of the sound gets from one moment to the next says where something is
//! struck; how far apart that is, over all of the song, how fast it goes; and
//! the beats are the way through it that is as even as that and has the most of
//! what is struck. (As in D. Ellis, "Beat Tracking by Dynamic Programming".)
//! Pure.

/// Samples a second.
pub const RATE: usize = 12_000;
/// How many of them are looked at together, and how far on the next ones are:
/// a hundredth of a second.
const WINDOW: usize = 512;
const HOP: usize = 128;
/// Moments a second.
const FINE: f32 = RATE as f32 / HOP as f32;
/// Parts of what can be heard, each as wide to the ear.
const BANDS: usize = 24;
/// From how fast to how slow, in seconds between two beats, and what is the
/// most usual.
const FASTEST: f32 = 0.3;
const SLOWEST: f32 = 1.0;
const USUAL: f32 = 0.5;
/// How much of what is quiet counts beside what is loud. (More, and what ticks
/// between the beats is as good as they are.)
const EAR: f32 = 30.0;
/// How much an uneven beat counts against what is struck there.
const EVEN: f32 = 100.0;
/// What is struck comes back this much, of 1, or there is no beat in it.
const CLEAR: f32 = 0.12;
/// How much all bands together change in what goes on as it is.
const STILL: f32 = 0.05;

/// Where the beats of `samples` are, in seconds; none if it has no beat.
pub fn beats(samples: &[i16]) -> Vec<f32> {
    // The middle of the first window is where it begins.
    let struck = struck(&[&[0; WINDOW / 2], samples].concat());
    let Some(apart) = apart(&struck) else { return Vec::new() };
    follow(&struck, apart).into_iter().map(|n| n as f32 / FINE).collect()
}

/// The strength of each frequency in `part`, which is as long as a window.
fn spectrum(part: &[i16], turns: &[(f32, f32)], (re, im): (&mut [f32], &mut [f32])) {
    let bits = WINDOW.trailing_zeros();
    for (n, sample) in part.iter().enumerate() {
        // It comes and goes: its ends would be heard else.
        let window = 0.5 - 0.5 * turns[n % (WINDOW / 2)].0 * if n < WINDOW / 2 { 1.0 } else { -1.0 };
        let to = n.reverse_bits() >> (usize::BITS - bits);
        (re[to], im[to]) = (*sample as f32 / 32768.0 * window, 0.0);
    }
    let mut size = 2;
    while size <= WINDOW {
        let (half, step) = (size / 2, WINDOW / size);
        for start in (0..WINDOW).step_by(size) {
            for k in 0..half {
                let (cos, sin) = turns[k * step];
                let (a, b) = (start + k, start + k + half);
                let (x, y) = (re[b] * cos + im[b] * sin, im[b] * cos - re[b] * sin);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        size *= 2;
    }
}

/// How much is struck at each moment: how much louder it gets in all bands
/// together, less what that is around it, as many times what is usual.
fn struck(samples: &[i16]) -> Vec<f32> {
    let turns: Vec<(f32, f32)> = (0..WINDOW / 2).map(|k| (k as f32 / WINDOW as f32 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (c, s)).collect();
    // From 40 Hz to 6 kHz.
    let edge = |b: usize| (40.0 * 150f32.powf(b as f32 / BANDS as f32) * WINDOW as f32 / RATE as f32).round() as usize;
    let edges: [(usize, usize); BANDS] = std::array::from_fn(|b| (edge(b), edge(b + 1).max(edge(b) + 1).min(WINDOW / 2)));
    let (mut re, mut im) = (vec![0.0; WINDOW], vec![0.0; WINDOW]);
    let mut strong: Vec<[f32; BANDS]> = Vec::with_capacity(samples.len() / HOP);
    for part in samples.windows(WINDOW).step_by(HOP) {
        spectrum(part, &turns, (&mut re, &mut im));
        strong.push(edges.each_ref().map(|&(from, to)| (from..to).map(|k| re[k] * re[k] + im[k] * im[k]).sum()));
    }
    // As the ear has it, but what is loud still counts for more.
    let most = strong.iter().flatten().copied().fold(1.0, f32::max);
    let mut last = [0.0f32; BANDS];
    let mut rise = |bands: &[f32; BANDS]| {
        let now = bands.map(|s| (1.0 + EAR * s / most).ln());
        let rise = now.iter().zip(&last).map(|(a, b)| (a - b).max(0.0)).sum::<f32>();
        last = now;
        rise
    };
    let rises: Vec<f32> = strong.iter().map(&mut rise).collect();
    let around = (FINE * 0.5) as usize;
    let sums: Vec<f32> = std::iter::once(0.0).chain(rises.iter().scan(0.0, |sum, r| {
        *sum += r;
        Some(*sum)
    })).collect();
    let mean = |n: usize| {
        let (from, to) = (n.saturating_sub(around), (n + around + 1).min(rises.len()));
        (sums[to] - sums[from]) / (to - from) as f32
    };
    let over: Vec<f32> = rises.iter().enumerate().map(|(n, r)| (r - mean(n)).max(0.0)).collect();
    let usual = (over.iter().map(|r| r * r).sum::<f32>() / over.len().max(1) as f32).sqrt();
    if usual < STILL { vec![0.0; over.len()] } else { over.iter().map(|r| r / usual).collect() }
}

/// How far apart its beats are, in moments, if it has any.
fn apart(struck: &[f32]) -> Option<f32> {
    let (first, last) = ((FASTEST * FINE) as usize, (SLOWEST * FINE) as usize);
    if struck.len() < last * 4 {
        return None;
    }
    let mean = struck.iter().sum::<f32>() / struck.len() as f32;
    let again = |lag: usize| struck.iter().zip(&struck[lag..]).map(|(a, b)| (a - mean) * (b - mean)).sum::<f32>();
    let all: Vec<f32> = (0..=last * 2 + 2).map(again).collect();
    // What comes back after one beat does after two.
    let clear = |lag: usize| all[lag] + 0.5 * all[lag * 2 - 1..=lag * 2 + 1].iter().copied().fold(f32::MIN, f32::max);
    let likely = |lag: usize| clear(lag) * (-0.5 * (lag as f32 / FINE / USUAL).log2().powi(2)).exp();
    let best = (first..=last).max_by(|a, b| likely(*a).total_cmp(&likely(*b)))?;
    if all[best] < CLEAR * all[0] || all[0] <= 0.0 {
        return None;
    }
    // Its top is between two of them.
    let (before, top, after) = (all[best - 1], all[best], all[best + 1]);
    let bend = before - 2.0 * top + after;
    let off = if bend < 0.0 { (0.5 * (before - after) / bend).clamp(-0.5, 0.5) } else { 0.0 };
    Some(best as f32 + off)
}

/// The moments of the beats, about `apart` from each other.
fn follow(struck: &[f32], apart: f32) -> Vec<usize> {
    let (near, far) = ((apart / 2.0).round() as usize, (apart * 2.0).round() as usize);
    let uneven: Vec<f32> = (0..=far).map(|lag| -EVEN * (lag.max(1) as f32 / apart).ln().powi(2)).collect();
    // The best that ends at each, and what comes before it there.
    let mut best: Vec<(f32, Option<usize>)> = Vec::with_capacity(struck.len());
    for (n, now) in struck.iter().enumerate() {
        let before = (near..=far.min(n)).map(|lag| (best[n - lag].0 + uneven[lag], n - lag)).max_by(|a, b| a.0.total_cmp(&b.0));
        best.push(match before {
            Some((sum, from)) if sum > 0.0 => (now + sum, Some(from)),
            _ => (*now, None),
        });
    }
    let end = best.len().saturating_sub(far);
    let last = (end..best.len()).max_by(|a, b| best[*a].0.total_cmp(&best[*b].0));
    let mut beats: Vec<usize> = std::iter::successors(last, |n| best[*n].1).collect();
    beats.reverse();
    // Nothing is struck yet before the first of them, nor after the last.
    let heard = |n: &usize| struck[n.saturating_sub(2)..(n + 3).min(struck.len())].iter().any(|s| *s > 0.5);
    let (first, last) = (beats.iter().position(heard), beats.iter().rposition(heard));
    first.zip(last).map_or(Vec::new(), |(a, b)| beats[a..=b].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something struck every `apart` seconds from `first` on, for `length`,
    /// with a tone and some noise under it.
    fn song(first: f64, apart: f64, length: f64) -> Vec<i16> {
        let mut noise = 1u32;
        let sample = |n: usize| {
            let t = n as f64 / RATE as f64;
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = (noise >> 16) as f64 / 65_536.0 - 0.5;
            let since = if t < first { f64::MAX } else { (t - first) % apart };
            // Every second one is a hiss, the others are deep.
            let which = ((t - first) / apart) as i64 % 2;
            let hit = if since < 0.2 { (-since * 30.0).exp() * if which == 0 { (since * 60.0 * std::f64::consts::TAU).sin() } else { hiss } } else { 0.0 };
            ((hit * 0.6 + hiss * 0.01 + 0.05 * (t * 440.0 * std::f64::consts::TAU).sin()) * 32_000.0) as i16
        };
        (0..(length * RATE as f64) as usize).map(sample).collect()
    }

    /// How far off the worst is that should be there, in seconds, and how many
    /// there are too many.
    fn off(found: &[f32], first: f64, apart: f64, length: f64) -> (f64, usize) {
        let there: Vec<f64> = (0..).map(|k| first + k as f64 * apart).take_while(|t| *t < length - 0.2).collect();
        let near = |t: &f64| found.iter().map(|f| (*f as f64 - t).abs()).fold(f64::MAX, f64::min);
        (there.iter().map(near).fold(0.0, f64::max), found.len().saturating_sub(there.len()))
    }

    #[test]
    fn the_beats_of_songs_slow_and_fast_are_where_something_is_struck() {
        for (first, bpm) in [(0.4, 80.0), (0.0, 100.0), (1.3, 123.4), (0.25, 140.0)] {
            let apart = 60.0 / bpm;
            let found = beats(&song(first, apart, 30.0));
            let (worst, more) = off(&found, first, apart, 30.0);
            assert!(worst < 0.02 && more <= 1, "{bpm}: {worst} off, {more} too many, {:?}", &found[..8.min(found.len())]);
        }
    }

    /// XIQ_SONG=/x.s16: raw, one channel, 12 kHz.
    #[test]
    #[ignore]
    fn beats_of_a_song() {
        let bytes = std::fs::read(std::env::var("XIQ_SONG").unwrap()).unwrap();
        let samples: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect();
        eprintln!("ALL {:?}", beats(&samples));
    }

    #[test]
    fn what_has_no_beat_has_none() {
        assert!(beats(&[]).is_empty());
        assert!(beats(&[0; RATE * 20]).is_empty());
        let mut noise = 7u32;
        let hiss: Vec<i16> = (0..RATE * 20).map(|_| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 18) as i16 - 8192
        }).collect();
        assert!(beats(&hiss).is_empty());
        let tone: Vec<i16> = (0..RATE * 20).map(|n| ((n as f32 * 0.2).sin() * 9000.0) as i16).collect();
        assert!(beats(&tone).is_empty());
    }
}
