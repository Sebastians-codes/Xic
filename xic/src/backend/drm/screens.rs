//! Which monitor numbers the displays have as they come and go. Pure.
//!
//! A display keeps its number for as long as it is there, and a new one
//! takes the lowest that is free: number 0, the backend's own monitor, goes
//! to the first there is, the built-in panel, as they are listed first. Once
//! that one goes, the number stands empty until another comes. Moving one
//! that stays there would have it set anew.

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
    /// The one at `found` is there already, as `number`, in another mode.
    Mode { number: u32, found: usize },
}

impl Key {
    /// Whether it is the same display on the same connector, in any mode.
    fn same(&self, other: &Key) -> bool {
        self.connector == other.connector && self.id == other.id
    }
}

/// What turns the displays `now`, by their numbers, into those `found`;
/// all removals first, then the changes of a mode.
pub fn changes(now: &[(u32, Key)], found: &[Key]) -> Vec<Change> {
    let stays = |key: &Key| found.iter().any(|f| f.same(key));
    let mut kept: Vec<(u32, &Key)> = now.iter().map(|(n, k)| (*n, k)).collect();
    kept.retain(|(_, key)| stays(key));
    let fresh = |key: &&Key| kept.iter().all(|(_, k)| !k.same(key));
    let added: Vec<usize> = (0..found.len()).filter(|&i| fresh(&&found[i])).collect();
    let gone = now.iter().filter(|(_, k)| !stays(k)).map(|n| n.0);
    let mut taken: Vec<u32> = kept.iter().map(|k| k.0).collect();
    let mut changes: Vec<Change> = gone.map(Change::Remove).collect();
    let moded = |&(number, key): &(u32, &Key)| {
        let found = found
            .iter()
            .position(|f| f.same(key) && f.mode != key.mode)?;
        Some(Change::Mode { number, found })
    };
    changes.extend(kept.iter().filter_map(moded));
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

    fn mode_of(number: u32, found: usize) -> Change {
        Change::Mode { number, found }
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
    fn a_display_in_another_mode_stays_and_one_that_is_another_comes_anew() {
        let (panel, beside) = (key(1), key(2));
        let now = [(0, panel.clone()), (1, beside.clone())];
        let mut faster = beside.clone();
        faster.mode.vrefresh = 144;
        let found = [panel.clone(), faster.clone()];
        assert_eq!(changes(&now, &found), [mode_of(1, 1)]);
        let mut other = beside.clone();
        other.id = key(3).id;
        assert_eq!(changes(&now, &[panel, other]), [Remove(1), add(1, 1)]);
        // Left alone it keeps its number.
        assert_eq!(changes(&now, &[faster]), [Remove(0), mode_of(1, 0)]);
    }

    #[test]
    fn one_that_stays_is_left_alone_when_number_0_goes() {
        let now = [(0, key(1)), (1, key(2)), (2, key(3))];
        // Nothing but the removal: the others are not set anew.
        assert_eq!(changes(&now, &[key(3), key(2)]), [Remove(0)]);
        // The number stands empty until a display comes, and is its then.
        let now = [(1, key(2)), (2, key(3))];
        let found = [key(3), key(2), key(1)];
        assert_eq!(changes(&now, &found[..2]), []);
        assert_eq!(changes(&now, &found), [add(0, 2)]);
        // One that comes as it goes takes it at once.
        let now = [(0, key(1)), (1, key(2))];
        assert_eq!(changes(&now, &[key(3), key(2)]), [Remove(0), add(0, 0)]);
    }

    #[test]
    fn rejects_nothing_found_as_anything_but_removals() {
        let now = [(0, key(1)), (1, key(2))];
        assert_eq!(changes(&now, &[]), [Remove(0), Remove(1)]);
        assert_eq!(changes(&[], &[]), []);
    }
}
