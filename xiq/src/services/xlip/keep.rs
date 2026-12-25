//! Which clips the user's own rules let go of. Off until a rule is set. Pure.

use std::path::PathBuf;

const DAY: u64 = 86_400;

/// How long and how much is kept; `None`: no rule.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    pub days: Option<u32>,
    pub gigabytes: Option<u32>,
}

/// A clip, or a project of several.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub path: PathBuf,
    /// When it was saved, in seconds since 1970.
    pub saved: u64,
    pub bytes: u64,
    pub starred: bool,
    /// A project needs it.
    pub used: bool,
    /// It is one: not a video, but what is to be made of some.
    pub project: bool,
    /// It is of sound alone, which no rule is about.
    pub sound: bool,
}

/// Whether xic named it: `… 2026-12-24 09-05-07.mp4`, perhaps with a number.
/// Nothing else in the folder is ever deleted by a rule.
pub fn ours(name: &str) -> bool {
    let Some(name) = name.strip_suffix(".mp4") else { return false };
    let is = |word: &str, lengths: [usize; 3]| {
        let parts: Vec<&str> = word.split('-').collect();
        parts.len() == 3 && parts.iter().zip(lengths).all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_digit()))
    };
    let words: Vec<&str> = name.split(' ').collect();
    words.windows(2).any(|w| is(w[0], [4, 2, 2]) && is(w[1], [2, 2, 2]))
}

/// The clips to delete, oldest first: those too old, then as many as it takes
/// for the rest to fit. Starred ones count but stay, and so do those a project
/// is made of.
pub fn doomed(clips: &[Kept], rules: Rules, now: u64) -> Vec<PathBuf> {
    let named = |c: &Kept| c.path.file_name().is_some_and(|n| ours(&n.to_string_lossy()));
    let mut may: Vec<&Kept> = clips.iter().filter(|c| !c.starred && !c.used && !c.sound && named(c)).collect();
    may.sort_by_key(|c| c.saved);
    let mut total: u64 = clips.iter().map(|c| c.bytes).sum();
    let most = rules.gigabytes.map(|g| g as u64 * 1_000_000_000);
    let mut gone = Vec::new();
    for clip in may {
        let old = rules.days.is_some_and(|d| now.saturating_sub(clip.saved) >= d as u64 * DAY);
        if old || most.is_some_and(|most| total > most) {
            total -= clip.bytes;
            gone.push(clip.path.clone());
        }
    }
    gone
}

/// Days until the rule takes a clip: 0 today.
pub fn days_left(clip: &Kept, rules: Rules, now: u64) -> Option<u64> {
    let days = rules.days.filter(|_| !clip.starred && !clip.used && !clip.project && !clip.sound)?;
    Some((clip.saved + days as u64 * DAY).saturating_sub(now) / DAY)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 100 * DAY;
    const GB: u64 = 1_000_000_000;

    fn clip(n: u32, age: u64, gb: u64, starred: bool) -> Kept {
        let path = PathBuf::from(format!("/c/Game 2026-12-24 09-05-{n:02}.mp4"));
        Kept { path, saved: NOW - age * DAY, bytes: gb * GB, starred, ..Kept::default() }
    }

    fn numbers(clips: &[Kept], days: Option<u32>, gigabytes: Option<u32>) -> Vec<usize> {
        let gone = doomed(clips, Rules { days, gigabytes }, NOW);
        gone.iter().map(|g| clips.iter().position(|c| c.path == *g).unwrap()).collect()
    }

    #[test]
    fn without_a_rule_nothing_goes() {
        assert!(numbers(&[clip(0, 90, 500, false)], None, None).is_empty());
    }

    #[test]
    fn accepts_the_old_ones_on_their_day_and_never_a_star() {
        let clips = [clip(0, 14, 1, false), clip(1, 13, 1, false), clip(2, 90, 1, true)];
        assert_eq!(numbers(&clips, Some(14), None), [0]);
        assert_eq!(days_left(&clips[1], Rules { days: Some(14), gigabytes: None }, NOW), Some(1));
        assert_eq!(days_left(&clips[2], Rules { days: Some(14), gigabytes: None }, NOW), None);
    }

    #[test]
    fn too_much_lets_the_oldest_go_until_it_fits_and_no_more() {
        let clips = [clip(0, 1, 4, false), clip(1, 3, 4, false), clip(2, 2, 4, false), clip(3, 9, 4, true)];
        assert!(numbers(&clips, None, Some(16)).is_empty());
        assert_eq!(numbers(&clips, None, Some(12)), [1]);
        assert_eq!(numbers(&clips, None, Some(8)), [1, 2]);
        assert_eq!(numbers(&clips, None, Some(1)), [1, 2, 0]);
    }

    #[test]
    fn rejects_files_the_user_put_there() {
        assert!(ours("Overwatch 2026-12-24 09-05-07.mp4") && ours("My game 2 2026-12-24 09-05-07 2.mp4"));
        for name in ["holiday.mp4", "2026-12-24.mp4", "a 2026-12-24 09-05.mp4", "a 2026-12-24 09-05-07.mkv", "a 20x6-12-24 09-05-07.mp4"] {
            assert!(!ours(name), "{name}");
        }
        let mut clip = clip(0, 90, 1, false);
        clip.path = "/c/holiday.mp4".into();
        assert!(numbers(&[clip], Some(1), Some(0)).is_empty());
    }
}
