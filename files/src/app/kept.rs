//! What is kept of pictures out of view, so that going back finds them there.

use std::collections::HashMap;
use std::path::PathBuf;

/// The most that is kept.
pub struct Most {
    pub count: usize,
    pub bytes: usize,
}

/// Drops those out of view the longest while there are more than `most`; never one in view,
/// which can be more and would be asked for again at every frame. `about` tells when one was
/// last in view, and its bytes; `now` is when those in view are.
pub fn trim<T>(
    held: &mut HashMap<PathBuf, T>,
    now: u64,
    most: &Most,
    about: impl Fn(&T) -> (u64, usize),
) {
    let mut bytes: usize = held.values().map(|one| about(one).1).sum();
    if held.len() <= most.count && bytes <= most.bytes {
        return;
    }
    let all = held.iter().map(|(path, one)| (about(one), path));
    let mut away: Vec<_> =
        all.filter(|((seen, _), _)| *seen != now).map(|(one, path)| (one, path.clone())).collect();
    away.sort_unstable();
    for ((_, size), path) in away {
        if held.len() <= most.count && bytes <= most.bytes {
            break;
        }
        held.remove(&path);
        bytes -= size;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_out_of_view_the_longest_go_first_and_none_in_view() {
        let kept = |most: Most| {
            let all = [("old", 1, 10), ("in view", 3, 50), ("late", 2, 10)];
            let mut held: HashMap<PathBuf, (u64, usize)> =
                all.iter().map(|&(name, seen, size)| (name.into(), (seen, size))).collect();
            trim(&mut held, 3, &most, |&one| one);
            let mut left: Vec<_> =
                held.into_keys().map(|name| name.display().to_string()).collect();
            left.sort_unstable();
            left
        };
        assert_eq!(kept(Most { count: 3, bytes: 70 }), ["in view", "late", "old"]);
        assert_eq!(kept(Most { count: 3, bytes: 69 }), ["in view", "late"]);
        assert_eq!(kept(Most { count: 2, bytes: 70 }), ["in view", "late"]);
        assert_eq!(kept(Most { count: 0, bytes: 0 }), ["in view"]);
    }
}
