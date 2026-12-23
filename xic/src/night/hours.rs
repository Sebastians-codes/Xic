//! The hours the night light is on: two times of the local day. Pure.

use std::fmt;

/// Minutes in a day.
const DAY: u16 = 24 * 60;

/// From one minute of the day until another, over midnight if that comes
/// first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hours {
    from: u16,
    until: u16,
}

/// The minute of the day `text` names, as `21:30`.
fn minute(text: &str) -> Option<u16> {
    let (hour, minute) = text.split_once(':')?;
    let two = |s: &str, below: u16| {
        let digits = (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        s.parse().ok().filter(|&n: &u16| digits && n < below)
    };
    Some(two(hour, 24)? * 60 + two(minute, 60).filter(|_| minute.len() == 2)?)
}

impl Hours {
    /// `None` for two times that are the same, or none of a day's.
    pub const fn new(from: u16, until: u16) -> Option<Self> {
        match from != until && from < DAY && until < DAY {
            true => Some(Hours { from, until }),
            false => None,
        }
    }

    /// Reads `21:00-07:00`.
    pub fn read(text: &str) -> Option<Self> {
        let (from, until) = text.split_once('-')?;
        Hours::new(minute(from.trim())?, minute(until.trim())?)
    }

    /// Whether `minute` of the day is among them.
    pub fn contain(&self, minute: u16) -> bool {
        match self.from < self.until {
            true => (self.from..self.until).contains(&minute),
            false => minute >= self.from || minute < self.until,
        }
    }

    /// The minute of the day they next begin or end, after `minute`.
    pub fn next(&self, minute: u16) -> u16 {
        match self.contain(minute) {
            true => self.until,
            false => self.from,
        }
    }
}

impl fmt::Display for Hours {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ((a, b), (c, d)) = (
            (self.from / 60, self.from % 60),
            (self.until / 60, self.until % 60),
        );
        write!(f, "{a:02}:{b:02}-{c:02}:{d:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_two_times_and_shows_them_as_read() {
        for (text, shown) in [
            ("21:00-07:00", "21:00-07:00"),
            ("7:05 - 23:59", "07:05-23:59"),
            ("00:00-6:30", "00:00-06:30"),
        ] {
            assert_eq!(Hours::read(text).unwrap().to_string(), shown);
        }
    }

    #[test]
    fn rejects_what_is_no_two_times_of_a_day() {
        for text in [
            "",
            "21:00",
            "24:00-07:00",
            "21:60-07:00",
            "21:0-07:00",
            "21-07",
            "+1:00-07:00",
            "07:00-07:00",
            "21:00-07:00-08:00",
            "a:00-07:00",
            "021:00-07:00",
        ] {
            assert_eq!(Hours::read(text), None, "{text:?}");
        }
    }

    #[test]
    fn hours_over_midnight_hold_both_sides_of_it() {
        let night = Hours::read("21:00-07:00").unwrap();
        let held = |h: u16, m: u16| night.contain(h * 60 + m);
        assert!(held(21, 0) && held(23, 59) && held(0, 0) && held(6, 59));
        assert!(!held(7, 0) && !held(12, 0) && !held(20, 59));
        let day = Hours::read("09:00-17:00").unwrap();
        assert!(day.contain(9 * 60) && !day.contain(17 * 60) && !day.contain(0));
    }

    #[test]
    fn the_next_edge_is_where_what_holds_now_ends() {
        let night = Hours::read("21:00-07:00").unwrap();
        for (now, next) in [(12, 21), (21, 7), (3, 7), (7, 21)] {
            assert_eq!(night.next(now * 60), next * 60, "at {now}");
        }
    }
}
