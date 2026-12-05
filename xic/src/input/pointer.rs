//! A pointer's motion: accelerated by how fast it moves, then where that
//! leaves it on the monitor. Pure: the time is the events'.

use std::time::Duration;

use layout::{Point, Size};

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

/// Where the pointer is on the monitor, to the fraction of a pixel.
#[derive(Debug, Clone, Default)]
pub struct Place {
    at: [f64; 2],
    size: Size,
}

impl Place {
    /// The monitor is this large; the pointer starts in its middle.
    pub fn set_size(&mut self, size: Size) {
        let first = self.size == Size::default();
        self.size = size;
        if first {
            self.at = [f64::from(size.w) / 2.0, f64::from(size.h) / 2.0];
        }
        self.at = self.clamped(self.at);
    }

    /// The pointer is where something put it.
    pub fn put(&mut self, at: Point) {
        self.at = self.clamped([f64::from(at.x), f64::from(at.y)]);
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
        self.at = self.clamped([self.at[0] + by[0], self.at[1] + by[1]]);
        Some(self.at()).filter(|&at| at != before)
    }

    fn clamped(&self, at: [f64; 2]) -> [f64; 2] {
        // Within the last pixel: the right and bottom edges are outside.
        let most = |length: i32| (f64::from(length) - 1e-6).max(0.0);
        [
            at[0].clamp(0.0, most(self.size.w)),
            at[1].clamp(0.0, most(self.size.h)),
        ]
    }
}

#[cfg(test)]
mod tests;
