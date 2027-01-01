//! The colour that marks things: one that was asked for, else that of the desktop. xic tells it
//! on its control socket; there it is the colour of the ring around the window in use, which
//! xiq sets to its accent.

use std::path::Path;
use std::time::Duration;

use qxtui::Color;

use crate::xic;

/// Between two looks at the desktop's: it changes with the wallpaper, and is to change here
/// while it does there.
const EVERY: Duration = Duration::from_millis(400);
/// How long a change takes where the desktop does not say.
const FADE: Duration = Duration::from_millis(1400);

/// What the desktop marks things with, and how long it takes to change that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accent {
    pub color: Color,
    pub fade: Duration,
}

/// `#rrggbb`, with or without the sign.
pub fn parse(text: &str) -> Option<Color> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let hex = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    let value = u32::from_str_radix(digits, 16).ok().filter(|_| hex)?;
    let [_, r, g, b] = value.to_be_bytes();
    Some(Color::rgb(r, g, b))
}

/// The accent of the xic that listens at `socket`; `None` if it can't be had.
pub fn of_xic(socket: &Path) -> Option<Accent> {
    let answer = xic::ask(socket, "set").ok()??;
    // each setting has a line: its name, what it is, and what it may be
    let setting = |name: &str| {
        let mut lines = answer.lines().map(str::split_whitespace);
        lines.find_map(|mut words| (words.next() == Some(name)).then(|| words.next())).flatten()
    };
    let fade = setting("colour-fade-ms").and_then(|ms| ms.parse().ok());
    let fade = fade.map_or(FADE, |ms: u16| Duration::from_millis(ms.into()));
    Some(Accent { color: parse(setting("focus-ring")?)?, fade })
}

/// Tells the desktop's accent and each change of it, for as long as `tell` says that somebody
/// listens. Where no xic runs it goes on asking: one may be started.
pub fn follow(socket: &Path, mut tell: impl FnMut(Accent) -> bool) {
    let mut last: Option<Color> = None;
    loop {
        if let Some(accent) = of_xic(socket).filter(|accent| Some(accent.color) != last) {
            // the first is simply there
            let fade = if last.is_none() { Duration::ZERO } else { accent.fade };
            last = Some(accent.color);
            if !tell(Accent { fade, ..accent }) {
                return;
            }
        }
        std::thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;

    use super::*;

    /// A desktop that answers these one after the other, at a socket of its own.
    fn desktop(name: &str, answers: &'static [&'static str]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("pulse-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("sock");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = String::new();
                BufReader::new(&stream).read_line(&mut asked).unwrap();
                assert_eq!(asked, "set\n");
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        path
    }

    #[test]
    fn a_colour_is_six_digits() {
        let blue = Some(Color::rgb(0xa9, 0xb6, 0xde));
        assert_eq!([parse("#a9b6de"), parse("A9B6DE")], [blue; 2]);
        for wrong in ["", "#", "#fff", "a9b6de00", "##a9b6d", "+a9b6d", "blue!!", "ääa"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn it_is_the_colour_of_the_ring_and_no_other_line() {
        let settings = "ok 99\nfocus-ring-width 3    (pixels)\nring 010203\ncolour-fade-ms 250    \
                        (milliseconds)\nfocus-ring a9b6de    (a colour as RRGGBB)\n\
                        focus-ring-end 112233\n";
        let answers: &[&str] = Box::leak(Box::new([
            settings,
            "ok 18\nfocus-ring 000000\n",
            "no set is not known\n",
            "",
        ]));
        let path = desktop("ring", answers);
        let (color, fade) = (Color::rgb(0xa9, 0xb6, 0xde), Duration::from_millis(250));
        assert_eq!(of_xic(&path), Some(Accent { color, fade }));
        assert_eq!(of_xic(&path).map(|accent| accent.fade), Some(FADE));
        assert_eq!([of_xic(&path), of_xic(&path)], [None; 2]);
        assert_eq!(of_xic(Path::new("/nobody/listens/here")), None);
    }

    #[test]
    fn the_first_is_there_at_once_and_only_changes_are_told() {
        let (one, two) = ("ok 18\nfocus-ring 000001\n", "ok 18\nfocus-ring 000002\n");
        let path = desktop("changes", Box::leak(Box::new([one, one, two])));
        let mut told = Vec::new();
        follow(&path, |accent| {
            told.push(accent);
            told.len() < 2
        });
        let [one, two] = [1, 2].map(|b| Color::rgb(0, 0, b));
        let first = Accent { color: one, fade: Duration::ZERO };
        assert_eq!(told, [first, Accent { color: two, fade: FADE }]);
    }
}
