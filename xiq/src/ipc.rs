//! Control xiq from outside (compositor keybinds, scripts): the running bar
//! listens on a Unix socket, and the same binary is the client:
//!
//! ```text
//! xiq volume up            xiq brightness down 10    xiq media play-pause
//! xiq volume set 40        xiq brightness set 70     xiq media next
//! xiq volume toggle-mute   xiq bar toggle            xiq media seek +10
//! xiq status               (JSON)
//! ```
//!
//! Binds go through xiq instead of `wpctl`/`brightnessctl`/`playerctl`, so
//! the bar reflects every change instantly. One request per connection: a
//! single line in, a single line out. The socket is per Wayland display
//! (`$XDG_RUNTIME_DIR/xiq-$WAYLAND_DISPLAY.sock`), so a bind always reaches
//! the bar of its own session. The listener joins the main `poll()`.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

/// A parsed control request.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Relative change in percentage points (+/-).
    VolumeStep(i32),
    VolumeSet(u32),
    Mute(Option<bool>), // None = toggle
    BrightnessStep(i32),
    BrightnessSet(u32),
    Media(Media),
    /// Hold the bar open (Some(true)), release it (Some(false)), or toggle.
    Bar(Option<bool>),
    /// Open the launcher in a mode (`toggle` closes it if open), or close it.
    Launcher { mode: Option<crate::launcher::Mode>, toggle: bool },
    /// Night light on (Some(true)), off, or toggle.
    Night(Option<bool>),
    /// The accent colour.
    Accent([u8; 4]),
    /// Wallpaper: next / previous / the carousel / a file / auto-rotate.
    Wallpaper(WallCmd),
    /// The clips of games: open or close.
    Xlip,
    /// The soundboard: open or close, or what it is to do.
    Xsboard(Option<BoardCmd>),
    /// A new backdrop on the focused monitor.
    Backdrop,
    /// Open / close the settings panel.
    Settings,
    /// Put an applet on the focused monitor (`workspaces`).
    Applet(String),
    /// UI scale on the focused monitor.
    Scale(f32),
    /// Dock: Some(on) / None = toggle.
    Dock(Option<bool>),
    /// Pin / unpin an app (desktop id or name) on the dock.
    DockPin(String),
    /// What the heart in the bar is to follow.
    Heart(Said),
    /// To the pulse that is open, or one opens.
    Pulse,
    /// To the window of that number, as `xic windows` says it.
    Window(u32),
    Status,
}

/// How the heart of a pulse beats, as it says itself: its process, the beats a minute, how tall
/// and how uneven they are (0 to 1). With a gap a beat begins now, and the next after as many
/// seconds; without one nobody sees that heart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    pub from: u32,
    pub rate: f32,
    pub tall: f32,
    pub uneven: f32,
    pub gap: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WallCmd {
    Next,
    Prev,
    Picker,
    Set(String),
    Auto(Option<bool>),
}

/// Of the soundboard.
#[derive(Clone, Debug, PartialEq)]
pub enum BoardCmd {
    /// The sound of that name, or it is stopped.
    Play(String),
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Media {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    /// Seconds: relative (`+10` / `-10`) or absolute (`90`).
    Seek { secs: f64, relative: bool },
}

pub const USAGE: &str = "\
usage: xiq                      run the bar
       xiq volume up|down [N]   change volume by N% (default 5)
       xiq volume set N         set volume to N%
       xiq volume mute|unmute|toggle-mute
       xiq brightness up|down [N] | set N
       xiq media play-pause|play|pause|next|previous
       xiq media seek +S|-S|S   seek relative/absolute (seconds)
       xiq bar open|close|toggle   hold the bar open (e.g. a peek bind)
       xiq launcher toggle|open|close|power|windows   the app launcher
       xiq night on|off|toggle  night light
       xiq accent #rrggbb       accent colour (fills, highlights)
       xiq xlip                 clips of your games: open / close
       xiq xsboard              the soundboard: open / close
       xiq xsboard play NAME    play one of its sounds, or stop it
       xiq xsboard stop         stop all of them
       xiq wallpaper next|prev|picker|set PATH|auto on|off|toggle
       xiq backdrop             a new backdrop (group applets on it)
       xiq settings             open / close the settings panel
       xiq applet workspaces    a workspaces applet on this monitor
       xiq scale 1.5            xiq's own size on the focused monitor
       xiq dock on|off|toggle   show / hide the dock
       xiq dock pin APP         pin / unpin an app (name or desktop id)
       xiq terminal             open the terminal chosen in the settings
       xiq terminal --app-id ID COMMAND
                                the same with a command, its window known as ID
       xiq pulse                go to pulse, or open it
       xiq window N             go to a window by its number in `xic windows`
       xiq status               current state as JSON";

const STEP: i32 = 5;

/// Perceptual brightness steps, like `brightnessctl -e4 -n2`: the step is
/// taken on a curve (`raw = p^4`), so each key press looks like the same
/// change at any level; never below the 2% floor.
pub fn brightness_step(cur: f32, delta_pct: i32) -> f32 {
    const EXP: f32 = 4.0;
    const FLOOR: f32 = 0.02;
    let p = cur.clamp(0.0, 1.0).powf(1.0 / EXP) + delta_pct as f32 / 100.0;
    p.clamp(0.0, 1.0).powf(EXP).max(FLOOR)
}

/// Do a command directly, without the bar (it isn't running): the same
/// effect through `wpctl` / `brightnessctl` / D-Bus, so keybinds never
/// depend on the bar being up. Commands that need the bar fail.
fn run_direct(cmd: &Cmd) -> Result<String, String> {
    let run = |argv: &[&str]| -> Result<(), String> {
        let ok = std::process::Command::new(argv[0]).args(&argv[1..]).status().map(|s| s.success());
        ok.map_err(|e| format!("{}: {e}", argv[0]))?.then_some(()).ok_or_else(|| format!("{} failed", argv[0]))
    };
    const SINK: &str = "@DEFAULT_AUDIO_SINK@";
    match cmd {
        Cmd::VolumeStep(d) => {
            let arg = format!("{}%{}", d.abs(), if *d >= 0 { "+" } else { "-" });
            run(&["wpctl", "set-volume", "-l", "1", SINK, &arg])?;
        }
        Cmd::VolumeSet(n) => run(&["wpctl", "set-volume", "-l", "1", SINK, &format!("{n}%")])?,
        Cmd::Mute(m) => run(&["wpctl", "set-mute", SINK, m.map_or("toggle", |m| if m { "1" } else { "0" })])?,
        Cmd::BrightnessStep(d) => {
            let arg = format!("{}%{}", d.abs(), if *d >= 0 { "+" } else { "-" });
            run(&["brightnessctl", "-q", "-e4", "-n2", "set", &arg])?;
        }
        Cmd::BrightnessSet(n) => run(&["brightnessctl", "-q", "set", &format!("{n}%")])?,
        Cmd::Media(m) => {
            let mut mp = crate::services::mpris::Mpris::connect().ok_or("no session bus")?;
            let player = mp.now_playing().player;
            if player.is_empty() {
                return Err("no media player".into());
            }
            match m {
                Media::PlayPause => mp.call(&player, "PlayPause"),
                Media::Play => mp.call(&player, "Play"),
                Media::Pause => mp.call(&player, "Pause"),
                Media::Next => mp.call(&player, "Next"),
                Media::Previous => mp.call(&player, "Previous"),
                Media::Seek { secs, relative } => {
                    let to = if *relative { mp.position(&player) + secs } else { *secs };
                    mp.seek(&player, to);
                }
            }
        }
        // The power menu without the bar: niri's own exit dialog, so there's
        // always a way out from the keyboard.
        Cmd::Launcher { mode: Some(crate::launcher::Mode::Power), .. } if std::env::var_os("NIRI_SOCKET").is_some() => {
            run(&["niri", "msg", "action", "quit"])?;
        }
        Cmd::Bar(_) | Cmd::Status | Cmd::Launcher { .. } | Cmd::Night(_) | Cmd::Accent(_) | Cmd::Wallpaper(_) | Cmd::Xlip | Cmd::Xsboard(_) | Cmd::Backdrop | Cmd::Dock(_) | Cmd::DockPin(_) | Cmd::Settings | Cmd::Scale(_) | Cmd::Applet(_) | Cmd::Heart(_) | Cmd::Pulse | Cmd::Window(_) => return Err("the bar isn't running".into()),
    }
    Ok(String::new())
}

/// Parse request words (`["volume", "up", "10"]`).
pub fn parse(words: &[&str]) -> Result<Cmd, String> {
    let num = |s: Option<&&str>, default: Option<i32>| -> Result<i32, String> {
        match s {
            Some(v) => v.trim_end_matches('%').parse::<i32>().map_err(|_| format!("not a number: {v}")),
            None => default.ok_or_else(|| "missing number".to_string()),
        }
    };
    let pct = |v: i32| -> Result<u32, String> {
        if (0..=150).contains(&v) {
            Ok(v as u32)
        } else {
            Err(format!("out of range (0..150): {v}"))
        }
    };
    match words {
        ["volume", "up", rest @ ..] => Ok(Cmd::VolumeStep(num(rest.first(), Some(STEP))?.abs())),
        ["volume", "down", rest @ ..] => Ok(Cmd::VolumeStep(-num(rest.first(), Some(STEP))?.abs())),
        ["volume", "set", n] => Ok(Cmd::VolumeSet(pct(num(Some(n), None)?)?)),
        ["volume", "mute"] => Ok(Cmd::Mute(Some(true))),
        ["volume", "unmute"] => Ok(Cmd::Mute(Some(false))),
        ["volume", "toggle-mute"] => Ok(Cmd::Mute(None)),
        ["brightness", "up", rest @ ..] => Ok(Cmd::BrightnessStep(num(rest.first(), Some(STEP))?.abs())),
        ["brightness", "down", rest @ ..] => Ok(Cmd::BrightnessStep(-num(rest.first(), Some(STEP))?.abs())),
        ["brightness", "set", n] => Ok(Cmd::BrightnessSet(pct(num(Some(n), None)?)?.min(100))),
        ["media", "play-pause"] => Ok(Cmd::Media(Media::PlayPause)),
        ["media", "play"] => Ok(Cmd::Media(Media::Play)),
        ["media", "pause"] => Ok(Cmd::Media(Media::Pause)),
        ["media", "next"] => Ok(Cmd::Media(Media::Next)),
        ["media", "previous" | "prev"] => Ok(Cmd::Media(Media::Previous)),
        ["media", "seek", s] => {
            let relative = s.starts_with('+') || s.starts_with('-');
            let secs = s.parse::<f64>().map_err(|_| format!("not a number: {s}"))?;
            Ok(Cmd::Media(Media::Seek { secs, relative }))
        }
        ["launcher", "toggle"] => Ok(Cmd::Launcher { mode: Some(crate::launcher::Mode::Apps), toggle: true }),
        ["launcher", "open"] => Ok(Cmd::Launcher { mode: Some(crate::launcher::Mode::Apps), toggle: false }),
        ["launcher", "close"] => Ok(Cmd::Launcher { mode: None, toggle: false }),
        ["launcher", "power"] => Ok(Cmd::Launcher { mode: Some(crate::launcher::Mode::Power), toggle: false }),
        ["launcher", "windows"] => Ok(Cmd::Launcher { mode: Some(crate::launcher::Mode::Windows), toggle: false }),
        ["night", "on"] => Ok(Cmd::Night(Some(true))),
        ["night", "off"] => Ok(Cmd::Night(Some(false))),
        ["night", "toggle"] => Ok(Cmd::Night(None)),
        ["backdrop"] => Ok(Cmd::Backdrop),
        ["settings"] => Ok(Cmd::Settings),
        ["applet", a] => Ok(Cmd::Applet(a.to_string())),
        ["scale", v] => v.trim_end_matches('%').parse::<f32>().map(|s| Cmd::Scale(if s > 5.0 { s / 100.0 } else { s })).map_err(|_| format!("not a scale: {v}")),
        ["dock", "pin", app @ ..] if !app.is_empty() => Ok(Cmd::DockPin(app.join(" "))),
        ["dock", "on"] => Ok(Cmd::Dock(Some(true))),
        ["dock", "off"] => Ok(Cmd::Dock(Some(false))),
        ["dock"] | ["dock", "toggle"] => Ok(Cmd::Dock(None)),
        ["xlip"] => Ok(Cmd::Xlip),
        ["xsboard"] => Ok(Cmd::Xsboard(None)),
        ["xsboard", "stop"] => Ok(Cmd::Xsboard(Some(BoardCmd::Stop))),
        ["xsboard", "play", name @ ..] if !name.is_empty() => Ok(Cmd::Xsboard(Some(BoardCmd::Play(name.join(" "))))),
        ["wallpaper", "next"] => Ok(Cmd::Wallpaper(WallCmd::Next)),
        ["wallpaper", "prev" | "previous"] => Ok(Cmd::Wallpaper(WallCmd::Prev)),
        ["wallpaper", "picker"] => Ok(Cmd::Wallpaper(WallCmd::Picker)),
        ["wallpaper", "set", path] => Ok(Cmd::Wallpaper(WallCmd::Set(path.to_string()))),
        ["wallpaper", "auto", "on"] => Ok(Cmd::Wallpaper(WallCmd::Auto(Some(true)))),
        ["wallpaper", "auto", "off"] => Ok(Cmd::Wallpaper(WallCmd::Auto(Some(false)))),
        ["wallpaper", "auto", "toggle"] => Ok(Cmd::Wallpaper(WallCmd::Auto(None))),
        ["accent", hex] => {
            let h = hex.trim_start_matches('#');
            let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6).ok_or_else(|| format!("not a colour: {hex}"))?;
            Ok(Cmd::Accent([(v >> 16) as u8, (v >> 8) as u8, v as u8, 0xFF]))
        }
        ["bar", "open"] => Ok(Cmd::Bar(Some(true))),
        ["bar", "close"] => Ok(Cmd::Bar(Some(false))),
        ["bar", "toggle"] => Ok(Cmd::Bar(None)),
        ["status"] => Ok(Cmd::Status),
        ["pulse"] => Ok(Cmd::Pulse),
        ["window", number] => number.parse().map(Cmd::Window).map_err(|_| format!("not a window's number: {number}")),
        // (pulse says it: not for a person.)
        ["heart", from, rate, tall, uneven, gap @ ..] if gap.len() < 2 => {
            let of = |word: &str, range: std::ops::RangeInclusive<f32>| word.parse::<f32>().ok().filter(|v| range.contains(v)).ok_or_else(|| format!("not in {range:?}: {word}"));
            let from = from.parse().map_err(|_| format!("not a process: {from}"))?;
            let gap = gap.first().map(|gap| of(gap, 0.1..=10.0)).transpose()?;
            Ok(Cmd::Heart(Said { from, rate: of(rate, 1.0..=400.0)?, tall: of(tall, 0.0..=1.0)?, uneven: of(uneven, 0.0..=1.0)?, gap }))
        }
        _ => Err(format!("unknown command: {}", words.join(" "))),
    }
}

/// The socket path for this session.
pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    // A display may be an absolute socket path; keep only its file name.
    let display = display.rsplit('/').next().unwrap_or("wayland-0").to_string();
    dir.join(format!("xiq-{display}.sock"))
}

pub struct Server {
    listener: UnixListener,
    path: PathBuf,
}

impl Server {
    /// Bind the control socket. A stale socket from a crashed instance is
    /// replaced; a live one (another xiq on this display) is an error.
    pub fn bind() -> std::io::Result<Self> {
        let path = socket_path();
        if path.exists() {
            if UnixStream::connect(&path).is_ok() {
                return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, "another xiq is running on this display"));
            }
            let _ = std::fs::remove_file(&path);
        }
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, path })
    }

    pub fn fd(&self) -> RawFd {
        self.listener.as_raw_fd()
    }

    /// Accept pending clients; for each, read one request line and answer
    /// it with `handle`. A slow or silent client can't stall the bar: reads
    /// time out after 100 ms.
    pub fn serve(&self, mut handle: impl FnMut(Result<Cmd, String>) -> Result<String, String>) {
        while let Ok((mut stream, _)) = self.listener.accept() {
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
            let mut line = String::new();
            if BufReader::new(&mut stream).read_line(&mut line).is_err() {
                continue;
            }
            // The client gave up waiting (the bar was stuck) and did it
            // itself: don't do it a second time.
            if hung_up(stream.as_raw_fd()) {
                continue;
            }
            let words: Vec<&str> = line.split_whitespace().collect();
            let reply = match handle(parse(&words)) {
                Ok(s) => format!("ok {s}\n"),
                Err(e) => format!("error {e}\n"),
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    }
}

/// The peer closed its end (POLLRDHUP / POLLHUP), without waiting.
fn hung_up(fd: RawFd) -> bool {
    let mut p = libc::pollfd { fd, events: libc::POLLRDHUP, revents: 0 };
    unsafe { libc::poll(&mut p, 1, 0) > 0 && p.revents & (libc::POLLRDHUP | libc::POLLHUP) != 0 }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Client side: send `args` to the running bar, print the reply. Returns
/// the process exit code.
pub fn client(args: &[String]) -> i32 {
    if matches!(args.first().map(String::as_str), Some("-h" | "--help" | "help")) {
        println!("{USAGE}");
        return 0;
    }
    // Validate locally first, for a helpful message without a round trip.
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Err(e) = parse(&words) {
        eprintln!("xiq: {e}\n{USAGE}");
        return 2;
    }
    let path = socket_path();
    // No bar running, or one that's stuck: do it directly, so keybinds keep
    // working either way.
    let direct = || {
        let cmd = parse(&words).expect("validated above");
        match run_direct(&cmd) {
            Ok(_) => 0,
            Err(e) => {
                eprintln!("xiq: {e}");
                1
            }
        }
    };
    let mut stream = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(_) => return direct(),
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(format!("{}\n", words.join(" ")).as_bytes()).is_err() {
        eprintln!("xiq: send failed");
        return 1;
    }
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    let reply = reply.trim_end();
    if reply.is_empty() {
        // No answer in time. Hanging up first tells the bar to skip this
        // request if it gets to it later (no doing it twice).
        drop(stream);
        eprintln!("xiq: the bar didn't answer; doing it directly");
        return direct();
    }
    match reply.split_once(' ').unwrap_or((reply, "")) {
        ("ok", rest) => {
            if !rest.is_empty() {
                println!("{rest}");
            }
            0
        }
        (_, rest) => {
            eprintln!("xiq: {rest}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Cmd, String> {
        parse(&s.split_whitespace().collect::<Vec<_>>())
    }

    #[test]
    fn what_pulse_says_of_its_heart() {
        let said = Said { from: 7, rate: 63.4, tall: 0.5, uneven: 0.13, gap: Some(0.946) };
        assert_eq!(p("heart 7 63.4 0.50 0.13 0.946"), Ok(Cmd::Heart(said)));
        assert_eq!(p("heart 7 63.4 0.50 0.13"), Ok(Cmd::Heart(Said { gap: None, ..said })));
        for wrong in ["heart", "heart 7 63.4 0.5", "heart me 60 0 0", "heart 7 NaN 0 0", "heart 7 60 2 0", "heart 7 60 0 0 0", "heart 7 60 0 0 1 1"] {
            assert!(p(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn volume_commands() {
        assert_eq!(p("volume up"), Ok(Cmd::VolumeStep(5)));
        assert_eq!(p("volume down 10"), Ok(Cmd::VolumeStep(-10)));
        assert_eq!(p("volume down -10"), Ok(Cmd::VolumeStep(-10)), "sign comes from the verb");
        assert_eq!(p("volume set 40%"), Ok(Cmd::VolumeSet(40)));
        assert_eq!(p("volume toggle-mute"), Ok(Cmd::Mute(None)));
        assert!(p("volume set 400").is_err());
        assert!(p("volume set").is_err());
    }

    #[test]
    fn brightness_and_media_and_bar() {
        assert_eq!(p("brightness up"), Ok(Cmd::BrightnessStep(5)));
        assert_eq!(p("brightness set 120"), Ok(Cmd::BrightnessSet(100)), "capped at 100");
        assert_eq!(p("media prev"), Ok(Cmd::Media(Media::Previous)));
        assert_eq!(p("media seek +10"), Ok(Cmd::Media(Media::Seek { secs: 10.0, relative: true })));
        assert_eq!(p("media seek -5"), Ok(Cmd::Media(Media::Seek { secs: -5.0, relative: true })));
        assert_eq!(p("media seek 90"), Ok(Cmd::Media(Media::Seek { secs: 90.0, relative: false })));
        assert_eq!(p("bar toggle"), Ok(Cmd::Bar(None)));
        assert_eq!(p("launcher power"), Ok(Cmd::Launcher { mode: Some(crate::launcher::Mode::Power), toggle: false }));
        assert_eq!(p("launcher close"), Ok(Cmd::Launcher { mode: None, toggle: false }));
        assert_eq!(p("status"), Ok(Cmd::Status));
        assert_eq!(p("pulse"), Ok(Cmd::Pulse));
        assert_eq!(p("window 12"), Ok(Cmd::Window(12)));
        assert!(p("window").is_err() && p("window foot").is_err());
        assert!(p("frobnicate").is_err());
    }

    #[test]
    fn brightness_steps_are_perceptual() {
        // Same perceived step at any level: small raw steps when dim, big
        // when bright; never below the 2% floor; clamped at the top.
        let low = brightness_step(0.05, 5) - 0.05;
        let high = brightness_step(0.8, 5) - 0.8;
        assert!(low > 0.0 && high > low * 2.0, "dim {low} vs bright {high}");
        assert_eq!(brightness_step(0.02, -5), 0.02, "floor");
        assert_eq!(brightness_step(1.0, 5), 1.0);
        let round_trip = brightness_step(brightness_step(0.4, 5), -5);
        assert!((round_trip - 0.4).abs() < 1e-4, "up then down returns: {round_trip}");
    }

    #[test]
    fn socket_is_per_display() {
        // Only the file name of WAYLAND_DISPLAY is used.
        let name = socket_path().file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("xiq-") && name.ends_with(".sock"));
    }
}
