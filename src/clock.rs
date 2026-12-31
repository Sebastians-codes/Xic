//! What the clock on the wall shows at a moment, by the system's file of the time zone
//! (tzfile(5)).

use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    /// From when on, in seconds since 1970, the clock is so many seconds ahead.
    changes: Vec<(i64, i64)>,
    before: i64,
    /// What holds after the last of them.
    rule: Option<Rule>,
}

/// Summer and winter time, for all years to come.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rule {
    winter: i64,
    summer: Option<Summer>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Summer {
    ahead: i64,
    from: Turn,
    to: Turn,
}

/// The `week`th `day` of a month, the last one for 5, and how many seconds into it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    month: i64,
    week: i64,
    day: i64,
    seconds: i64,
}

/// A moment as the clock and the calendar show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Days since the first of January 1970.
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

const DAY: i64 = 24 * 3600;

impl Zone {
    /// The system's own; the world's time where it has none.
    pub fn here() -> Self {
        Self::read(Path::new("/etc/localtime"))
    }

    fn read(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|bytes| Self::of(&bytes)).unwrap_or_default()
    }

    fn of(bytes: &[u8]) -> Option<Self> {
        // the first part has times of four bytes, for programs of old
        let first = Counts::of(bytes)?;
        let rest = bytes.get(44 + first.size(4)..)?;
        let counts = Counts::of(rest)?;
        let data = rest.get(44..44 + counts.size(8))?;
        let (times, data) = data.split_at(counts.times * 8);
        let (kinds, data) = data.split_at(counts.times);
        let ahead = |kind: usize| {
            let kind = data.get(kind * 6..kind * 6 + 4)?;
            Some(i64::from(i32::from_be_bytes(kind.try_into().ok()?)))
        };
        let changes = times.as_chunks().0.iter().zip(kinds);
        let changes = changes
            .map(|(time, kind)| Some((i64::from_be_bytes(*time), ahead(usize::from(*kind))?)));
        let footer = rest.get(44 + counts.size(8)..)?;
        let rule = std::str::from_utf8(footer).ok().and_then(|text| Rule::of(text.trim()));
        Some(Self { changes: changes.collect::<Option<_>>()?, before: ahead(0)?, rule })
    }

    /// How many seconds the clock is ahead of the world's time.
    fn ahead(&self, at: i64) -> i64 {
        let after = self.changes.partition_point(|(from, _)| *from <= at);
        match self.rule {
            Some(rule) if after == self.changes.len() => rule.ahead(at),
            _ if after == 0 => self.before,
            _ => self.changes[after - 1].1,
        }
    }

    pub fn show(&self, at: f64) -> Shown {
        let local = self.local(at) as i64;
        let of_day = local.rem_euclid(DAY);
        Shown {
            day: local.div_euclid(DAY),
            hour: of_day / 3600,
            minute: of_day / 60 % 60,
            second: of_day % 60,
        }
    }

    /// The same count of seconds, but as if the clock were the world's: whole hours of it are
    /// whole hours on the wall.
    pub fn local(&self, at: f64) -> f64 {
        at + self.ahead(at.floor() as i64) as f64
    }
}

struct Counts {
    times: usize,
    kinds: usize,
    letters: usize,
    leaps: usize,
    standard: usize,
    world: usize,
}

impl Counts {
    fn of(bytes: &[u8]) -> Option<Self> {
        if !bytes.starts_with(b"TZif") {
            return None;
        }
        let number = |at: usize| {
            let four = bytes.get(20 + at * 4..24 + at * 4)?;
            Some(u32::from_be_bytes(four.try_into().ok()?) as usize)
        };
        let [world, standard, leaps] = [number(0)?, number(1)?, number(2)?];
        let [times, kinds, letters] = [number(3)?, number(4)?, number(5)?];
        Some(Self { times, kinds, letters, leaps, standard, world })
    }

    /// How long the part is, with so many bytes to a time.
    fn size(&self, time: usize) -> usize {
        let table = self.times * (time + 1) + self.kinds * 6 + self.letters;
        table + self.leaps * (time + 4) + self.standard + self.world
    }
}

impl Rule {
    /// `CET-1CEST,M3.5.0,M10.5.0/3`: names, how far behind the world's time each is, and when
    /// summer begins and ends.
    fn of(text: &str) -> Option<Self> {
        let (winter, rest) = named(text)?;
        let winter = -winter?;
        if rest.is_empty() {
            return Some(Self { winter, summer: None });
        }
        let (ahead, rest) = named(rest)?;
        let mut turns = rest.strip_prefix(',')?.split(',').map(Turn::of);
        let (from, to) = (turns.next()??, turns.next()??);
        let ahead = ahead.map_or(winter + 3600, |behind| -behind);
        Some(Self { winter, summer: Some(Summer { ahead, from, to }) })
    }

    fn ahead(self, at: i64) -> i64 {
        let Some(summer) = self.summer else { return self.winter };
        let year = year_of((at + self.winter).div_euclid(DAY));
        let from = summer.from.at(year) - self.winter;
        let to = summer.to.at(year) - summer.ahead;
        let is_summer =
            if from < to { (from..to).contains(&at) } else { !(to..from).contains(&at) };
        if is_summer { summer.ahead } else { self.winter }
    }
}

/// A name and the time after it, if there is one, and the rest.
fn named(text: &str) -> Option<(Option<i64>, &str)> {
    let end = match text.strip_prefix('<') {
        Some(_) => text.find('>')? + 1,
        None => text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len()),
    };
    let rest = text.get(end..).filter(|_| end > 0)?;
    let end = rest.find(|c: char| !(c.is_ascii_digit() || "+-:".contains(c)));
    let (time, rest) = rest.split_at(end.unwrap_or(rest.len()));
    Some((if time.is_empty() { None } else { Some(seconds(time)?) }, rest))
}

/// `-3:30` in seconds.
fn seconds(time: &str) -> Option<i64> {
    let (sign, time) = match time.strip_prefix('-') {
        Some(time) => (-1, time),
        None => (1, time.strip_prefix('+').unwrap_or(time)),
    };
    let mut all = 0;
    for (part, unit) in time.split(':').zip([3600, 60, 1]) {
        all += part.parse::<i64>().ok()? * unit;
    }
    Some(sign * all)
}

impl Turn {
    fn of(text: &str) -> Option<Self> {
        let (day, time) = text.split_once('/').unwrap_or((text, "2"));
        let mut parts = day.strip_prefix('M')?.split('.').map(|part| part.parse().ok());
        let (month, week, day) = (parts.next()??, parts.next()??, parts.next()??);
        Some(Self { month, week, day, seconds: seconds(time)? })
    }

    /// In seconds since 1970, by the clock that holds until then.
    fn at(self, year: i64) -> i64 {
        let first = days(year, self.month);
        let next = if self.month == 12 { days(year + 1, 1) } else { days(year, self.month + 1) };
        // the first of January 1970 was a Thursday, and Sunday is 0
        let off = (self.day - (first + 4)).rem_euclid(7);
        let mut day = first + off + (self.week - 1) * 7;
        while day >= next {
            day -= 7;
        }
        day * DAY + self.seconds
    }
}

/// Days from 1970 to the first of a month. A year that begins in March has its odd day last.
fn days(year: i64, month: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5;
    year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + of_year
        - 719_468
}

fn year_of(day: i64) -> i64 {
    let mut year = 1970 + day.div_euclid(366);
    while days(year + 1, 1) <= day {
        year += 1;
    }
    year
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(zone: &Zone, at: i64) -> [i64; 4] {
        let Shown { day, hour, minute, second } = zone.show(at as f64);
        [day, hour, minute, second]
    }

    /// A file with these changes and this footer, as zic writes it.
    fn file(changes: &[(i64, u8)], kinds: &[i32], footer: &str) -> Vec<u8> {
        let head = |times: u32, kinds: u32| {
            let mut head = b"TZif2".to_vec();
            head.extend([0; 15]);
            [0, 0, 0, times, kinds, 1].iter().for_each(|n: &u32| head.extend(n.to_be_bytes()));
            head
        };
        // a first part with one change in it, which is to be passed over
        let mut all = head(1, 1);
        all.extend([9; 4 + 1 + 6 + 1]);
        all.extend(head(changes.len() as u32, kinds.len() as u32));
        changes.iter().for_each(|(time, _)| all.extend(time.to_be_bytes()));
        all.extend(changes.iter().map(|(_, kind)| kind));
        kinds.iter().for_each(|ahead| {
            all.extend(ahead.to_be_bytes());
            all.extend([0, 0]);
        });
        all.push(0);
        all.extend(format!("\n{footer}\n").bytes());
        all
    }

    #[test]
    fn summer_begins_and_ends_when_the_rule_says() {
        let zone = Zone::of(&file(&[(0, 0)], &[3600], "CET-1CEST,M3.5.0,M10.5.0/3")).unwrap();
        // 28 March and 31 October 2027, both the last Sunday
        assert_eq!(at(&zone, 1_806_195_599)[1..], [1, 59, 59]);
        assert_eq!(at(&zone, 1_806_195_600)[1..], [3, 0, 0]);
        assert_eq!(at(&zone, 1_824_944_399)[1..], [2, 59, 59]);
        assert_eq!(at(&zone, 1_824_944_400)[1..], [2, 0, 0]);
        // south of the line summer goes over the new year
        let zone = Zone::of(&file(&[], &[0], "AEST-10AEDT,M10.1.0,M4.1.0/3")).unwrap();
        assert_eq!(at(&zone, 1_798_761_600)[1..], [11, 0, 0], "January");
        assert_eq!(at(&zone, 1_814_400_000)[1..], [10, 0, 0], "July");
    }

    #[test]
    fn what_the_file_lists_goes_before_the_rule() {
        let zone = Zone::of(&file(&[(1000, 1), (5000, 0)], &[0, 7200], "<+0530>-5:30")).unwrap();
        assert_eq!(at(&zone, 999), [0, 0, 16, 39]);
        assert_eq!(at(&zone, 1000), [0, 2, 16, 40]);
        assert_eq!(at(&zone, 5000), [0, 6, 53, 20], "after the last one the rule holds");
        assert_eq!(at(&zone, 86_400 * 3), [3, 5, 30, 0]);
    }

    #[test]
    fn no_file_or_a_broken_one_is_the_worlds_time() {
        let whole = file(&[(1000, 1), (5000, 0)], &[0, 7200], "UTC0");
        (0..whole.len()).for_each(|end| _ = Zone::of(&whole[..end]));
        assert_eq!(Zone::read(Path::new("/nowhere")), Zone::default());
        assert_eq!(at(&Zone::default(), 86_399), [0, 23, 59, 59]);
        assert_eq!(at(&Zone::default(), -1), [-1, 23, 59, 59]);
    }
}
