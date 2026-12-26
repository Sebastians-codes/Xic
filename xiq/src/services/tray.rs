//! System tray (StatusNotifierItem): xiq is the session's
//! `org.kde.StatusNotifierWatcher` (and its host), so apps like Spotify and
//! Discord can register their tray icons with it. If another watcher is
//! already running, xiq reads that one instead.
//!
//! All D-Bus work runs on one worker thread that sleeps in `poll()` on the
//! bus fd and a command pipe: no wakeups while nothing happens. It sends the
//! main loop item snapshots (icons already decoded where the app ships
//! pixels or an icon file) and app menus (DBusMenu) on request.

use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dbus::arg::{RefArg, Variant};
use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
use dbus::blocking::Connection;
use dbus::channel::MatchingReceiver;
use dbus::message::MatchRule;
use dbus::Message;

/// Edge of a tray icon (px).
pub const ICON: u32 = 22;
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";
const MENU_IFACE: &str = "com.canonical.dbusmenu";
const TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq)]
pub struct TrayItem {
    /// "service|path": stable id for actions.
    pub key: String,
    pub id: String,
    pub title: String,
    /// "Active" | "Passive" | "NeedsAttention".
    pub status: String,
    /// A theme icon name (resolved by the main thread's icon loader) when
    /// no pixels came with the item.
    pub icon_name: String,
    /// ICON² premultiplied pixels, if the app sent pixels or an icon file.
    pub px: Option<Arc<Vec<u32>>>,
    pub menu: Option<String>,
    /// The program it is of; none for one that runs others (`RUNNERS`).
    pub program: String,
}

impl TrayItem {
    /// Shown in the tray (passive items and video bridges are hidden).
    pub fn visible(&self) -> bool {
        let vb = |s: &str| s.to_lowercase().replace(' ', "").contains("videobridge");
        self.status != "Passive" && !vb(&self.id) && !vb(&self.title)
    }
}

/// One row of an app's menu, flattened (submenu entries follow their
/// parent, `depth` deeper).
#[derive(Clone, Debug, PartialEq)]
pub struct MenuEntry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    /// Checkbox / radio state.
    pub check: Option<bool>,
    pub depth: u8,
    /// Opens a submenu (shown inline as a heading).
    pub submenu: bool,
}

pub enum Cmd {
    Activate { key: String, x: i32, y: i32 },
    #[allow(dead_code)] // middle click, once the pointer reports buttons
    Secondary { key: String, x: i32, y: i32 },
    /// Ask for the item's menu (answered with `Event::Menu`), or, without
    /// one, tell it to show its own context menu.
    Menu { key: String, x: i32, y: i32 },
    MenuClick { key: String, id: i32 },
    Scroll { key: String, delta: i32 },
    /// Ask for what an app offers in its menu elsewhere (always answered, with
    /// `Event::Offers`): its item's menu, and if it is Steam, by that desktop
    /// id, its games.
    Offers { key: Option<String>, steam: Option<String> },
}

pub enum Event {
    Items(Vec<TrayItem>),
    Menu { key: String, entries: Vec<MenuEntry> },
    Offers { key: Option<String>, entries: Vec<MenuEntry>, games: Vec<super::steam::Game> },
}

pub struct Tray {
    tx: Sender<Cmd>,
    cmd_w: OwnedFd,
    rx: Receiver<Event>,
    wake: OwnedFd,
}

fn pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0i32; 2];
    (unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } == 0)
        .then(|| unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

fn poke(fd: &OwnedFd) {
    unsafe { libc::write(fd.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
}

fn drain(fd: RawFd) {
    let mut sink = [0u8; 64];
    while unsafe { libc::read(fd, sink.as_mut_ptr().cast(), sink.len()) } > 0 {}
}

impl Tray {
    pub fn spawn() -> Option<Self> {
        let (wake, wake_w) = pipe()?;
        let (cmd_r, cmd_w) = pipe()?;
        let (tx, cmd_rx) = channel();
        let (ev_tx, rx) = channel();
        std::thread::Builder::new()
            .name("xiq-tray".into())
            .spawn(move || {
                if let Err(e) = run(cmd_r, cmd_rx, ev_tx, wake_w) {
                    eprintln!("xiq: tray: {e}");
                }
            })
            .ok()?;
        Some(Self { tx, cmd_w, rx, wake })
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    pub fn send(&self, c: Cmd) {
        if self.tx.send(c).is_ok() {
            poke(&self.cmd_w);
        }
    }

    pub fn take(&self) -> Vec<Event> {
        drain(self.wake.as_raw_fd());
        self.rx.try_iter().collect()
    }
}

// ----------------------------------------------------------------- worker --

#[derive(Default)]
struct State {
    /// Registered item ids as the watcher reports them ("service/path" or a
    /// bus name), in registration order.
    registered: Vec<String>,
    /// key -> (registration string, unique owner)
    owners: HashMap<String, (String, String)>,
    items: Vec<TrayItem>,
    /// Work found by the receive callbacks, done after `process` returns
    /// (blocking calls can't be made from inside a callback).
    todo: Vec<Todo>,
    ours: bool,
}

enum Todo {
    Register { sender: String, arg: String },
    Refresh(String),
    Gone(String),
    Resync,
}

/// "service|path" for a registration (`arg` is a bus name, or an object
/// path on the sender — what libappindicator sends).
fn split_reg(sender: &str, arg: &str) -> (String, String) {
    if arg.starts_with('/') {
        (sender.to_string(), arg.to_string())
    } else if let Some((svc, path)) = arg.split_once('@') {
        // "service@path", as GNOME's AppIndicator watcher lists items (path may be empty)
        let path = if path.is_empty() { "/StatusNotifierItem".to_string() } else { path.to_string() };
        (svc.to_string(), path)
    } else if let Some((svc, path)) = arg.split_once('/') {
        (svc.to_string(), format!("/{path}"))
    } else {
        (arg.to_string(), "/StatusNotifierItem".to_string())
    }
}

fn run(cmd_r: OwnedFd, cmds: Receiver<Cmd>, events: Sender<Event>, wake: OwnedFd) -> Result<(), Box<dyn std::error::Error>> {
    let mut ch = dbus::channel::Channel::get_private(dbus::channel::BusType::Session)?;
    ch.set_watch_enabled(true);
    let conn = Connection::from(ch);
    let state = Arc::new(Mutex::new(State::default()));

    let ours = matches!(
        conn.request_name(WATCHER, false, false, true)?,
        dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply::PrimaryOwner
    );
    state.lock().unwrap().ours = ours;

    // Serve the watcher interface (when we own it).
    {
        let st = state.clone();
        conn.start_receive(
            MatchRule::new_method_call(),
            Box::new(move |msg: Message, c: &Connection| {
                serve(&msg, c, &st);
                true
            }),
        );
    }
    // Item signals (icon / title / status changed).
    {
        let st = state.clone();
        // Every signal on the item interface (NewIcon, NewTitle, NewStatus...).
        let mut rule = MatchRule::new();
        rule.msg_type = Some(dbus::message::MessageType::Signal);
        rule.interface = Some(ITEM_IFACE.into());
        conn.add_match_no_cb(&rule.match_str())?;
        conn.start_receive(
            rule,
            Box::new(move |msg: Message, _: &Connection| {
                if let Some(s) = msg.sender() {
                    st.lock().unwrap().todo.push(Todo::Refresh(s.to_string()));
                }
                true
            }),
        );
    }
    // Owners vanishing (an app quit), and another watcher's signals.
    {
        let st = state.clone();
        let rule = MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged");
        conn.add_match_no_cb(&rule.match_str())?;
        conn.start_receive(
            rule,
            Box::new(move |msg: Message, _: &Connection| {
                if let (Some(name), Some(_old), Some(new)) = msg.get3::<String, String, String>() {
                    let mut s = st.lock().unwrap();
                    if new.is_empty() {
                        s.todo.push(Todo::Gone(name.clone()));
                    }
                    if name == WATCHER && !s.ours {
                        s.todo.push(Todo::Resync);
                    }
                }
                true
            }),
        );
    }
    if !ours {
        let st = state.clone();
        let mut rule = MatchRule::new_signal(WATCHER, "StatusNotifierItemRegistered");
        rule.member = None;
        conn.add_match_no_cb(&rule.match_str())?;
        conn.start_receive(
            rule,
            Box::new(move |_: Message, _: &Connection| {
                st.lock().unwrap().todo.push(Todo::Resync);
                true
            }),
        );
    }

    // Pick up what's there already.
    if ours {
        // Apps that exported an item before any watcher existed.
        let proxy = conn.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
        let (names,): (Vec<String>,) = proxy.method_call("org.freedesktop.DBus", "ListNames", ())?;
        for n in names.into_iter().filter(|n| n.starts_with("org.kde.StatusNotifierItem-")) {
            state.lock().unwrap().todo.push(Todo::Register { sender: n.clone(), arg: n });
        }
        let sig = Message::new_signal(WATCHER_PATH, WATCHER, "StatusNotifierHostRegistered")?;
        let _ = conn.channel().send(sig);
    } else {
        state.lock().unwrap().todo.push(Todo::Resync);
    }

    let bus_fd = conn.channel().watch().fd;
    loop {
        // Do queued work, publish, then sleep until the bus or a command.
        let changed = do_todo(&conn, &state);
        if changed {
            let items = state.lock().unwrap().items.clone();
            if events.send(Event::Items(items)).is_err() {
                return Ok(());
            }
            poke(&wake);
        }
        let mut pfd = [
            libc::pollfd { fd: bus_fd, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: cmd_r.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        ];
        unsafe { libc::poll(pfd.as_mut_ptr(), 2, -1) };
        if pfd[1].revents != 0 {
            drain(cmd_r.as_raw_fd());
            for c in cmds.try_iter() {
                if let Some(ev) = command(&conn, &state, c) {
                    let _ = events.send(ev);
                    poke(&wake);
                }
            }
        }
        while conn.process(Duration::ZERO)? {}
    }
}

/// Method calls to our watcher object.
fn serve(msg: &Message, c: &Connection, st: &Arc<Mutex<State>>) {
    let (iface, member) = (msg.interface().map(|s| s.to_string()), msg.member().map(|s| s.to_string()));
    let reply = match (iface.as_deref(), member.as_deref()) {
        (Some(WATCHER), Some("RegisterStatusNotifierItem")) => {
            let arg: String = msg.read1().unwrap_or_default();
            let sender = msg.sender().map(|s| s.to_string()).unwrap_or_default();
            st.lock().unwrap().todo.push(Todo::Register { sender, arg });
            msg.method_return()
        }
        (Some(WATCHER), Some("RegisterStatusNotifierHost")) => msg.method_return(),
        (Some("org.freedesktop.DBus.Properties"), Some("Get")) => {
            let (_, prop): (String, String) = msg.read2().unwrap_or_default();
            let s = st.lock().unwrap();
            match prop.as_str() {
                "RegisteredStatusNotifierItems" => msg.method_return().append1(Variant(s.registered.clone())),
                "IsStatusNotifierHostRegistered" => msg.method_return().append1(Variant(true)),
                "ProtocolVersion" => msg.method_return().append1(Variant(0i32)),
                _ => dbus::Message::error(msg, &"org.freedesktop.DBus.Error.UnknownProperty".into(), &std::ffi::CString::new("unknown property").unwrap()),
            }
        }
        (Some("org.freedesktop.DBus.Properties"), Some("GetAll")) => {
            let s = st.lock().unwrap();
            let mut m: HashMap<String, Variant<Box<dyn RefArg>>> = HashMap::new();
            m.insert("RegisteredStatusNotifierItems".into(), Variant(Box::new(s.registered.clone())));
            m.insert("IsStatusNotifierHostRegistered".into(), Variant(Box::new(true)));
            m.insert("ProtocolVersion".into(), Variant(Box::new(0i32)));
            msg.method_return().append1(m)
        }
        (Some("org.freedesktop.DBus.Introspectable"), Some("Introspect")) => msg.method_return().append1(INTROSPECT),
        (Some("org.freedesktop.DBus.Peer"), Some("Ping")) => msg.method_return(),
        _ => return, // not ours (replies to our own calls etc.)
    };
    let _ = c.channel().send(reply);
}

const INTROSPECT: &str = r#"<node><interface name="org.kde.StatusNotifierWatcher">
<method name="RegisterStatusNotifierItem"><arg name="service" type="s" direction="in"/></method>
<method name="RegisterStatusNotifierHost"><arg name="service" type="s" direction="in"/></method>
<property name="RegisteredStatusNotifierItems" type="as" access="read"/>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
<property name="ProtocolVersion" type="i" access="read"/>
<signal name="StatusNotifierItemRegistered"><arg type="s"/></signal>
<signal name="StatusNotifierItemUnregistered"><arg type="s"/></signal>
<signal name="StatusNotifierHostRegistered"/>
</interface></node>"#;

fn signal(conn: &Connection, member: &str, arg: &str) {
    if let Ok(m) = Message::new_signal(WATCHER_PATH, WATCHER, member) {
        let _ = conn.channel().send(m.append1(arg));
    }
}

/// Work queued by callbacks; true if the item list changed.
fn do_todo(conn: &Connection, st: &Arc<Mutex<State>>) -> bool {
    let todo: Vec<Todo> = std::mem::take(&mut st.lock().unwrap().todo);
    let mut changed = false;
    for t in todo {
        match t {
            Todo::Register { sender, arg } => {
                let (svc, path) = split_reg(&sender, &arg);
                let key = format!("{svc}|{path}");
                let owner = owner_of(conn, &svc).unwrap_or(sender.clone());
                let reg = if arg.starts_with('/') { format!("{svc}{path}") } else { arg.clone() };
                {
                    let mut s = st.lock().unwrap();
                    if s.owners.contains_key(&key) {
                        continue;
                    }
                    s.owners.insert(key.clone(), (reg.clone(), owner));
                    s.registered.push(reg.clone());
                }
                if let Some(item) = fetch(conn, &key, None) {
                    st.lock().unwrap().items.push(item);
                    changed = true;
                }
                if st.lock().unwrap().ours {
                    signal(conn, "StatusNotifierItemRegistered", &reg);
                }
            }
            Todo::Refresh(sender) => {
                let keys: Vec<String> = st
                    .lock().unwrap()
                    .owners
                    .iter()
                    .filter(|(_, (_, o))| *o == sender)
                    .map(|(k, _)| k.clone())
                    .collect();
                for key in keys {
                    let program = st.lock().unwrap().items.iter().find(|i| i.key == key).map(|i| i.program.clone());
                    if let Some(item) = fetch(conn, &key, program) {
                        let mut s = st.lock().unwrap();
                        if let Some(old) = s.items.iter_mut().find(|i| i.key == key) {
                            if *old != item {
                                *old = item;
                                changed = true;
                            }
                        }
                    }
                }
            }
            Todo::Gone(name) => {
                let mut s = st.lock().unwrap();
                let gone: Vec<String> = s
                    .owners
                    .iter()
                    .filter(|(k, (_, o))| *o == name || k.starts_with(&format!("{name}|")))
                    .map(|(k, _)| k.clone())
                    .collect();
                for key in gone {
                    if let Some((reg, _)) = s.owners.remove(&key) {
                        s.registered.retain(|r| *r != reg);
                        s.items.retain(|i| i.key != key);
                        changed = true;
                        if s.ours {
                            signal(conn, "StatusNotifierItemUnregistered", &reg);
                        }
                    }
                }
            }
            Todo::Resync => {
                // Another watcher: mirror its list.
                let proxy = conn.with_proxy(WATCHER, WATCHER_PATH, TIMEOUT);
                let regs: Vec<String> = proxy.get(WATCHER, "RegisteredStatusNotifierItems").unwrap_or_default();
                let known: Vec<String> = st.lock().unwrap().registered.clone();
                for r in regs.iter().filter(|r| !known.contains(r)) {
                    st.lock().unwrap().todo.push(Todo::Register { sender: String::new(), arg: r.clone() });
                }
                changed |= do_todo(conn, st);
            }
        }
    }
    changed
}

fn owner_of(conn: &Connection, name: &str) -> Option<String> {
    if name.starts_with(':') {
        return Some(name.to_string());
    }
    let proxy = conn.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
    proxy.method_call("org.freedesktop.DBus", "GetNameOwner", (name,)).ok().map(|(o,): (String,)| o)
}

fn key_parts(key: &str) -> (&str, &str) {
    key.split_once('|').unwrap_or((key, "/StatusNotifierItem"))
}

/// Programs whose name says nothing of the app they run.
const RUNNERS: [&str; 9] = ["electron", "python", "java", "node", "bwrap", "wine", "sh", "bash", "perl"];

/// The program that has a name on the bus.
fn program_of(conn: &Connection, name: &str) -> Option<String> {
    let proxy = conn.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
    let (pid,): (u32,) = proxy.method_call("org.freedesktop.DBus", "GetConnectionUnixProcessID", (name,)).ok()?;
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    program_named(&exe.file_name()?.to_string_lossy())
}

fn program_named(file: &str) -> Option<String> {
    // (One updated while it runs is " (deleted)"; python3.14 is python.)
    let file = file.trim_end_matches(" (deleted)");
    let bare = file.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    (!RUNNERS.contains(&bare)).then(|| file.to_string())
}

/// Read an item's properties; `program`: whose it is, if that is known.
fn fetch(conn: &Connection, key: &str, program: Option<String>) -> Option<TrayItem> {
    let (svc, path) = key_parts(key);
    let proxy = conn.with_proxy(svc, path, TIMEOUT);
    let props = proxy.get_all(ITEM_IFACE).ok()?;
    let s = |k: &str| props.get(k).and_then(|v| v.0.as_str()).unwrap_or("").to_string();
    let title = {
        let t = s("Title");
        // ToolTip (s a(iiay) s s): its title is the third field.
        let tip = props.get("ToolTip").and_then(|v| v.0.as_iter()).and_then(|mut it| it.nth(2)).and_then(|t| t.as_str().map(String::from));
        if t.is_empty() { tip.unwrap_or_default() } else { t }
    };
    let icon_name = s("IconName");
    let theme_path = s("IconThemePath");
    let px = icon_file(&theme_path, &icon_name).or_else(|| props.get("IconPixmap").and_then(|v| pixmap(&*v.0)));
    let menu = props.get("Menu").and_then(|v| v.0.as_str()).filter(|m| *m != "/" && !m.is_empty()).map(String::from);
    let program = program.or_else(|| program_of(conn, svc)).unwrap_or_default();
    Some(TrayItem { key: key.to_string(), id: s("Id"), title, status: s("Status"), icon_name, px, menu, program })
}

/// An icon the app shipped in its own directory (Electron / Chromium write
/// a PNG there and point `IconThemePath` at it), or an absolute path.
fn icon_file(dir: &str, name: &str) -> Option<Arc<Vec<u32>>> {
    if name.is_empty() {
        return None;
    }
    let cands: Vec<std::path::PathBuf> = if name.starts_with('/') {
        vec![name.into()]
    } else if !dir.is_empty() {
        let d = std::path::Path::new(dir);
        ["png", "svg"].iter().flat_map(|e| [d.join(format!("{name}.{e}")), d.join(format!("hicolor/22x22/apps/{name}.{e}"))]).collect()
    } else {
        return None;
    };
    let file = cands.into_iter().find(|p| p.is_file())?;
    let png = if file.extension().is_some_and(|e| e == "svg") {
        let out = std::env::temp_dir().join(format!("xiq-tray-{}.png", std::process::id()));
        let ok = std::process::Command::new("rsvg-convert")
            .args(["-w", &ICON.to_string(), "-h", &ICON.to_string(), "-o"])
            .arg(&out)
            .arg(&file)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return None;
        }
        out
    } else {
        file
    };
    let img = crate::bar::art::decode(&std::fs::read(png).ok()?)?;
    Some(Arc::new(scale_rgba(&img.rgba, img.w, img.h, false)))
}

/// The widest or highest icon taken from an app, in pixels.
const LARGEST: u32 = 1024;

/// `IconPixmap` (a(iiay), ARGB32 big-endian): the smallest at or above
/// ICON (else the largest), scaled to ICON². Those too large, or with less
/// data than their size takes, are left out: any app may offer one.
fn pixmap(v: &dyn RefArg) -> Option<Arc<Vec<u32>>> {
    let mut best: Option<(u32, u32, Vec<u8>)> = None;
    for s in v.as_iter()? {
        let mut it = s.as_iter()?;
        let side = |v: i64| u32::try_from(v).ok().filter(|side| (1..=LARGEST).contains(side));
        let (w, h) = (it.next()?.as_i64()?, it.next()?.as_i64()?);
        let data = it.next()?;
        // Before the bytes are copied; within these sides nothing overflows.
        let Some((w, h)) = side(w).zip(side(h)) else {
            continue;
        };
        let bytes: Vec<u8> = data.as_iter()?.filter_map(|b| b.as_u64().map(|x| x as u8)).collect();
        if bytes.len() < (w * h * 4) as usize {
            continue;
        }
        let better = match &best {
            None => true,
            Some((bw, _, _)) => (w >= ICON && (*bw < ICON || w < *bw)) || (*bw < ICON && w > *bw),
        };
        if better {
            best = Some((w, h, bytes));
        }
    }
    let (w, h, b) = best?;
    Some(Arc::new(scale_rgba(&b, w, h, true)))
}

/// Box-filter `w`×`h` pixels (RGBA, or ARGB if `argb`) to ICON², fitted and
/// centred, premultiplied 0xAARRGGBB.
pub fn scale_rgba(src: &[u8], w: u32, h: u32, argb: bool) -> Vec<u32> {
    let n = ICON as usize;
    let mut out = vec![0u32; n * n];
    let s = (w.max(h) as f32 / ICON as f32).max(1e-6);
    let (ow, oh) = ((w as f32 / s).round() as usize, (h as f32 / s).round() as usize);
    let (ox, oy) = ((n - ow.min(n)) / 2, (n - oh.min(n)) / 2);
    for y in 0..oh.min(n) {
        for x in 0..ow.min(n) {
            let (x0, x1) = ((x as f32 * s) as u32, (((x + 1) as f32 * s).ceil() as u32).min(w).max(1));
            let (y0, y1) = ((y as f32 * s) as u32, (((y + 1) as f32 * s).ceil() as u32).min(h).max(1));
            let mut acc = [0f32; 4]; // premultiplied r g b, a
            let mut cnt = 0f32;
            for sy in y0..y1.max(y0 + 1) {
                for sx in x0..x1.max(x0 + 1) {
                    let i = ((sy.min(h - 1) * w + sx.min(w - 1)) * 4) as usize;
                    let (r, g, b, a) = if argb { (src[i + 1], src[i + 2], src[i + 3], src[i]) } else { (src[i], src[i + 1], src[i + 2], src[i + 3]) };
                    let af = a as f32 / 255.0;
                    acc[0] += r as f32 * af;
                    acc[1] += g as f32 * af;
                    acc[2] += b as f32 * af;
                    acc[3] += a as f32;
                    cnt += 1.0;
                }
            }
            let c = |v: f32| (v / cnt).round().clamp(0.0, 255.0) as u32;
            out[(oy + y) * n + ox + x] = c(acc[3]) << 24 | c(acc[0]) << 16 | c(acc[1]) << 8 | c(acc[2]);
        }
    }
    out
}

fn command(conn: &Connection, st: &Arc<Mutex<State>>, c: Cmd) -> Option<Event> {
    let call = |key: &str, member: &str, args: (i32, i32)| {
        let (svc, path) = key_parts(key);
        let proxy = conn.with_proxy(svc, path, TIMEOUT);
        let r: Result<(), _> = proxy.method_call(ITEM_IFACE, member, args);
        r.is_ok()
    };
    match c {
        Cmd::Activate { key, x, y } => {
            if !call(&key, "Activate", (x, y)) {
                // Menu-only items (ItemIsMenu) don't activate: show the menu.
                return command(conn, st, Cmd::Menu { key, x, y });
            }
        }
        Cmd::Secondary { key, x, y } => drop(call(&key, "SecondaryActivate", (x, y))),
        Cmd::Scroll { key, delta } => {
            let (svc, path) = key_parts(&key);
            let proxy = conn.with_proxy(svc, path, TIMEOUT);
            let _: Result<(), _> = proxy.method_call(ITEM_IFACE, "Scroll", (delta, "vertical"));
        }
        Cmd::Offers { key, steam } => {
            let entries = key.as_ref().and_then(|key| {
                let menu = st.lock().unwrap().items.iter().find(|i| i.key == *key).and_then(|i| i.menu.clone());
                menu_layout(conn, key, &menu?)
            });
            let games = steam.map(|id| super::steam::last_played(&id, crate::app::GAMES)).unwrap_or_default();
            return Some(Event::Offers { key, entries: entries.unwrap_or_default(), games });
        }
        Cmd::Menu { key, x, y } => {
            let menu = st.lock().unwrap().items.iter().find(|i| i.key == key).and_then(|i| i.menu.clone());
            match menu.and_then(|m| menu_layout(conn, &key, &m)) {
                Some(entries) if !entries.is_empty() => return Some(Event::Menu { key, entries }),
                _ => drop(call(&key, "ContextMenu", (x, y))),
            }
        }
        Cmd::MenuClick { key, id } => {
            let menu = st.lock().unwrap().items.iter().find(|i| i.key == key).and_then(|i| i.menu.clone());
            if let Some(m) = menu {
                let (svc, _) = key_parts(&key);
                let proxy = conn.with_proxy(svc, m, TIMEOUT);
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
                let _: Result<(), _> = proxy.method_call(MENU_IFACE, "Event", (id, "clicked", Variant(0i32), now));
            }
        }
    }
    None
}

/// The app's menu via DBusMenu `GetLayout`, flattened.
fn menu_layout(conn: &Connection, key: &str, menu: &str) -> Option<Vec<MenuEntry>> {
    let (svc, _) = key_parts(key);
    let proxy = conn.with_proxy(svc, menu, TIMEOUT);
    let _: Result<(bool,), _> = proxy.method_call(MENU_IFACE, "AboutToShow", (0i32,));
    let call = Message::new_method_call(svc, menu, MENU_IFACE, "GetLayout").ok()?.append3(0i32, -1i32, Vec::<String>::new());
    let reply = conn.channel().send_with_reply_and_block(call, TIMEOUT).ok()?;
    let mut it = reply.iter_init();
    let _rev: u32 = it.read().ok()?;
    let layout: Box<dyn RefArg> = it.get_refarg()?;
    let mut out = Vec::new();
    // The root's children are the menu.
    let mut root = layout.as_iter()?;
    let _id = root.next();
    let _props = root.next();
    for child in root.next()?.as_iter()? {
        flatten(child, 0, &mut out);
    }
    // Trim separators at the ends / doubled.
    out.dedup_by(|a, b| a.separator && b.separator);
    while out.first().is_some_and(|e| e.separator) {
        out.remove(0);
    }
    while out.last().is_some_and(|e| e.separator) {
        out.pop();
    }
    Some(out)
}

/// One `(ia{sv}av)` node (possibly wrapped in a variant).
fn flatten(node: &dyn RefArg, depth: u8, out: &mut Vec<MenuEntry>) {
    let node = match node.as_iter() {
        // A variant wraps the struct: descend once.
        Some(mut it) if node.arg_type() == dbus::arg::ArgType::Variant => match it.next() {
            Some(inner) => return flatten(inner, depth, out),
            None => return,
        },
        _ => node,
    };
    let Some(mut it) = node.as_iter() else { return };
    let Some(id) = it.next().and_then(|v| v.as_i64()) else { return };
    let mut label = String::new();
    let (mut enabled, mut visible, mut sep, mut check, mut submenu) = (true, true, false, None, false);
    if let Some(props) = it.next().and_then(|p| p.as_iter()) {
        let kv: Vec<&dyn RefArg> = props.collect();
        for pair in kv.chunks(2) {
            let (Some(k), Some(v)) = (pair[0].as_str(), pair.get(1)) else { continue };
            let v: &dyn RefArg = match v.as_iter().and_then(|mut i| i.next()) {
                Some(inner) if v.arg_type() == dbus::arg::ArgType::Variant => inner,
                _ => *v,
            };
            match k {
                "label" => label = v.as_str().unwrap_or("").replace("__", "\u{0}").replace('_', "").replace('\u{0}', "_"),
                "enabled" => enabled = v.as_i64() != Some(0),
                "visible" => visible = v.as_i64() != Some(0),
                "type" => sep = v.as_str() == Some("separator"),
                "toggle-state" => check = Some(check.unwrap_or(false) || v.as_i64() == Some(1)),
                "toggle-type" => {
                    if v.as_str().is_some_and(|t| !t.is_empty()) {
                        check = Some(check.unwrap_or(false));
                    }
                }
                "children-display" => submenu = v.as_str() == Some("submenu"),
                _ => {}
            }
        }
    }
    if !visible {
        return;
    }
    let children: Vec<&dyn RefArg> = it.next().and_then(|c| c.as_iter()).map(|c| c.collect()).unwrap_or_default();
    let submenu = submenu || !children.is_empty();
    out.push(MenuEntry { id: id as i32, label, enabled, separator: sep, check, depth, submenu });
    for c in children {
        flatten(c, depth.saturating_add(1), out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrations_split_into_service_and_path() {
        assert_eq!(split_reg(":1.5", "/org/ayatana/NotificationItem/x"), (":1.5".into(), "/org/ayatana/NotificationItem/x".into()));
        assert_eq!(split_reg(":1.5", "org.kde.StatusNotifierItem-1-1"), ("org.kde.StatusNotifierItem-1-1".into(), "/StatusNotifierItem".into()));
        assert_eq!(split_reg("", ":1.9/org/blah"), (":1.9".into(), "/org/blah".into()));
        assert_eq!(split_reg("", ":1.9@/org/blah"), (":1.9".into(), "/org/blah".into()));
        assert_eq!(split_reg("", ":1.9@"), (":1.9".into(), "/StatusNotifierItem".into()));
    }

    #[test]
    fn a_program_is_named_unless_it_runs_others() {
        let named = |file: &str| program_named(file);
        assert_eq!(named("steam"), Some("steam".into()));
        assert_eq!(named("spotify (deleted)"), Some("spotify".into()));
        assert_eq!(named("python-launcher"), Some("python-launcher".into()), "that is an app");
        assert_eq!(["python3.14", "electron39", "java", "bash"].map(named), [None, None, None, None]);
    }

    #[test]
    fn pixmaps_scale_and_premultiply() {
        // 2x2 ARGB: opaque red, half-transparent white, ...
        let src = [255, 255, 0, 0, 128, 255, 255, 255, 255, 255, 0, 0, 128, 255, 255, 255];
        let out = scale_rgba(&src, 2, 2, true);
        assert_eq!(out.len(), (ICON * ICON) as usize);
        assert_eq!(out[0], 0xFFFF0000, "top-left is red");
        let p = out[(ICON - 1) as usize];
        assert_eq!(p >> 24, 128);
        assert_eq!((p >> 16) & 255, 128, "premultiplied");
    }

    /// Icons as an app offers them: width, height and how many bytes.
    fn offered(sizes: &[(i32, i32, usize)]) -> Vec<(i32, i32, Vec<u8>)> {
        sizes.iter().map(|&(w, h, n)| (w, h, vec![255; n])).collect()
    }

    #[test]
    fn accepts_icons_up_to_the_largest_beside_ones_that_are_not_what_they_say() {
        let edge = LARGEST as i32;
        let largest = offered(&[(edge, edge, (LARGEST * LARGEST * 4) as usize)]);
        assert_eq!(pixmap(&largest).unwrap()[0], 0xFFFFFFFF);
        let mixed = offered(&[(-1, -1, 4), (2, 2, 16), (65536, 16384, 0)]);
        assert_eq!(pixmap(&mixed).unwrap()[0], 0xFFFFFFFF, "the good one is shown");
    }

    #[test]
    fn rejects_icons_whose_size_is_not_their_datas() {
        // The first two come to 0 and 4 bytes when counted in 32 bits.
        for icon in [(65536, 16384, 0), (-1, -1, 4), (LARGEST as i32 + 1, 1, 8192), (2, 2, 15), (0, 5, 0)] {
            assert_eq!(pixmap(&offered(&[icon])), None, "{icon:?}");
        }
    }

    #[test]
    fn hides_passive_and_video_bridges() {
        let base = TrayItem { key: "k".into(), id: "x".into(), title: "X".into(), status: "Active".into(), icon_name: String::new(), px: None, menu: None, program: String::new() };
        assert!(base.visible());
        assert!(!TrayItem { status: "Passive".into(), ..base.clone() }.visible());
        assert!(!TrayItem { title: "Discord Video Bridge".into(), ..base }.visible());
    }
}
