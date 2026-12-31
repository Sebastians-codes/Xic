//! Sizes and dates as the columns show them.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::settings::{Dates, Sizes};

// how the user wants them said: one for the whole window, set as the settings are read
#[cfg(not(test))]
static STYLE: [AtomicU8; 2] = [AtomicU8::new(0), AtomicU8::new(0)];

#[cfg(test)]
thread_local! {
    // tests run beside each other, each with a window of its own
    static STYLE: [AtomicU8; 2] = const { [AtomicU8::new(0), AtomicU8::new(0)] };
}

#[cfg(not(test))]
fn style<T>(of: impl FnOnce(&[AtomicU8; 2]) -> T) -> T {
    of(&STYLE)
}

#[cfg(test)]
fn style<T>(of: impl FnOnce(&[AtomicU8; 2]) -> T) -> T {
    STYLE.with(of)
}

pub fn set_style(sizes: Sizes, dates: Dates) {
    style(|[size, date]| {
        size.store(sizes as u8, Ordering::Relaxed);
        date.store(dates as u8, Ordering::Relaxed);
    });
}

pub fn size(bytes: u64) -> String {
    let style = style(|[sizes, _]| sizes.load(Ordering::Relaxed));
    if style == Sizes::Bytes as u8 {
        return format!("{bytes} B");
    }
    let binary = style == Sizes::Binary as u8;
    let step = if binary { 1024.0 } else { 1000.0 };
    if bytes < step as u64 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 999.5 && unit < 5 {
        value /= step;
        unit += 1;
    }
    let names = match binary {
        true => ["B", "KiB", "MiB", "GiB", "TiB", "PiB"],
        false => ["B", "kB", "MB", "GB", "TB", "PB"],
    };
    let unit = names[unit];
    match value < 9.95 {
        true => format!("{value:.1} {unit}"),
        false => format!("{value:.0} {unit}"),
    }
}

struct Day {
    year: i32,
    month: usize,
    day: i32,
    hour: i32,
    minute: i32,
}

fn local(time: SystemTime) -> Option<Day> {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok()?,
        Err(before) => -i64::try_from(before.duration().as_secs()).ok()?,
    };
    let seconds: libc::time_t = seconds;
    let mut parts = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are to values of this frame, and `tm` is read only when
    // localtime_r says it filled it.
    let tm = unsafe {
        if libc::localtime_r(&seconds, parts.as_mut_ptr()).is_null() {
            return None;
        }
        parts.assume_init()
    };
    Some(Day {
        year: tm.tm_year + 1900,
        month: tm.tm_mon.clamp(0, 11) as usize,
        day: tm.tm_mday,
        hour: tm.tm_hour,
        minute: tm.tm_min,
    })
}

const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The day and the minute, whatever the columns are set to say.
pub fn full(time: SystemTime, now: SystemTime) -> String {
    let Some(Day { year, month, day, hour, minute }) = local(time) else { return String::new() };
    let said = format!("{day} {} {year}, {hour:02}:{minute:02}", MONTHS[month]);
    match style(|[_, dates]| dates.load(Ordering::Relaxed)) {
        ago_too if ago_too == Dates::Ago as u8 => {
            format!("{said}  ({})", ago(now.duration_since(time).map_or(0, |d| d.as_secs())))
        }
        _ => said,
    }
}

/// The time of day for today, the day for this year, else the year too.
pub fn date(time: SystemTime, now: SystemTime) -> String {
    let style = style(|[_, dates]| dates.load(Ordering::Relaxed));
    if style == Dates::Ago as u8 {
        return ago(now.duration_since(time).map_or(0, |d| d.as_secs()));
    }
    let (Some(then), Some(now)) = (local(time), local(now)) else { return String::new() };
    let Day { year, month, day, hour, minute } = then;
    let month_name = MONTHS[month];
    if style == Dates::Full as u8 {
        return format!("{year}-{:02}-{day:02} {hour:02}:{minute:02}", month + 1);
    }
    if (year, month, day) == (now.year, now.month, now.day) {
        format!("Today {hour:02}:{minute:02}")
    } else if year == now.year {
        format!("{day} {month_name} {hour:02}:{minute:02}")
    } else {
        format!("{day} {month_name} {year}")
    }
}

fn ago(seconds: u64) -> String {
    let (count, what) = match seconds {
        0..60 => return "Just now".to_owned(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        86_400..2_592_000 => (seconds / 86_400, "day"),
        2_592_000..31_536_000 => (seconds / 2_592_000, "month"),
        _ => (seconds / 31_536_000, "year"),
    };
    format!("{count} {what}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_two_or_three_digits() {
        let said = [0, 999, 1000, 9_960, 999_400, 999_600, 3_200_000_000].map(size);
        assert_eq!(said, ["0 B", "999 B", "1.0 kB", "10 kB", "999 kB", "1.0 MB", "3.2 GB"]);
    }
}
