//! What a run of timed pictures looked like on screen: the pacing a display
//! gave them. Pure.

use std::fmt;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    /// Pictures a second asked for.
    pub rate: u32,
    pub shown: usize,
    pub discarded: usize,
    /// Shown pictures a second.
    pub shown_rate: f64,
    /// Time between one picture shown and the next.
    pub median: Duration,
    pub p95: Duration,
    pub widest: Duration,
    /// Gaps longer than one and a half pictures.
    pub late: usize,
    /// Hertz, as the display last told it.
    pub refresh: f64,
}

impl Report {
    /// Of pictures drawn `rate` times a second and shown at `times`, in the
    /// order shown.
    pub fn of(rate: u32, times: &[Duration], discarded: usize, refresh: u32) -> Self {
        let mut gaps: Vec<Duration> = times
            .windows(2)
            .map(|pair| pair[1].saturating_sub(pair[0]))
            .collect();
        gaps.sort_unstable();
        let at = |share: usize| {
            let index = (gaps.len() * share / 100).min(gaps.len().saturating_sub(1));
            gaps.get(index).copied().unwrap_or_default()
        };
        let span: Duration = gaps.iter().sum();
        let longest = Duration::from_secs(3) / (2 * rate.max(1));
        Report {
            rate,
            shown: times.len(),
            discarded,
            shown_rate: match span.is_zero() {
                true => 0.0,
                false => gaps.len() as f64 / span.as_secs_f64(),
            },
            median: at(50),
            p95: at(95),
            widest: at(100),
            late: gaps.iter().filter(|&&gap| gap > longest).count(),
            refresh: match refresh {
                0 => 0.0,
                nanoseconds => 1e9 / f64::from(nanoseconds),
            },
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        write!(
            f,
            "{} fps asked: {} shown at {:.1} fps, {} discarded; gaps median {:.1} ms, \
             p95 {:.1} ms, widest {:.1} ms, {} late; display {:.2} Hz",
            self.rate,
            self.shown,
            self.shown_rate,
            self.discarded,
            ms(self.median),
            ms(self.p95),
            ms(self.widest),
            self.late,
            self.refresh,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(milliseconds: &[u64]) -> Vec<Duration> {
        milliseconds
            .iter()
            .map(|&m| Duration::from_millis(m))
            .collect()
    }

    #[test]
    fn accepts_an_even_run_as_having_nothing_late() {
        let report = Report::of(50, &at(&[0, 20, 40, 60, 80]), 0, 5_000_000);
        assert_eq!((report.shown, report.late), (5, 0));
        assert!((report.shown_rate - 50.0).abs() < 0.01);
        assert_eq!(report.widest, Duration::from_millis(20));
        assert!((report.refresh - 200.0).abs() < 0.01);
    }

    #[test]
    fn rejects_a_gap_of_two_pictures_as_late() {
        let report = Report::of(50, &at(&[0, 20, 60, 80]), 1, 0);
        assert_eq!((report.late, report.discarded), (1, 1));
        assert_eq!(report.widest, Duration::from_millis(40));
        assert_eq!(report.median, Duration::from_millis(20));
    }

    #[test]
    fn a_run_with_nothing_shown_reports_zeros() {
        let report = Report::of(60, &[], 3, 0);
        assert_eq!((report.shown, report.late), (0, 0));
        assert_eq!(report.widest, Duration::ZERO);
    }
}
