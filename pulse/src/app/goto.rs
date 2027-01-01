//! Going to a time that is typed.

use crate::clock::Zone;

/// Letters that are of use in one.
const MOST: usize = 8;

/// What is typed, while it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Entry(String);

impl Entry {
    pub fn text(&self) -> &str {
        &self.0
    }

    /// Answers whether the letter belongs there.
    pub fn add(&mut self, letter: char) -> bool {
        let fits = letter.is_ascii_digit() || matches!(letter, ':' | '.');
        if fits && self.0.len() < MOST {
            self.0.push(if letter == '.' { ':' } else { letter });
        }
        fits
    }

    pub fn take_back(&mut self) {
        self.0.pop();
    }

    /// The last time the clock showed that, before `now`.
    pub fn moment(&self, zone: &Zone, now: f64) -> Option<f64> {
        const DAY: f64 = 24.0 * 3600.0;
        let second = f64::from(second(&self.0)?);
        let local = zone.local(now);
        let at = now - local.rem_euclid(DAY) + second;
        Some(if at > now { at - DAY } else { at })
    }
}

/// The second of the day that is meant: `9`, `905`, `9:05`, `21:05:30`.
fn second(text: &str) -> Option<u32> {
    let parts: Vec<&str> = if text.contains(':') {
        text.split(':').collect()
    } else {
        // the last two are minutes, and with more than four there are seconds too
        match text.len() {
            0 => return None,
            1 | 2 => vec![text],
            3 | 4 => vec![&text[..text.len() - 2], &text[text.len() - 2..]],
            5 | 6 => {
                let (hours, rest) = text.split_at(text.len() - 4);
                vec![hours, &rest[..2], &rest[2..]]
            }
            _ => return None,
        }
    };
    let mut numbers = [0u32; 3];
    for (nth, part) in parts.iter().enumerate() {
        // one that is not there yet is none
        let number = if part.is_empty() && nth > 0 { 0 } else { part.parse().ok()? };
        *numbers.get_mut(nth)? = number;
    }
    let [hours, minutes, seconds] = numbers;
    (hours < 24 && minutes < 60 && seconds < 60).then_some(hours * 3600 + minutes * 60 + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_read_as_people_write_it() {
        let told =
            ["9", "14", "905", "1405", "14:05", "14:5", "9:", "140530", "9:05:30"].map(second);
        let at = |h: u32, m: u32, s: u32| Some(h * 3600 + m * 60 + s);
        let wanted = [
            at(9, 0, 0),
            at(14, 0, 0),
            at(9, 5, 0),
            at(14, 5, 0),
            at(14, 5, 0),
            at(14, 5, 0),
            at(9, 0, 0),
            at(14, 5, 30),
            at(9, 5, 30),
        ];
        assert_eq!(told, wanted);
        for wrong in ["", "24", "1260", "1:2:3:4", "1234567", ":5"] {
            assert_eq!(second(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn it_is_the_last_time_the_clock_showed_it() {
        let typed = |text: &str| {
            let mut entry = Entry::default();
            assert!(text.chars().all(|letter| entry.add(letter)));
            entry.moment(&Zone::default(), 200_000.0)
        };
        // 07:33:20 on the third day
        assert_eq!(typed("7.30"), Some(172_800.0 + 7.5 * 3600.0));
        assert_eq!(typed("21:00"), Some(86_400.0 + 21.0 * 3600.0), "that was yesterday");
        assert!(!Entry::default().add('x'));
    }
}
