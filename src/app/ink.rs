//! Colours and numbers as the whole app shows them. There is one scale of colour, how hard
//! something works; everything else is a shade of the theme's own grey.

use qxtui::Color;
use qxtui::core::theme::Theme;

use crate::body::{self, MOST, REST, rate};
use crate::clock::Shown;

/// The colour of a rate: near the accent while it is calm, then as metal in a fire. The more an
/// accent looks like fire itself, the less there is of it: a red one is no alarm.
pub fn heat(theme: &Theme, rate: f32) -> Color {
    let part = 0.60 * (1.0 - ((redness(theme.accent) - 40.0) / 140.0).clamp(0.0, 0.9));
    let stops = [
        (REST, Color::rgb(206, 211, 224).mix(theme.accent, part)),
        (body::Zone::Easy.from(), Color::rgb(232, 222, 214).mix(theme.accent, part / 2.0)),
        (body::Zone::Working.from(), Color::rgb(246, 190, 146)),
        (body::Zone::Hard.from(), Color::rgb(250, 132, 92)),
        (MOST, Color::rgb(255, 72, 72)),
    ];
    let above = stops.iter().position(|stop| rate < stop.0).unwrap_or(stops.len() - 1).max(1);
    let ((low, from), (high, to)) = (stops[above - 1], stops[above]);
    from.mix(to, (rate - low) / (high - low))
}

/// The colour of a share of all it could do, 0 to 1.
pub fn warmth(theme: &Theme, share: f32) -> Color {
    heat(theme, rate(share))
}

/// How much more red there is in a colour than anything else.
fn redness(color: Color) -> f32 {
    f32::from(color.r()) - (f32::from(color.g()) + f32::from(color.b())) / 2.0
}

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
    }

    #[test]
    fn heat_gets_redder_all_the_way_whatever_the_accent() {
        let accents = [0xa9b6de, 0xdfab83, 0xff0000, 0x00ff00, 0x0000ff, 0x000000, 0xffffff];
        for accent in accents {
            let [_, r, g, b] = u32::to_be_bytes(accent);
            let accent = Color::rgb(r, g, b);
            let theme = Theme { accent, ..Theme::very_vague() };
            let red = |rate: f32| redness(heat(&theme, rate));
            let rates: Vec<f32> = (0..=26).map(|step| REST + step as f32 * 5.0).collect();
            assert!(rates.windows(2).all(|pair| red(pair[1]) > red(pair[0]) - 1.0), "{accent:?}");
            assert!(
                red(REST) + 60.0 < red(body::Zone::Hard.from()),
                "calm is no alarm: {accent:?}"
            );
            assert_eq!(heat(&theme, 0.0), heat(&theme, REST));
            assert_eq!(heat(&theme, 500.0), heat(&theme, MOST));
        }
    }
}
