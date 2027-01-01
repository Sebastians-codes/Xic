//! The colour that marks things: one that was asked for, else that of the desktop. xic tells it
//! on its control socket; there it is the colour of the ring around the window in use, which
//! xiq sets to its accent. With a wallpaper of its own on each monitor that is another one on
//! each, and pulse has that of the one it is on.

use std::path::Path;
use std::time::Duration;

use qxtui::Color;

use crate::home::Home;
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

/// Looks for the desktop's accent, which may be another one on each monitor.
pub struct Eye {
    home: Home,
    /// The monitor pulse was on when that was last told.
    monitor: Option<String>,
}

impl Eye {
    pub fn new(home: Home) -> Self {
        Self { home, monitor: None }
    }

    /// The accent of the xic that listens at `socket`, on the monitor pulse is on; `None` if it
    /// can't be had.
    pub fn look(&mut self, socket: &Path) -> Option<Accent> {
        let answer = xic::ask(socket, "set").ok()??;
        // each setting has a line: its name, what it is, and after some room what it may be
        let setting = |name: &str| {
            let mut lines = answer.lines();
            let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))?;
            Some(value.split_once("  ").map_or(value, |(value, _)| value))
        };
        let fade = setting("colour-fade-ms").and_then(|ms| ms.parse().ok());
        let fade = fade.map_or(FADE, |ms: u16| Duration::from_millis(ms.into()));
        let main = parse(setting("focus-ring")?)?;
        let each = setting("ring-colours").map(each).unwrap_or_default();
        // where it is matters only if it makes a difference
        let differ = each.iter().any(|(_, color)| *color != main);
        let color = differ.then(|| self.here(socket, &each)).flatten().unwrap_or(main);
        Some(Accent { color, fade })
    }

    /// The one of these that is of the monitor pulse is on.
    fn here(&mut self, socket: &Path, each: &[(String, Color)]) -> Option<Color> {
        let said = xic::ask(socket, "windows").ok().flatten().unwrap_or_default();
        if let Some(monitor) = self.home.monitor(&said, self.monitor.as_deref()) {
            self.monitor = Some(monitor);
        }
        let on = self.monitor.as_ref()?;
        each.iter().find(|(monitor, _)| monitor == on).map(|(_, color)| *color)
    }
}

/// The accent of each monitor in `CONNECTOR@RRGGBB,RRGGBB; …`: a ring goes from that colour to
/// another.
fn each(rings: &str) -> Vec<(String, Color)> {
    let one = |ring: &str| {
        let (monitor, colors) = ring.trim().split_once('@')?;
        Some((monitor.to_owned(), parse(colors.split(',').next()?)?))
    };
    rings.split(';').filter_map(one).collect()
}

/// Tells the desktop's accent and each change of it, for as long as `tell` says that somebody
/// listens. Where no xic runs it goes on asking: one may be started.
pub fn follow(socket: &Path, mut eye: Eye, mut tell: impl FnMut(Accent) -> bool) {
    let mut last: Option<Color> = None;
    loop {
        if let Some(accent) = eye.look(socket).filter(|accent| Some(accent.color) != last) {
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
    use std::sync::mpsc;

    use super::*;

    /// A question, and the whole answer to it.
    type Turn = (&'static str, String);

    /// A desktop that is asked these one after the other, and answers so, at a socket of its own.
    fn desktop(name: &str, talk: Vec<Turn>) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("pulse-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("sock");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            for (question, answer) in talk {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = String::new();
                BufReader::new(&stream).read_line(&mut asked).unwrap();
                assert_eq!(asked.trim_end(), question);
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        path
    }

    fn set(settings: &str) -> Turn {
        ("set", format!("ok {}\n{settings}", settings.len()))
    }

    /// Two monitors with an accent each: the first one's is always the same.
    fn two(second: &str) -> Turn {
        set(&format!(
            "focus-ring 000001    (a colour as RRGGBB)\n\
             ring-colours eDP-2@000001,111111; HDMI-A-1@{second},222222    (auto (the focus \
             ring's), or CONNECTOR@RRGGBB,RRGGBB of each monitor, parted by ;)\n\
             colour-fade-ms 250    (milliseconds)\n"
        ))
    }

    /// The terminal pulse runs in, with what is said of where it is.
    fn terminal(place: &str) -> Turn {
        ("windows", format!("ok 1\napp_id \"a\"  title \"pulse\"{place}  process 7\n"))
    }

    fn eye() -> Eye {
        Eye::new(Home { line: vec![9, 7], session: None })
    }

    fn blue(b: u8) -> Color {
        Color::rgb(0, 0, b)
    }

    /// The first `count` that are told, as far as they come.
    fn told(path: PathBuf, count: usize) -> Vec<Accent> {
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || follow(&path, eye(), |accent| tell.send(accent).is_ok()));
        let next = || told.recv_timeout(Duration::from_secs(2)).ok();
        std::iter::from_fn(next).take(count).collect()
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
        let settings = "focus-ring-width 3    (pixels)\nring 010203\ncolour-fade-ms 250    \
                        (milliseconds)\nfocus-ring a9b6de    (a colour as RRGGBB)\n\
                        focus-ring-end 112233\nring-colours auto    (auto, or CONNECTOR@RRGGBB)\n";
        let talk = vec![
            set(settings),
            set("focus-ring 000000\n"),
            ("set", "no set is not known\n".to_owned()),
            ("set", String::new()),
        ];
        let (path, mut eye) = (desktop("ring", talk), eye());
        let (color, fade) = (Color::rgb(0xa9, 0xb6, 0xde), Duration::from_millis(250));
        assert_eq!(eye.look(&path), Some(Accent { color, fade }));
        assert_eq!(eye.look(&path).map(|accent| accent.fade), Some(FADE));
        assert_eq!([eye.look(&path), eye.look(&path)], [None; 2]);
        assert_eq!(eye.look(Path::new("/nobody/listens/here")), None);
    }

    #[test]
    fn it_is_the_one_of_the_monitor_it_is_on_and_goes_along_to_another() {
        let talk = vec![
            two("000002"),
            terminal("  on HDMI-A-1"),
            two("000002"),
            terminal("  on eDP-2"),
            two("000002"),
            terminal("  on HDMI-A-1"),
            // no window shows it for now: it stays as it is
            two("000002"),
            ("windows", "ok 0\n".to_owned()),
            // another wallpaper there
            two("000003"),
            terminal("  on HDMI-A-1"),
        ];
        let path = desktop("monitors", talk);
        let fades = [0, 250, 250, 250].map(Duration::from_millis);
        let colors = [2, 1, 2, 3].map(blue);
        let wanted = colors.into_iter().zip(fades).map(|(color, fade)| Accent { color, fade });
        assert_eq!(told(path, 4), wanted.collect::<Vec<_>>());
    }

    #[test]
    fn where_its_monitor_is_not_told_it_is_the_desktop_s_own() {
        let unknown = ("windows", "no only dump and set are offered here\n".to_owned());
        // the last time all are the same, and nothing more is asked
        let talk = vec![two("000002"), terminal(""), two("000002"), unknown, two("000001")];
        let (path, mut eye) = (desktop("untold", talk), eye());
        let seen: Vec<_> = (0..3).map(|_| eye.look(&path).map(|accent| accent.color)).collect();
        assert_eq!(seen, [Some(blue(1)); 3]);
    }

    #[test]
    fn the_first_is_there_at_once_and_only_changes_are_told() {
        let [one, two] = ["focus-ring 000001\n", "focus-ring 000002\n"].map(set);
        let path = desktop("changes", vec![one.clone(), one, two]);
        let first = Accent { color: blue(1), fade: Duration::ZERO };
        assert_eq!(told(path, 2), [first, Accent { color: blue(2), fade: FADE }]);
    }
}
