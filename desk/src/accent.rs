//! The colour that marks things: one that was asked for, else that of the desktop. xic tells it
//! on its control socket; there it is the colour of the ring around the window in use, which
//! xiq sets to its accent. With a wallpaper of its own on each monitor that is another one on
//! each, and a program has that of the one it is on. A newer xic also tells two more of each: how
//! many are in use the user chooses in xiq, and what is not is the first one again.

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
    /// Two more that go with it, where the desktop has them.
    pub others: Option<[Color; 2]>,
    pub fade: Duration,
}

/// An accent, and the two that go with it.
pub type Colors = (Color, Option<[Color; 2]>);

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
    /// The monitor it was on when that was last told.
    monitor: Option<String>,
}

impl Eye {
    pub fn new(home: Home) -> Self {
        Self { home, monitor: None }
    }

    /// The accent of the xic that listens at `socket`, on the monitor it is on; `None` if it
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
        let accents = setting("accents").map(each).unwrap_or_default();
        // the ring has to be seen on any wallpaper, and so its colour may be a darker one
        let first = accents.first().map(|(_, colors)| *colors);
        let each = match first {
            None => setting("ring-colours").map(each).unwrap_or_default(),
            Some(_) => accents,
        };
        let usual = first.unwrap_or((main, None));
        // where it is matters only if it makes a difference
        let differ = each.iter().any(|(_, colors)| colors.0 != usual.0 || *colors != each[0].1);
        let here = differ.then(|| self.here(socket, &each)).flatten();
        // not told where it is, it has the one of the desktop, and what goes with that
        let own = || each.iter().map(|(_, colors)| *colors).find(|colors| colors.0 == main);
        let (color, others) = here.or_else(own).unwrap_or(usual);
        Some(Accent { color, others, fade })
    }

    /// The one of these that is of the monitor it is on.
    fn here(&mut self, socket: &Path, each: &[(String, Colors)]) -> Option<Colors> {
        let said = xic::ask(socket, "windows").ok().flatten().unwrap_or_default();
        if let Some(monitor) = self.home.monitor(&said, self.monitor.as_deref()) {
            self.monitor = Some(monitor);
        }
        let on = self.monitor.as_ref()?;
        each.iter().find(|(monitor, _)| monitor == on).map(|(_, colors)| *colors)
    }
}

/// The colours of each monitor in `CONNECTOR@RRGGBB,RRGGBB; …`, its accent first: a ring goes from
/// that to another, and only of accents there are three.
fn each(all: &str) -> Vec<(String, Colors)> {
    let one = |one: &str| {
        let (monitor, colors) = one.trim().split_once('@')?;
        let mut colors = colors.split(',').map(parse);
        let colors = (colors.next()??, colors.collect::<Option<Vec<_>>>()?.try_into().ok());
        Some((monitor.to_owned(), colors))
    };
    all.split(';').filter_map(one).collect()
}

/// Tells the desktop's accent and each change of it, for as long as `tell` says that somebody
/// listens. Where no xic runs it goes on asking: one may be started.
pub fn follow(socket: &Path, mut eye: Eye, mut tell: impl FnMut(Accent) -> bool) {
    let mut last = None;
    loop {
        let seen = eye.look(socket).map(|accent| (accent, (accent.color, accent.others)));
        if let Some((accent, colors)) = seen.filter(|(_, colors)| Some(*colors) != last) {
            // the first is simply there
            let fade = if last.is_none() { Duration::ZERO } else { accent.fade };
            last = Some(colors);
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
        let folder = std::env::temp_dir().join(format!("desk-{}-{name}", std::process::id()));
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

    /// The terminal it runs in, with what is said of where it is.
    fn terminal(place: &str) -> Turn {
        ("windows", format!("ok 1\napp_id \"a\"  title \"pulse\"{place}  process 7\n"))
    }

    fn eye() -> Eye {
        Eye::new(Home { title: "pulse", line: vec![9, 7], session: None })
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
        assert_eq!(eye.look(&path), Some(Accent { color, others: None, fade }));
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
        let wanted = colors.into_iter().zip(fades);
        let wanted = wanted.map(|(color, fade)| Accent { color, others: None, fade });
        assert_eq!(told(path, 4), wanted.collect::<Vec<_>>());
    }

    #[test]
    fn two_more_are_those_of_the_monitor_it_is_on_and_a_change_of_them_is_told() {
        let three = |third: &str| {
            set(&format!(
                "focus-ring 000001\nring-colours eDP-2@000001,111111; HDMI-A-1@000001,222222\n\
                 colour-fade-ms 250\naccents eDP-2@000001,000002,000003; \
                 HDMI-A-1@000001,000005,{third}    (auto (none), or CONNECTOR@RRGGBB,RRGGBB)\n"
            ))
        };
        let talk = vec![
            three("000006"),
            terminal("  on HDMI-A-1"),
            three("000007"),
            terminal("  on HDMI-A-1"),
            // the accent is the same, and yet it went to another one
            three("000007"),
            terminal("  on eDP-2"),
        ];
        let seen = told(desktop("three", talk), 3).into_iter();
        let seen = seen.map(|accent| (accent.color, accent.others)).collect::<Vec<_>>();
        let others = [[5, 6], [5, 7], [2, 3]].map(|pair| (blue(1), Some(pair.map(blue))));
        assert_eq!(seen, others);
    }

    #[test]
    fn not_told_where_it_is_it_has_what_goes_with_the_desktop_s_own() {
        let settings =
            "focus-ring 000004\naccents a@000001,000002,000003; b@000004,000005,000006\n";
        let nowhere = ("windows", "ok 0\n".to_owned());
        let talk = vec![
            set(settings),
            nowhere.clone(),
            set("focus-ring 000004\naccents auto    (none)\n"),
            // the ring is darker than any of them
            set(&settings.replace("ring 000004", "ring 000009")),
            nowhere,
            // one monitor: there is nothing to ask
            set("focus-ring 000009\naccents a@000001,000002,000003\n"),
        ];
        let (path, mut eye) = (desktop("nowhere", talk), eye());
        let mut look = || eye.look(&path).map(|accent| (accent.color, accent.others));
        assert_eq!(look(), Some((blue(4), Some([blue(5), blue(6)]))));
        assert_eq!(look(), Some((blue(4), None)));
        assert_eq!([look(), look()], [Some((blue(1), Some([blue(2), blue(3)]))); 2]);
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
        let first = Accent { color: blue(1), others: None, fade: Duration::ZERO };
        assert_eq!(told(path, 2), [first, Accent { color: blue(2), others: None, fade: FADE }]);
    }
}
