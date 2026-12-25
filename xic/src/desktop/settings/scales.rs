//! What the scale's setting takes.

use super::Change;
use crate::desktop::monitors::screens::read_scale as monitor_scale;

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
