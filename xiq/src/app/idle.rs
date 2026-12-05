//! Idle and sleep (what hypridle did): lock after a while idle, screens off
//! a little later (any input brings them back), lock before suspend,
//! screens on after resume. The lock itself is `xiq lock` (its own
//! process, see `crate::lock`).
//!
//! Idle comes from the compositor (`ext-idle-notify-v1`, which also honours
//! idle inhibitors: a playing video keeps it awake); sleep and `loginctl
//! lock-session` from logind, on a thread of its own (system bus).

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{self, ExtIdleNotificationV1};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

use super::*;
use crate::app::session;

/// Lock-after choices (minutes, 0 = never) and screens-off (minutes after
/// the lock, 0 = never), as Settings offers them.
pub const LOCK_CHOICES: [u32; 6] = [0, 2, 5, 10, 15, 30];
pub const OFF_CHOICES: [u32; 4] = [0, 1, 2, 5];

/// Saved idle settings (`$XDG_STATE_HOME/xiq/idle.json`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdlePrefs {
    pub lock_min: u32,
    pub off_min: u32,
}

impl Default for IdlePrefs {
    fn default() -> Self {
        Self { lock_min: 5, off_min: 1 }
    }
}

fn prefs_file() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|b| b.join("xiq/idle.json"))
}

impl IdlePrefs {
    pub fn load() -> Self {
        let v: serde_json::Value = prefs_file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let d = Self::default();
        Self {
            lock_min: v["lock_min"].as_u64().map_or(d.lock_min, |m| m as u32),
            off_min: v["off_min"].as_u64().map_or(d.off_min, |m| m as u32),
        }
    }

    pub fn save(&self) {
        let Some(p) = prefs_file() else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::json!({ "lock_min": self.lock_min, "off_min": self.off_min }).to_string()).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

/// What an idle notification is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleKind {
    Lock,
    ScreensOff,
}

/// The path xiq was started by (a fresh build after a reinstall), else the
/// running executable.
fn exe() -> Option<PathBuf> {
    std::env::args_os().next().map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::current_exe().ok())
}

/// Start `xiq lock` (it keeps only one instance). With `wait`, return once
/// it reports the session locked (or after a few seconds): before suspend.
/// On xic only a locker xic starts may lock: it is asked to.
pub fn spawn_lock(wait: bool) {
    if crate::services::compositor::xic::lock(wait.then_some(Duration::from_secs(3))) {
        return;
    }
    let Some(exe) = exe() else { return };
    let Ok(mut child) = Command::new(exe).arg("lock").stdin(Stdio::null()).stdout(Stdio::piped()).spawn() else {
        eprintln!("xiq: couldn't start the lock");
        return;
    };
    let out = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Some(out) = out {
            let mut line = String::new();
            let _ = BufReader::new(out).read_line(&mut line);
            let _ = tx.send(());
        }
        let _ = child.wait(); // (reaped when it exits: unlocked)
    });
    if wait {
        let _ = rx.recv_timeout(Duration::from_secs(3));
    }
}

/// Screens on / off through the compositor running.
pub fn screens(on: bool) {
    let argv: &[&str] = if std::env::var_os("NIRI_SOCKET").is_some() {
        if on { &["niri", "msg", "action", "power-on-monitors"] } else { &["niri", "msg", "action", "power-off-monitors"] }
    } else if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        if on { &["hyprctl", "dispatch", "dpms", "on"] } else { &["hyprctl", "dispatch", "dpms", "off"] }
    } else {
        return;
    };
    let _ = Command::new(argv[0]).args(&argv[1..]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|mut c| {
        std::thread::spawn(move || c.wait());
    });
}

/// Idle / sleep locking is ours to do: the lock can unlock (its PAM file
/// is in place) and hypridle isn't doing it already (two lockers fight).
pub fn active() -> bool {
    crate::lock::pam::installed()
        && !Command::new("pgrep").args(["-x", "hypridle"]).stdout(Stdio::null()).status().is_ok_and(|s| s.success())
}

impl AppState {
    /// (Re)arm the idle notifications for the current settings.
    pub(crate) fn setup_idle(&mut self, qh: &QueueHandle<AppState>) {
        for n in self.idle_notes.drain(..) {
            n.destroy();
        }
        static ACTIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ACTIVE.get_or_init(active) {
            return;
        }
        let (Some(mgr), Some(seat)) = (self.idle_mgr.as_ref(), self.seat.as_ref()) else { return };
        let p = self.idle_prefs;
        if p.lock_min > 0 {
            self.idle_notes.push(mgr.get_idle_notification(p.lock_min * 60_000, seat, qh, IdleKind::Lock));
            if p.off_min > 0 {
                self.idle_notes.push(mgr.get_idle_notification((p.lock_min + p.off_min) * 60_000, seat, qh, IdleKind::ScreensOff));
            }
        }
    }

    pub(super) fn set_idle_prefs(&mut self, p: IdlePrefs) {
        self.idle_prefs = p;
        p.save();
        if let Some(qh) = self.qh.clone() {
            self.setup_idle(&qh);
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, IdleKind> for AppState {
    fn event(_: &mut Self, _: &ExtIdleNotificationV1, ev: ext_idle_notification_v1::Event, kind: &IdleKind, _: &Connection, _: &QueueHandle<Self>) {
        match (ev, kind) {
            (ext_idle_notification_v1::Event::Idled, IdleKind::Lock) => spawn_lock(false),
            (ext_idle_notification_v1::Event::Idled, IdleKind::ScreensOff) => screens(false),
            (ext_idle_notification_v1::Event::Resumed, IdleKind::ScreensOff) => screens(true),
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(AppState: ignore ExtIdleNotifierV1);

/// Set by xic for what it starts while it runs in a window of another
/// compositor.
const NESTED: &str = "XIC_NESTED";

const DEST: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MGR: &str = "org.freedesktop.login1.Manager";
const ASK: Duration = Duration::from_secs(5);

/// logind on the system bus, for finding our session.
struct Bus<'a>(&'a dbus::blocking::Connection);

impl Bus<'_> {
    fn path(&self, method: &str, argument: impl dbus::arg::AppendAll) -> Option<String> {
        let manager = self.0.with_proxy(DEST, PATH, ASK);
        let found: Result<(dbus::Path<'static>,), _> = manager.method_call(MGR, method, argument);
        found.ok().map(|(path,)| path.to_string())
    }
}

impl session::Logind for Bus<'_> {
    fn by_pid(&self, pid: u32) -> Option<String> {
        self.path("GetSessionByPID", (pid,))
    }

    fn by_id(&self, id: &str) -> Option<String> {
        self.path("GetSession", (id,))
    }

    fn display(&self, uid: u32) -> Option<String> {
        use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
        let user = self.path("GetUser", (uid,))?;
        let proxy = self.0.with_proxy(DEST, user, ASK);
        let (id, path): (String, dbus::Path<'static>) = proxy.get("org.freedesktop.login1.User", "Display").ok()?;
        session::display_path(&id, &path)
    }
}

/// logind, on a thread: lock before suspend (holding a "delay" inhibitor
/// until the lock is up), screens on after resume, and lock on `loginctl
/// lock-session` (the session's Lock signal).
pub fn start_logind() {
    if !session::wanted(std::env::var_os(NESTED).as_deref(), active) {
        return;
    }
    std::thread::Builder::new()
        .name("xiq-logind".into())
        .spawn(|| {
            if let Err(e) = logind_loop() {
                eprintln!("xiq: logind: {e}");
            }
        })
        .ok();
}

fn logind_loop() -> Result<(), Box<dyn std::error::Error>> {
    use dbus::message::MessageType;
    let bus = dbus::blocking::Connection::new_system()?;
    let mgr = bus.with_proxy(DEST, PATH, ASK);
    bus.add_match_no_cb("type='signal',interface='org.freedesktop.login1.Manager',member='PrepareForSleep'")?;
    // Our session (its Lock signal is for us); sleeping needs none.
    let named = std::env::var("XDG_SESSION_ID").ok();
    // SAFETY: no arguments, and it cannot fail.
    let uid = unsafe { libc::getuid() };
    match session::find(&Bus(&bus), std::process::id(), named.as_deref(), uid) {
        Some(ours) => {
            bus.add_match_no_cb(&format!("type='signal',interface='org.freedesktop.login1.Session',member='Lock',path='{ours}'"))?;
        }
        None => eprintln!("xiq: logind: no session of ours: locking before suspend, but not on `loginctl lock-session`"),
    }
    let inhibit = || -> Option<dbus::arg::OwnedFd> {
        let r: Result<(dbus::arg::OwnedFd,), _> = mgr.method_call(MGR, "Inhibit", ("sleep", "xiq", "lock the screen before suspending", "delay"));
        r.ok().map(|(fd,)| fd)
    };
    let mut held = inhibit();
    loop {
        bus.channel().read_write(Some(Duration::from_secs(3600))).map_err(|_| "system bus closed")?;
        while let Some(msg) = bus.channel().pop_message() {
            if msg.msg_type() != MessageType::Signal {
                continue;
            }
            match msg.member().as_deref() {
                Some("PrepareForSleep") => {
                    if msg.read1::<bool>().unwrap_or(false) {
                        // Going down: lock, wait for it to be up, then let go.
                        spawn_lock(true);
                        held = None;
                    } else {
                        screens(true);
                        held = inhibit();
                    }
                }
                Some("Lock") => spawn_lock(false),
                _ => {}
            }
        }
        let _ = &held;
    }
}
