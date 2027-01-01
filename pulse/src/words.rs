//! Numbers and times as pulse says them, wherever it does.

use crate::clock::Shown;

/// Bytes in three digits or so.
pub fn bytes(of: u64) -> String {
    let mut of = of as f64;
    for unit in ["B", "KB", "MB"] {
        if of < 999.5 {
            return format!("{of:.0} {unit}");
        }
        of /= 1024.0;
    }
    if of < 99.95 { format!("{of:.1} GB") } else { format!("{of:.0} GB") }
}

/// Bytes a second, never longer than `999 KB/s`.
pub fn pace(of: f32) -> String {
    let mb = of / (1 << 20) as f32;
    if (0.9995..9.95).contains(&mb) {
        return format!("{mb:.1} MB/s");
    }
    format!("{}/s", bytes(of as u64))
}

/// The day of a time that lies back a while, said at `now`.
pub fn day(then: Shown, now: Shown) -> &'static str {
    match now.day - then.day {
        ..=0 => "today",
        1 => "yesterday",
        _ => "days ago",
    }
}

pub fn clock(at: Shown) -> String {
    format!("{:02}:{:02}:{:02}", at.hour, at.minute, at.second)
}

/// Without the seconds, and with the day if that was another one.
pub fn hour(then: Shown, now: Shown) -> String {
    let day = if then.day == now.day { "" } else { day(then, now) };
    format!("{day} {:02}:{:02}", then.hour, then.minute).trim_start().to_owned()
}

/// How long something took.
pub fn lasted(seconds: f64) -> String {
    match seconds.max(0.0).round() as u64 {
        s @ 0..60 => format!("{s} s"),
        s @ 60..3600 => format!("{} min", s / 60),
        s @ ..86_400 if s / 60 % 60 == 0 => format!("{} h", s / 3600),
        s @ ..86_400 => format!("{} h {} min", s / 3600, s / 60 % 60),
        s => format!("{} days {} h", s / 86_400, s / 3600 % 24),
    }
}

/// A time of the clock that lies back a while, said at `now`.
pub fn when(then: Shown, now: Shown) -> String {
    let day = if then.day == now.day { "" } else { day(then, now) };
    format!("{day} {}", clock(then)).trim_start().to_owned()
}

/// Some minutes, as one says them.
pub fn long(minutes: usize) -> String {
    match minutes {
        0..100 => format!("{minutes} min"),
        _ => format!("{} h", (minutes + 30) / 60),
    }
}

/// How long ago, in words.
pub fn ago(seconds: f32) -> String {
    match seconds.max(0.0).round() as u32 {
        0 => "now".to_owned(),
        s @ 1..60 => format!("{s} s ago"),
        s @ 60..600 if s % 60 != 0 => format!("{} min {} s ago", s / 60, s % 60),
        s @ ..3600 => format!("{} min ago", s / 60),
        s if s / 60 % 60 == 0 => format!("{} h ago", s / 3600),
        s => format!("{} h {} min ago", s / 3600, s / 60 % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Zone;

    #[test]
    fn numbers_are_short() {
        let sizes = [0, 999, 1000, 5 << 20, 999 << 20, 1 << 30, 123 << 30];
        let told = sizes.map(bytes);
        assert_eq!(told, ["0 B", "999 B", "1 KB", "5 MB", "999 MB", "1.0 GB", "123 GB"]);
        let told = [0.0, 1500.0, 1.5 * 1024.0 * 1024.0, 3e7].map(pace);
        assert_eq!(told, ["0 B/s", "1 KB/s", "1.5 MB/s", "29 MB/s"]);
        let told = [0.2, 59.0, 60.0, 61.0].map(ago);
        assert_eq!(told, ["now", "59 s ago", "1 min ago", "1 min 1 s ago"]);
        assert_eq!([5, 99, 100, 480].map(long), ["5 min", "99 min", "2 h", "8 h"]);
        let told = [601.0, 3600.0, 11_530.0].map(ago);
        assert_eq!(told, ["10 min ago", "1 h ago", "3 h 12 min ago"]);
        let at = |at: f64| Zone::default().show(at);
        assert_eq!(when(at(86_399.0), at(86_400.0)), "yesterday 23:59:59");
        assert_eq!(when(at(60.0), at(86_399.0)), "00:01:00");
        assert_eq!(hour(at(86_399.0), at(86_400.0)), "yesterday 23:59");
        let told = [40.0, 119.0, 7200.0, 7320.0, 180_000.0].map(lasted);
        assert_eq!(told, ["40 s", "1 min", "2 h", "2 h 2 min", "2 days 2 h"]);
    }
}
