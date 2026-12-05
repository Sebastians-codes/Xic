//! A pointer's motion: taken as the device counted it or accelerated by how
//! fast it moves, as its class of device has it, then where that leaves it
//! among the monitors. Pure: the time is the events'.

use std::time::Duration;

use layout::{Point, Rect, Size};

use crate::config::Profile;

/// Below this speed, in counts a millisecond, motion is as it came.
const SLOW: f64 = 0.4;
/// How much more each count a millisecond above that is worth.
const RISE: f64 = 0.6;
/// The most motion is multiplied by.
pub const MOST: f64 = 3.0;
/// Longer than this between two motions and the pointer is taken to have
/// stopped.
const STOPPED: Duration = Duration::from_millis(200);
/// How much of the speed measured last is kept in the next.
const SMOOTHING: f64 = 0.5;

/// How fast the pointer moves, and what that makes of its motion.
#[derive(Debug, Clone)]
pub struct Accel {
    /// From -1 (half as fast) to 1 (half again as fast).
    speed: f64,
    last: Option<Duration>,
    /// Counts a millisecond.
    velocity: f64,
}

impl Accel {
    pub fn new(speed: f64) -> Self {
        Accel {
            speed: speed.clamp(-1.0, 1.0),
            last: None,
            velocity: 0.0,
        }
    }

    /// Motion of `by` counts at `time`, accelerated.
    pub fn motion(&mut self, by: [f64; 2], time: Duration) -> [f64; 2] {
        let distance = by[0].hypot(by[1]);
        let since = self.last.map(|last| time.saturating_sub(last));
        self.last = Some(time);
        self.velocity = match since {
            Some(since) if since < STOPPED => {
                let ms = since.as_secs_f64() * 1000.0;
                let now = distance / ms.max(1.0);
                SMOOTHING * self.velocity + (1.0 - SMOOTHING) * now
            }
            _ => 0.0,
        };
        let factor = self.factor() * (1.0 + self.speed / 2.0);
        by.map(|v| v * factor)
    }

    fn factor(&self) -> f64 {
        (1.0 + (self.velocity - SLOW).max(0.0) * RISE).min(MOST)
    }
}

/// One class of device's motion, by its profile.
#[derive(Debug, Clone)]
pub struct Mover {
    accel: Accel,
    /// The factor of a flat profile.
    flat: Option<f64>,
    /// What of the motion told so far was too fine for 24.8 to carry.
    rest: [f64; 2],
}

impl Mover {
    pub fn new(profile: Profile) -> Self {
        let (flat, speed) = match profile {
            Profile::Flat(factor) => (Some(factor), 0.0),
            Profile::Adaptive(speed) => (None, speed),
        };
        Mover {
            accel: Accel::new(speed),
            flat,
            rest: [0.0; 2],
        }
    }

    /// What motion of `by` counts at `time` moves the pointer, in pixels.
    pub fn motion(&mut self, by: [f64; 2], time: Duration) -> [f64; 2] {
        match self.flat {
            Some(factor) => by.map(|v| v * factor),
            None => self.accel.motion(by, time),
        }
    }

    /// `pixels` in 24.8, what is left over going with the next: however many
    /// small motions are told, they add up to what the device moved.
    pub fn fixed(&mut self, pixels: [f64; 2]) -> [i32; 2] {
        let mut told = [0; 2];
        for (at, rest) in self.rest.iter_mut().enumerate() {
            let whole = pixels[at] * 256.0 + *rest;
            let carried = whole.round();
            *rest = whole - carried;
            told[at] = carried as i32;
        }
        told
    }
}

/// Where the pointer is among the monitors, to the fraction of a pixel.
#[derive(Debug, Clone, Default)]
pub struct Place {
    at: [f64; 2],
    areas: Vec<Rect>,
}

impl Place {
    /// There is one monitor, this large, at the corner.
    pub fn set_size(&mut self, size: Size) {
        self.set_areas([Rect::new(0, 0, size.w, size.h)].into_iter());
    }

    /// The monitors lie here from now on; the pointer starts in the middle
    /// of the first.
    pub fn set_areas(&mut self, areas: impl Iterator<Item = Rect>) {
        let first = self.areas.is_empty();
        self.areas.clear();
        self.areas
            .extend(areas.filter(|a| a.size.w > 0 && a.size.h > 0));
        if let Some(area) = self.areas.first().filter(|_| first) {
            let middle = |from: i32, length: i32| f64::from(from) + f64::from(length) / 2.0;
            self.at = [
                middle(area.loc.x, area.size.w),
                middle(area.loc.y, area.size.h),
            ];
        }
        self.at = self.held(self.at);
    }

    /// The pointer is where something put it.
    pub fn put(&mut self, at: Point) {
        // Where it is already, to the fraction.
        if at != self.at() {
            self.at = self.held([f64::from(at.x), f64::from(at.y)]);
        }
    }

    pub fn at(&self) -> Point {
        Point {
            x: self.at[0].floor() as i32,
            y: self.at[1].floor() as i32,
        }
    }

    /// Moves it by `by` pixels; where it is if that is another pixel.
    pub fn move_by(&mut self, by: [f64; 2]) -> Option<Point> {
        let before = self.at();
        self.at = self.held([self.at[0] + by[0], self.at[1] + by[1]]);
        Some(self.at()).filter(|&at| at != before)
    }

    /// `at` if a monitor is there; else the nearest to it on the monitor the
    /// pointer is on, or on the first.
    fn held(&self, at: [f64; 2]) -> [f64; 2] {
        if self.areas.iter().any(|&a| within(a, at) == at) {
            return at;
        }
        let on = self.areas.iter().find(|&&a| within(a, self.at) == self.at);
        on.or(self.areas.first()).map_or(at, |&a| within(a, at))
    }
}

/// The nearest to `at` within `area`.
fn within(area: Rect, at: [f64; 2]) -> [f64; 2] {
    // Within the last pixel: the right and bottom edges are outside.
    let held = |v: f64, from: i32, length: i32| {
        let from = f64::from(from);
        v.clamp(from, (from + f64::from(length) - 1e-6).max(from))
    };
    [
        held(at[0], area.loc.x, area.size.w),
        held(at[1], area.loc.y, area.size.h),
    ]
}

#[cfg(test)]
mod tests;
