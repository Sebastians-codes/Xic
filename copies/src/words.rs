//! How sizes, counts and times are said.

/// A size in two or three figures.
pub fn bytes(bytes: usize) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let (mut size, mut unit) = (bytes as f64, 0);
    while size >= 999.5 && unit + 1 < UNITS.len() {
        size /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        _ if size < 9.95 => format!("{size:.1} {}", UNITS[unit]),
        _ => format!("{size:.0} {}", UNITS[unit]),
    }
}

/// "1 line", "1 204 lines".
pub fn count(number: usize, one: &str, many: &str) -> String {
    let digits = number.to_string();
    let mut said = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            said.push(' ');
        }
        said.push(digit);
    }
    format!("{said} {}", if number == 1 { one } else { many })
}

/// How long ago, in the room a list has for it.
pub fn ago(seconds: u64) -> String {
    match seconds {
        0..45 => "now".into(),
        45..3570 => format!("{} min", ((seconds + 30) / 60).max(1)),
        3570..86_400 => format!("{} h", (seconds + 1800) / 3600),
        _ => format!("{} d", seconds / 86_400),
    }
}

/// What stands above those that are so old, where newer ones are before them.
pub fn since_when(seconds: u64) -> Option<&'static str> {
    match seconds {
        0..3570 => None,
        3570..86_400 => Some("over an hour ago"),
        _ => Some("over a day ago"),
    }
}

/// How long something is kept: hours, and minutes below one.
pub fn lasting(seconds: u32) -> String {
    let (number, one, many) = match seconds {
        0..3600 => (seconds / 60, "a minute", "minutes"),
        3600..86_400 => (seconds / 3600, "an hour", "hours"),
        _ => (seconds / 86_400, "a day", "days"),
    };
    if number == 1 { format!("for {one}") } else { format!("for {number} {many}") }
}

/// The same as `ago` in a sentence.
pub fn since(seconds: u64) -> String {
    let (number, one, many) = match seconds {
        0..45 => return "just now".into(),
        45..3570 => (((seconds + 30) / 60).max(1), "a minute", "minutes"),
        3570..86_400 => ((seconds + 1800) / 3600, "an hour", "hours"),
        _ => (seconds / 86_400, "a day", "days"),
    };
    if number == 1 { format!("{one} ago") } else { format!("{number} {many} ago") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_counts_are_short() {
        let sizes = [0, 999, 1000, 1536, 10 << 10, 1023 << 10, 48 << 20].map(bytes);
        assert_eq!(sizes, ["0 B", "999 B", "1.0 KB", "1.5 KB", "10 KB", "1.0 MB", "48 MB"]);
        assert_eq!(count(1, "line", "lines"), "1 line");
        assert_eq!(count(999, "line", "lines"), "999 lines");
        assert_eq!(count(1_234_567, "line", "lines"), "1 234 567 lines");
    }

    #[test]
    fn a_time_is_said_as_one_would() {
        let times = [0, 44, 45, 89, 90, 3569, 3570, 86_399, 86_400, 200_000];
        assert_eq!(
            times.map(ago),
            ["now", "now", "1 min", "1 min", "2 min", "59 min", "1 h", "24 h", "1 d", "2 d"]
        );
        // what is said to be an hour old stands below that
        assert_eq!(
            [3569, 3570, 86_400].map(since_when),
            [None, Some("over an hour ago"), { Some("over a day ago") }]
        );
        assert_eq!(since(50), "a minute ago");
        assert_eq!(since(7200), "2 hours ago");
        assert_eq!(
            [600, 3600, 8 * 3600, 86_400].map(lasting),
            ["for 10 minutes", "for an hour", "for 8 hours", "for a day"]
        );
    }
}
