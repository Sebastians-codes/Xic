//! What the scale's setting takes.

use super::Change;
use crate::render::scale;

/// A scale for every monitor, or a connector and the scale of its monitor.
pub(super) fn read_scale(value: &str) -> Option<Change> {
    match value.split_once(' ') {
        Some((connector, own)) => {
            let own = monitor_scale(own.trim())?;
            Some(Change::ScaleOf(connector.to_owned(), own))
        }
        None => monitor_scale(value).map(Change::Scale),
    }
}

/// A scale to the nearest 120th.
fn monitor_scale(value: &str) -> Option<u32> {
    let asked: f64 = value.parse().ok()?;
    let steps = (asked * f64::from(scale::ONE)).round();
    let fits = (f64::from(scale::ONE)..=f64::from(scale::MOST)).contains(&steps);
    fits.then_some(steps as u32)
}
