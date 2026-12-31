//! System services the bar reads and controls: audio volume (PipeWire via
//! `wpctl`) and display backlight (sysfs read, `brightnessctl` write).
//!
//! Volume is set with `wpctl`; brightness is read from `/sys/class/backlight`
//! and set with `brightnessctl` (sysfs is root-writable only).
//!
//! Everything is event-driven: volume follows `pactl subscribe` (re-read
//! with `wpctl` only when a sink changed), brightness follows the kernel's
//! sysfs notification on `actual_brightness`. Now playing lives in `mpris`
//! (native D-Bus).
//!
//! Writes go through one worker thread that runs commands strictly in order,
//! so a fast drag's `set-volume 40%`, `41%`, ... can never land out of order.
//! Parsers are pure and unit-tested.

pub mod arrival;
pub mod capture;
pub mod commands;
pub mod compositor;
pub mod defaults;
pub mod eq;
pub mod mpris;
pub mod niri_binds;
pub mod niri_cfg;
pub mod niri_effects;
pub mod nightlight;
pub mod notify;
#[cfg(test)]
pub mod orphan;
pub mod spectrum;
pub mod state;
pub mod steam;
pub mod tray;
pub mod wallpaper;
pub mod xlip;
pub mod xsboard;
pub mod sys;

use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Sender};

/// Runs shell-free commands sequentially off the main thread.
pub struct Runner {
    tx: Sender<Vec<String>>,
}

impl Runner {
    pub fn new() -> Self {
        let (tx, rx) = channel::<Vec<String>>();
        std::thread::spawn(move || {
            for argv in rx {
                let Some((prog, args)) = argv.split_first() else { continue };
                if let Err(e) = Command::new(prog).args(args).status() {
                    eprintln!("xiq: {prog}: {e}");
                }
            }
        });
        Self { tx }
    }

    pub fn run(&self, argv: &[&str]) {
        let _ = self.tx.send(argv.iter().map(|s| s.to_string()).collect());
    }
}

impl Default for Runner {
    fn default() -> Self {
        Self::new()
    }
}

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

/// Parse `wpctl get-volume` output: `Volume: 0.45` or `Volume: 0.45 [MUTED]`.
pub fn parse_wpctl(out: &str) -> Option<(f32, bool)> {
    let rest = out.trim().strip_prefix("Volume:")?.trim();
    let num = rest.split_whitespace().next()?.parse::<f32>().ok()?;
    Some((num, rest.contains("[MUTED]")))
}

/// Current (volume 0..=1+, muted). Blocking (~ms); called every 2 s.
pub fn read_volume() -> Option<(f32, bool)> {
    let out = Command::new("wpctl").args(["get-volume", SINK]).output().ok()?;
    parse_wpctl(&String::from_utf8_lossy(&out.stdout))
}

pub fn set_volume(r: &Runner, frac: f32) {
    let pct = (frac.clamp(0.0, 1.0) * 100.0).round() as u32;
    r.run(&["wpctl", "set-volume", SINK, &format!("{pct}%")]);
}

pub fn set_muted(r: &Runner, muted: bool) {
    r.run(&["wpctl", "set-mute", SINK, if muted { "1" } else { "0" }]);
}

/// The first backlight device, if any (laptop panel).
pub fn backlight_dir() -> Option<PathBuf> {
    let mut devs: Vec<_> = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().map(|e| e.path()).collect();
    devs.sort();
    devs.into_iter().next()
}

/// brightness / max_brightness as 0..=1.
pub fn parse_backlight(cur: &str, max: &str) -> Option<f32> {
    let c: f32 = cur.trim().parse().ok()?;
    let m: f32 = max.trim().parse().ok()?;
    (m > 0.0).then(|| (c / m).clamp(0.0, 1.0))
}

pub fn read_brightness(dir: &std::path::Path) -> Option<f32> {
    let cur = std::fs::read_to_string(dir.join("brightness")).ok()?;
    let max = std::fs::read_to_string(dir.join("max_brightness")).ok()?;
    parse_backlight(&cur, &max)
}

/// Set brightness; never fully off (Notch.qml clamps to 1..=100%).
pub fn set_brightness(r: &Runner, frac: f32) {
    let pct = (frac * 100.0).round().clamp(1.0, 100.0) as u32;
    r.run(&["brightnessctl", "-q", "set", &format!("{pct}%")]);
}

// ------------------------------------------------------------ now playing --

/// What the now-playing droplet and panel show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NowPlaying {
    /// playerctl player name (`-p` target for controls), "" if none.
    pub player: String,
    pub playing: bool,
    /// "Title — Artist" (or whichever exists), at most 40 chars.
    pub song: String,
    pub title: String,
    pub artist: String,
    /// Track length in microseconds (0 = unknown / not seekable).
    pub length_us: u64,
    /// `mpris:artUrl` (https:// or file://), "" if none.
    pub art_url: String,
}

// ------------------------------------------------------------ helpers --

/// Has the kernel kill what `command` starts when the bar ends, however it
/// ends: a killed bar runs no `Drop`. For helpers that would stay on their
/// own, never for what is to outlive the bar (apps, the lock screen). The
/// kernel counts from the thread that starts it, so that one must live as
/// long as the helper is wanted.
pub fn dies_with_us(command: &mut Command) -> &mut Command {
    let us = std::process::id();
    let tie = move || {
        // SAFETY: both calls take plain numbers and are safe between fork and
        // exec.
        if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // Had we died before that, nothing would ever end it.
        if unsafe { libc::getppid() } as u32 != us {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        Ok(())
    };
    // SAFETY: `tie` allocates nothing and takes no lock.
    unsafe { command.pre_exec(tie) }
}

// ------------------------------------------------------ ended services --

/// Whether `poll()`'s `revents` say the other end of a pipe or socket is
/// gone. It then says so on every call: stop waiting on the descriptor.
pub fn hung_up(revents: i16) -> bool {
    revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
}

// ------------------------------------------------------- volume events --

/// Follows PulseAudio/PipeWire-Pulse events (`pactl subscribe`): its stdout
/// pipe joins the main `poll()`, and the volume is re-read only when a sink
/// (or the default sink) actually changed — no periodic `wpctl`.
pub struct VolumeEvents {
    child: Child,
    stdout: ChildStdout,
    lines: crate::services::compositor::Lines,
}

impl VolumeEvents {
    /// `None` if `pactl` is not installed (callers then fall back to polling).
    pub fn spawn() -> Option<Self> {
        let mut child = dies_with_us(&mut Command::new("pactl"))
            .arg("subscribe")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        set_nonblocking(stdout.as_raw_fd());
        Some(Self { child, stdout, lines: Default::default() })
    }

    pub fn fd(&self) -> RawFd {
        self.stdout.as_raw_fd()
    }

    /// Drain events: whether the volume may have changed, and whether the
    /// devices or which of them is the default. `Err` when `pactl` exited.
    pub fn on_readable(&mut self) -> std::io::Result<(bool, bool)> {
        let lines = self.lines.drain(&mut self.stdout)?;
        Ok((lines.iter().any(|l| is_volume_event(l)), lines.iter().any(|l| is_device_event(l))))
    }
}

impl Drop for VolumeEvents {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A device came or went, or another is the default.
pub fn is_device_event(line: &str) -> bool {
    let device = line.contains(" on sink #") || line.contains(" on source #");
    line.contains(" on server") || (device && !line.contains("'change'"))
}

/// `Event 'change' on sink #70` / `... on server` (default sink switched).
pub fn is_volume_event(line: &str) -> bool {
    line.contains(" on sink #") || line.contains(" on server")
}

fn set_nonblocking(fd: RawFd) {
    unsafe {
        let fl = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);
    }
}

// ---------------------------------------------------- backlight events --

/// Watches a backlight's `actual_brightness`: the kernel's backlight core
/// calls `sysfs_notify` on it whenever the brightness changes (including
/// writes from `brightnessctl`), which `poll()` reports as `POLLPRI`.
pub struct BacklightWatch {
    file: std::fs::File,
    max: f32,
}

impl BacklightWatch {
    pub fn open(dir: &std::path::Path) -> Option<Self> {
        let max: f32 = std::fs::read_to_string(dir.join("max_brightness")).ok()?.trim().parse().ok()?;
        let file = std::fs::File::open(dir.join("actual_brightness")).ok()?;
        let me = Self { file, max };
        me.read(); // arm: sysfs only notifies after the attribute was read
        Some(me)
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// Re-read (from the start) after a notification; 0..=1.
    pub fn read(&self) -> Option<f32> {
        use std::os::unix::fs::FileExt;
        let mut buf = [0u8; 32];
        let n = self.file.read_at(&mut buf, 0).ok()?;
        let cur: f32 = std::str::from_utf8(&buf[..n]).ok()?.trim().parse().ok()?;
        (self.max > 0.0).then(|| (cur / self.max).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_follower_dies_with_a_killed_bar() {
        let test = "services::tests::the_volume_follower_dies_with_a_killed_bar";
        orphan::assert_dies_with_its_parent(test, "pactl", VolumeEvents::spawn);
    }

    #[test]
    fn wpctl_plain_and_muted() {
        assert_eq!(parse_wpctl("Volume: 0.45\n"), Some((0.45, false)));
        assert_eq!(parse_wpctl("Volume: 1.00 [MUTED]\n"), Some((1.0, true)));
        assert_eq!(parse_wpctl("garbage"), None);
    }

    #[test]
    fn volume_events_are_recognized() {
        assert!(is_volume_event("Event 'change' on sink #70"));
        assert!(is_volume_event("Event 'change' on server #0"));
        assert!(!is_volume_event("Event 'change' on client #8544"));
        assert!(!is_volume_event("Event 'new' on sink-input #12"));
        for told in ["Event 'new' on sink #70", "Event 'remove' on source #7", "Event 'change' on server #0"] {
            assert!(is_device_event(told), "{told}");
        }
        for other in ["Event 'change' on sink #70", "Event 'new' on sink-input #12", "Event 'new' on client #8"] {
            assert!(!is_device_event(other), "{other}");
        }
    }

    #[test]
    fn backlight_fraction() {
        assert_eq!(parse_backlight("99\n", "100\n"), Some(0.99));
        assert_eq!(parse_backlight("5", "0"), None);
    }
}
