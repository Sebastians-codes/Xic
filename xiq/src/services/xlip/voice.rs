//! What is taken of a program's sound: on or off, how loud, and parts of the
//! clip where it is louder, quieter or not there, faded into. Pure.

/// As loud as a voice can be made, and a part of it beside the rest, in
/// percent.
pub const LOUDEST: u32 = 200;
/// How loud a part can be, beside the rest of the voice.
pub const LEVELS: [u32; 11] = [0, 10, 25, 50, 75, 100, 125, 150, 200, 250, 300];
/// How long it can take to get there, in tenths of a second.
pub const FADES: [u32; 7] = [0, 2, 5, 10, 20, 30, 50];
/// No part is shorter, in seconds.
const LEAST: f64 = 0.1;
/// Even at once takes this long, or it would click.
const SMOOTH: f64 = 0.03;

/// A part of a clip where a voice is not as loud as elsewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// In seconds of the clip.
    pub from: f64,
    pub to: f64,
    /// Of what the voice is elsewhere, in percent.
    pub percent: u32,
    /// In tenths of a second.
    pub fade: u32,
}

impl Part {
    /// The seconds it takes from the rest to this and back: both fit in it.
    pub fn slope(&self, length: f64) -> f64 {
        let sides = [self.from > 0.0, self.to < length].into_iter().filter(|s| *s).count().max(1);
        (self.fade as f64 / 10.0).min((self.to - self.from) / sides as f64).max(SMOOTH)
    }

    /// How loud it makes the voice at `t`, in a clip `length` long. Where the
    /// clip begins or ends there is nothing to fade from or to.
    fn gain(&self, t: f64, length: f64) -> f64 {
        let slope = self.slope(length);
        let up = if self.from > 0.0 { (t - self.from) / slope } else { 1.0 };
        let down = if self.to < length { (self.to - t) / slope } else { 1.0 };
        1.0 + (self.percent as f64 / 100.0 - 1.0) * up.min(down).clamp(0.0, 1.0)
    }

    /// The same for ffmpeg to work out.
    fn formula(&self, length: f64) -> String {
        let slope = self.slope(length);
        let up = if self.from > 0.0 { format!("(t-{:.3})/{slope:.3}", self.from) } else { "1".into() };
        let down = if self.to < length { format!("({:.3}-t)/{slope:.3}", self.to) } else { "1".into() };
        format!("*(1+({:.2})*clip(min({up},{down}),0,1))", self.percent as f64 / 100.0 - 1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub on: bool,
    /// In percent.
    pub volume: u32,
    /// In order and apart.
    pub parts: Vec<Part>,
}

impl Default for Voice {
    fn default() -> Self {
        Voice { on: true, volume: 100, parts: Vec::new() }
    }
}

impl Voice {
    /// The part that is just from `from` to `to`.
    pub fn part(&self, from: f64, to: f64) -> Option<&Part> {
        self.parts.iter().find(|p| (p.from, p.to) == (from, to))
    }

    /// Nothing special any more from `from` to `to`; what others reach in
    /// there is cut off.
    pub fn clear(&mut self, from: f64, to: f64) {
        let mut left = Vec::new();
        for part in &self.parts {
            let before = Part { to: part.to.min(from), ..*part };
            let after = Part { from: part.from.max(to), ..*part };
            left.extend([before, after].into_iter().filter(|p| p.to - p.from >= LEAST));
        }
        self.parts = left;
    }

    /// Puts `part` where others may be.
    pub fn put(&mut self, part: Part) {
        if part.to - part.from < LEAST {
            return;
        }
        self.clear(part.from, part.to);
        if part.percent != 100 {
            self.parts.push(part);
            self.parts.sort_by(|a, b| a.from.total_cmp(&b.from));
        }
    }

    /// How loud it is at `t` of a clip `length` long, 1 being as recorded.
    pub fn gain(&self, t: f64, length: f64) -> f64 {
        if !self.on {
            return 0.0;
        }
        self.level(t, length)
    }

    /// The same, were it on.
    pub fn level(&self, t: f64, length: f64) -> f64 {
        let inside = self.parts.iter().filter(|p| (p.from..p.to).contains(&t));
        self.volume as f64 / 100.0 * inside.map(|p| p.gain(t, length)).product::<f64>()
    }

    /// ffmpeg's filter for it.
    pub fn filter(&self, length: f64) -> String {
        let volume = format!("{:.2}", self.volume as f64 / 100.0);
        if self.parts.is_empty() {
            return format!("volume={volume}");
        }
        // It is worked out anew for every few milliseconds of sound.
        let parts: String = self.parts.iter().map(|p| p.formula(length)).collect();
        format!("asetnsamples=n=128:p=0,volume=volume='{volume}{parts}':eval=frame")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(from: f64, to: f64, percent: u32, fade: u32) -> Part {
        Part { from, to, percent, fade }
    }

    #[test]
    fn a_part_fades_from_the_rest_and_back() {
        let mut voice = Voice { volume: 50, ..Voice::default() };
        voice.put(part(10.0, 20.0, 0, 20));
        let at = |t| (voice.gain(t, 30.0) * 100.0).round();
        assert_eq!([5.0, 10.0, 11.0, 12.0, 15.0, 19.0, 25.0].map(at), [50.0, 50.0, 25.0, 0.0, 0.0, 25.0, 50.0]);
        voice.on = false;
        assert_eq!((voice.gain(5.0, 30.0), voice.level(5.0, 30.0)), (0.0, 0.5));
    }

    #[test]
    fn at_the_clip_s_ends_it_does_not_come_back() {
        let mut voice = Voice::default();
        voice.put(part(25.0, 30.0, 0, 50));
        voice.put(part(0.0, 2.0, 0, 50));
        let at = |t| (voice.gain(t, 30.0) * 100.0).round();
        // In over the first two seconds, out over the last five.
        assert_eq!([0.0, 1.0, 3.0, 27.5, 29.99].map(at), [0.0, 50.0, 100.0, 50.0, 0.0]);
    }

    #[test]
    fn accepts_a_part_over_others_which_give_way_and_rejects_one_too_short() {
        let mut voice = Voice::default();
        voice.put(part(5.0, 5.05, 0, 0));
        assert_eq!(voice, Voice::default());
        voice.put(part(0.0, 10.0, 0, 0));
        voice.put(part(4.0, 6.0, 200, 5));
        assert_eq!(voice.parts, [part(0.0, 4.0, 0, 0), part(4.0, 6.0, 200, 5), part(6.0, 10.0, 0, 0)]);
        // As loud as the rest is no part at all.
        voice.put(part(3.0, 7.0, 100, 5));
        assert_eq!(voice.parts, [part(0.0, 3.0, 0, 0), part(7.0, 10.0, 0, 0)]);
    }
}
