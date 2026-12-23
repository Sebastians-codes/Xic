//! What a composed frame costs in CPU: the desktop is driven with keys and
//! frames as the nested window would be, and each frame is composed and drawn
//! by a `Painter`. Sending it to the host is not counted. Run by the
//! `xic-bench` tool, not by the test suite.

use std::fmt;
use std::time::Duration;

use layout::{Rect, Size};

use crate::backend::Event;
use crate::desktop::settings::Change;
use crate::desktop::{Desktop, Options};
use crate::input::bindings::key;
use crate::render::cpu::{self, Canvas, NoPixels};
use crate::render::scene::Scene;

/// The most CPU time a composed frame may take (PLAN.md).
pub const BUDGET: Duration = Duration::from_micros(500);

/// The refresh of the panel xic is for, 165 Hz.
const REFRESH: Duration = Duration::from_micros(6060);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub frames: usize,
    pub mean: Duration,
    pub median: Duration,
    pub p95: Duration,
    pub worst: Duration,
}

/// Sorts the samples and sums them up; `None` without any.
pub fn stats(samples: &mut [Duration]) -> Option<Stats> {
    samples.sort_unstable();
    let count = u32::try_from(samples.len()).ok().filter(|&n| n > 0)?;
    // The sample that `percent` of all are at or below.
    let at = |percent: usize| samples[(samples.len() * percent).div_ceil(100).max(1) - 1];
    Some(Stats {
        frames: samples.len(),
        mean: samples.iter().sum::<Duration>() / count,
        median: at(50),
        p95: at(95),
        worst: at(100),
    })
}

impl fmt::Display for Stats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = if self.p95 <= BUDGET { "within" } else { "OVER" };
        write!(
            f,
            "{} frames, mean {} µs, median {} µs, p95 {} µs, worst {} µs: {verdict} {} µs",
            self.frames,
            self.mean.as_micros(),
            self.median.as_micros(),
            self.p95.as_micros(),
            self.worst.as_micros(),
            BUDGET.as_micros()
        )
    }
}

/// Whatever draws the frames being measured.
pub trait Painter {
    /// The CPU work of one frame; how many pixels it redraws.
    fn paint(&mut self, scene: &Scene) -> u64;

    /// Waits for the frame to be done, outside the CPU measurement, and says
    /// what it took elsewhere, if the painter knows.
    fn finish(&mut self) -> Option<Duration> {
        None
    }
}

/// The CPU renderer into two buffers, each redrawn from what it holds.
#[derive(Default)]
pub struct CpuPainter {
    buffers: [(Vec<u32>, Option<Scene>); 2],
    areas: Vec<Rect>,
    next: usize,
}

impl Painter for CpuPainter {
    fn paint(&mut self, scene: &Scene) -> u64 {
        let (pixels, holds) = &mut self.buffers[self.next];
        let size = scene.size;
        pixels.resize(size.w.max(0) as usize * size.h.max(0) as usize, 0);
        cpu::damage(holds.as_ref(), scene, &mut self.areas);
        Canvas { pixels, size }.draw(scene, &self.areas, &mut NoPixels);
        holds.get_or_insert_default().copy_from(scene);
        self.next = 1 - self.next;
        let area = |r: &Rect| r.size.w as u64 * r.size.h as u64;
        self.areas.iter().map(area).sum()
    }
}

/// The desktop being driven and who draws it.
struct Screen<'p, P: Painter> {
    desktop: Desktop,
    painter: &'p mut P,
    scene: Scene,
    now: Duration,
}

impl<'p, P: Painter> Screen<'p, P> {
    fn new(size: Size, demo: u32, painter: &'p mut P) -> Self {
        let options = Options {
            demo,
            alt_is_mod: false,
        };
        let mut screen = Screen {
            desktop: Desktop::new(options),
            painter,
            scene: Scene::default(),
            now: Duration::ZERO,
        };
        // Motion is what is measured, as xic runs.
        screen.desktop.change(Change::Animations(true));
        screen.send(Event::Resized(size));
        screen
    }

    fn send(&mut self, event: Event) {
        self.desktop.handle(event, self.now);
    }

    /// A key with these modifiers held (xkb's mask).
    fn press(&mut self, (held, code): (u32, u32)) {
        self.send(Event::Modifiers(held));
        for pressed in [true, false] {
            self.send(Event::Key { code, pressed });
        }
    }

    /// The frame an input leads to, and those of the motion it starts.
    fn frames(&mut self, clock: &mut impl FnMut() -> Duration, samples: &mut Samples) {
        loop {
            let before = clock();
            self.desktop.compose(&mut self.scene, |_, _, _, _| {});
            let redrawn = self.painter.paint(&self.scene);
            samples.times.push(clock().saturating_sub(before));
            samples.pixels += redrawn;
            samples.elsewhere.extend(self.painter.finish());
            if !self.desktop.animating() {
                return;
            }
            self.now += REFRESH;
            self.send(Event::Frame);
        }
    }
}

#[derive(Default)]
struct Samples {
    times: Vec<Duration>,
    /// What the painter measured itself (the GPU's time).
    elsewhere: Vec<Duration>,
    pixels: u64,
}

/// What one scenario cost.
#[derive(Clone, Copy, Debug)]
pub struct Measured {
    pub name: &'static str,
    /// CPU time per frame.
    pub stats: Stats,
    /// Time per frame the painter reports, the GPU's.
    pub gpu: Option<Stats>,
    /// Redrawn per frame, on average.
    pub pixels: u64,
}

impl fmt::Display for Measured {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let share = self.pixels as f64 / 1e6;
        write!(
            f,
            "{}: {share:.2} Mpx redrawn, CPU {}",
            self.name, self.stats
        )?;
        if let Some(gpu) = self.gpu {
            let us = |d: Duration| d.as_micros();
            write!(f, "; GPU mean {} µs, p95 {} µs", us(gpu.mean), us(gpu.p95))?;
        }
        Ok(())
    }
}

/// Mod, and Mod with Shift.
const MOD: u32 = 0x40;
const SHIFT: u32 = 0x41;

/// One kind of frame to measure: the keys pressed in turn, with the
/// modifiers held. None comes back to the picture of two frames before,
/// which the other buffer would still hold and nothing would need drawing.
const SCENARIOS: [(&str, &[(u32, u32)]); 6] = [
    (
        "scrolling the strip",
        &[
            (MOD, key::H),
            (MOD, key::H),
            (MOD, key::H),
            (MOD, key::H),
            (MOD, key::L),
            (MOD, key::L),
            (MOD, key::L),
            (MOD, key::L),
        ],
    ),
    ("cycling a column's width", &[(MOD, key::R)]),
    (
        "switching between three workspaces",
        &[
            (MOD, key::DIGIT_1 + 1),
            (MOD, key::DIGIT_1 + 2),
            (MOD, key::DIGIT_1),
        ],
    ),
    ("moving a column", &[(SHIFT, key::COMMA), (SHIFT, key::DOT)]),
    (
        "opening and closing a window",
        &[(MOD, key::ENTER), (MOD, key::Q)],
    ),
    (
        "opening and closing the overview",
        &[(MOD, key::TAB), (MOD, key::TAB)],
    ),
];

/// SPEC.md's look: what measuring with effects switches on.
const EFFECTS: [Change; 6] = [
    Change::CornerRadius(20),
    Change::Shadow(true),
    Change::FocusRing(0x8f_b0e8),
    Change::FocusRingEnd(0xc4_a7e7),
    Change::ActiveOpacity(0.95),
    Change::InactiveOpacity(0.9),
];

/// Runs every scenario `rounds` times on a monitor of `size` with `demo`
/// windows, rounded and seen through if `effects`, drawn by `painter`.
/// `clock` is the CPU time used so far.
pub fn run<P: Painter>(
    size: Size,
    demo: u32,
    effects: bool,
    rounds: usize,
    painter: &mut P,
    mut clock: impl FnMut() -> Duration,
) -> Vec<Measured> {
    let measure = |(name, keys): (&'static str, &[(u32, u32)])| {
        let mut screen = Screen::new(size, demo, painter);
        for change in EFFECTS.into_iter().filter(|_| effects) {
            screen.desktop.change(change);
        }
        let mut samples = Samples::default();
        // Bring the windows to rest and both buffers up to date, unmeasured.
        screen.frames(&mut clock, &mut samples);
        screen.frames(&mut clock, &mut samples);
        samples = Samples::default();
        for _ in 0..rounds {
            for &code in keys {
                screen.press(code);
                screen.frames(&mut clock, &mut samples);
            }
        }
        let stats = stats(&mut samples.times)?;
        let pixels = samples.pixels / stats.frames as u64;
        Some(Measured {
            name,
            stats,
            gpu: self::stats(&mut samples.elsewhere),
            pixels,
        })
    };
    SCENARIOS.into_iter().filter_map(measure).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::scene::Content;

    fn us(n: u64) -> Duration {
        Duration::from_micros(n)
    }

    #[test]
    fn sums_up_samples() {
        let mut samples: Vec<_> = (1..=100).rev().map(us).collect();
        let stats = stats(&mut samples).unwrap();
        assert_eq!(
            (stats.frames, stats.mean),
            (100, Duration::from_nanos(50_500))
        );
        assert_eq!(
            (stats.median, stats.p95, stats.worst),
            (us(50), us(95), us(100))
        );
        let one = super::stats(&mut [us(7)]).unwrap();
        assert_eq!((one.median, one.p95, one.worst), (us(7), us(7), us(7)));
        assert_eq!(super::stats(&mut []), None);
    }

    #[test]
    fn accepts_a_p95_at_the_budget_and_rejects_one_over_it() {
        let line = |p95| stats(&mut [p95]).unwrap().to_string();
        assert!(line(BUDGET).contains("within 500 µs"));
        assert!(line(BUDGET + us(1)).contains("OVER 500 µs"));
    }

    #[test]
    fn every_scenario_composes_frames_each_timed_once() {
        let mut now = Duration::ZERO;
        // A clock on which every frame takes 100 µs.
        let clock = || {
            now += us(100);
            now
        };
        let mut painter = CpuPainter::default();
        let size = Size { w: 320, h: 200 };
        let found = run(size, 5, false, 4, &mut painter, clock);
        assert_eq!(found.len(), SCENARIOS.len());
        for measured in &found {
            let stats = measured.stats;
            assert_eq!((stats.mean, stats.worst), (us(100), us(100)));
            assert!(measured.pixels > 1000, "{measured}");
        }
        // Every motion takes many frames: scrolling, switching workspaces,
        // a column sliding, windows growing in and shrinking out.
        for measured in [&found[0], &found[2], &found[3], &found[4]] {
            assert!(measured.stats.frames > 100, "{measured}");
        }
    }

    #[test]
    fn effects_asked_for_are_in_the_frames_measured() {
        /// Counts the demo windows drawn, and those rounded and seen through.
        struct Looks(usize, usize);
        impl Painter for Looks {
            fn paint(&mut self, scene: &Scene) -> u64 {
                let windows = scene.elements.iter().filter(|e| {
                    matches!(e.content, Content::Fill)
                        && crate::config::DEMO_COLOURS.contains(&e.colour)
                });
                for window in windows {
                    // Rounded as asked, or less where drawn small.
                    let rounded = (1..=20).contains(&window.corner_radius);
                    let seen = rounded && window.opacity < 1.0;
                    self.0 += usize::from(seen);
                    self.1 += 1;
                }
                1
            }
        }
        for effects in [false, true] {
            let mut painter = Looks(0, 0);
            let size = Size { w: 320, h: 200 };
            run(size, 5, effects, 1, &mut painter, || Duration::ZERO);
            let wanted = if effects { painter.1 } else { 0 };
            assert!(painter.1 > 0);
            assert_eq!(painter.0, wanted, "effects {effects}");
        }
    }
}
