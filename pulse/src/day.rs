//! A program over the last day, minute by minute. Pure: frames in.

use std::sync::Arc;

use crate::body::beats;
use crate::record::Frame;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Minute {
    /// When it began, by the clock on the wall.
    pub at: f64,
    /// The beats it added on the average, and at most.
    pub beats: f32,
    pub most: f32,
    /// The bytes it held at the end of it.
    pub held: f32,
    /// It ran at all.
    pub there: bool,
    frames: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    pub name: Arc<str>,
    /// Those that were recorded, the oldest first.
    pub minutes: Vec<Minute>,
}

impl Day {
    pub fn of(name: Arc<str>) -> Self {
        Self { name, minutes: Vec::new() }
    }

    pub fn take(&mut self, frame: &Frame) {
        let at = (frame.at / 60.0).floor() * 60.0;
        if self.minutes.last().is_none_or(|last| last.at < at) {
            self.minutes.push(Minute { at, ..Minute::default() });
        }
        let Some(minute) = self.minutes.last_mut() else { return };
        let load = frame.loads.iter().find(|load| load.name == self.name);
        let now = load.map_or(0.0, |load| beats(load.share));
        minute.beats = (minute.beats * minute.frames as f32 + now) / (minute.frames + 1) as f32;
        minute.most = minute.most.max(now);
        minute.frames += 1;
        if let Some(load) = load {
            (minute.held, minute.there) = (load.held.all() as f32, true);
        }
    }

    fn there(&self) -> impl Iterator<Item = &Minute> {
        self.minutes.iter().filter(|minute| minute.there)
    }

    /// The beats that half of its minutes stay under.
    pub fn usual(&self) -> Option<f32> {
        let mut all: Vec<f32> = self.there().map(|minute| minute.beats).collect();
        all.sort_by(f32::total_cmp);
        all.get(all.len() / 2).copied()
    }

    /// The minute in which it was the busiest, and the one in which it held most.
    pub fn busiest(&self) -> Option<&Minute> {
        self.there().max_by(|a, b| a.most.total_cmp(&b.most))
    }

    pub fn largest(&self) -> Option<&Minute> {
        self.there().max_by(|a, b| a.held.total_cmp(&b.held))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::Held;
    use crate::record::Kept;

    #[test]
    fn a_minute_has_the_mean_and_the_most_of_its_frames() {
        let mut day = Day::of("web".into());
        for n in 0..36 {
            // gone in the second minute, and twice as busy in every other frame
            let share = [0.1, 0.2][n % 2];
            let held = Held { ram: 100 + n as u64, swapped: 0 };
            let web = Kept {
                name: "web".into(),
                share,
                held,
                count: 1,
                parts: vec![share],
                traffic: None,
            };
            let loads = if (12..24).contains(&n) { vec![] } else { vec![web] };
            day.take(&Frame { at: 600.0 + n as f64 * 5.0, loads, ..Frame::default() });
        }
        let told: Vec<_> = day.minutes.iter().map(|m| (m.at, m.there, m.held)).collect();
        assert_eq!(told, [(600.0, true, 111.0), (660.0, false, 0.0), (720.0, true, 135.0)]);
        let first = day.minutes[0];
        assert!((first.beats - 19.5).abs() < 0.01 && (first.most - 26.0).abs() < 0.01, "{first:?}");
        assert!((day.usual().unwrap() - 19.5).abs() < 0.01, "only while it ran");
        assert_eq!(day.largest().unwrap().at, 720.0);
    }
}
