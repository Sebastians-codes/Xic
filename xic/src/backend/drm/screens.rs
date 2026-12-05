//! Which monitor numbers the displays have as they come and go. Pure.
//!
//! Number 0, the backend's own monitor, goes to the first display there is:
//! the built-in panel, as they are listed first. While any display is there,
//! one of them has it.

use layout::MonitorId;

use super::uapi::ModeInfo;

/// What makes a display the same one as before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub connector: u32,
    pub mode: ModeInfo,
    pub id: MonitorId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The display of this number is gone.
    Remove(u32),
    /// The one at `found` is there from now on, as `number`.
    Add { number: u32, found: usize },
}

/// What turns the displays `now`, by their numbers, into those `found`;
/// all removals first.
pub fn changes(now: &[(u32, Key)], found: &[Key]) -> Vec<Change> {
    let stays = |key: &Key| found.contains(key);
    let mut kept: Vec<(u32, &Key)> = now.iter().map(|(n, k)| (*n, k)).collect();
    kept.retain(|(_, key)| stays(key));
    let fresh = |key: &&Key| kept.iter().all(|(_, k)| k != key);
    let mut added: Vec<usize> = (0..found.len()).filter(|&i| fresh(&&found[i])).collect();
    let mut gone: Vec<u32> = now.iter().filter(|(_, k)| !stays(k)).map(|n| n.0).collect();
    // With nobody on number 0 and nobody new for it, one that stays moves
    // there.
    if added.is_empty() && kept.iter().all(|k| k.0 != 0) {
        let first = (0..found.len()).find_map(|i| {
            let at = kept.iter().position(|k| k.1 == &found[i])?;
            Some((at, i))
        });
        if let Some((at, i)) = first {
            gone.push(kept.remove(at).0);
            added.push(i);
        }
    }
    let mut taken: Vec<u32> = kept.iter().map(|k| k.0).collect();
    let mut changes: Vec<Change> = gone.into_iter().map(Change::Remove).collect();
    for found in added {
        let mut number = 0;
        while taken.contains(&number) {
            number += 1;
        }
        taken.push(number);
        changes.push(Change::Add { number, found });
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use Change::{Add, Remove};

    fn key(connector: u32) -> Key {
        Key {
            connector,
            mode: ModeInfo::default(),
            id: MonitorId::new("make", "model", &connector.to_string()),
        }
    }

    fn add(number: u32, found: usize) -> Change {
        Add { number, found }
    }

    #[test]
    fn accepts_the_first_displays_in_order_and_a_second_one_coming_and_going() {
        let (panel, beside) = (key(1), key(2));
        let both = [panel.clone(), beside.clone()];
        assert_eq!(changes(&[], &both), [add(0, 0), add(1, 1)]);
        let now = [(0, panel.clone()), (1, beside.clone())];
        assert_eq!(changes(&now, &both), []);
        assert_eq!(changes(&now, &both[..1]), [Remove(1)]);
        assert_eq!(changes(&now[..1], &both), [add(1, 1)]);
    }

    #[test]
    fn a_display_that_changed_its_mode_or_who_it_is_comes_anew() {
        let (panel, beside) = (key(1), key(2));
        let now = [(0, panel.clone()), (1, beside.clone())];
        let mut other = beside.clone();
        other.mode.vrefresh = 144;
        assert_eq!(changes(&now, &[panel, other]), [Remove(1), add(1, 1)]);
    }

    #[test]
    fn one_that_stays_takes_number_0_when_its_display_goes() {
        let now = [(0, key(1)), (1, key(2))];
        assert_eq!(changes(&now, &[key(2)]), [Remove(0), Remove(1), add(0, 0)]);
        // A new one takes it, and the other stays as it is.
        let found = [key(3), key(2)];
        assert_eq!(changes(&now, &found), [Remove(0), add(0, 0)]);
    }

    #[test]
    fn rejects_nothing_found_as_anything_but_removals() {
        let now = [(0, key(1)), (1, key(2))];
        assert_eq!(changes(&now, &[]), [Remove(0), Remove(1)]);
        assert_eq!(changes(&[], &[]), []);
    }
}
