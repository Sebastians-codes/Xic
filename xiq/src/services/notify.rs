//! Notification daemon: xiq owns `org.freedesktop.Notifications` (the
//! freedesktop notification spec, 1.2) on a worker thread that sleeps in
//! `poll()` on the bus and a command pipe. Incoming notifications go to the
//! main loop as [`Note`]s (images already decoded); the main loop reports
//! back when a card is gone so the `NotificationClosed` signal goes out.

use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use dbus::arg::{PropMap, RefArg};
use dbus::blocking::Connection;
use dbus::channel::MatchingReceiver;
use dbus::message::MatchRule;
use dbus::Message;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// Edge of the thumbnail and of the app icon (px).
pub const IMAGE: u32 = 64;
pub const ICON: u32 = 28;

/// Where a notification's icon comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    None,
    /// A theme icon name (resolved by the main thread's icon loader).
    Name(String),
    /// ICON² premultiplied pixels.
    Pixels(Arc<Vec<u32>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub summary: String,
    /// Markup stripped, entities decoded.
    pub body: String,
    pub icon: Icon,
    /// IMAGE² premultiplied pixels (cover-cropped), if the sender attached one.
    pub image: Option<Arc<Vec<u32>>>,
    pub critical: bool,
    /// ms before it expires (0 = never); -1 = the server's default.
    pub timeout: i32,
    /// The sender's actions as (key, label), in its order; `default` is the
    /// card's own click, the others are its buttons.
    pub actions: Vec<(String, String)>,
}

impl Note {
    /// Whether clicking the card itself invokes an action.
    pub fn has_default(&self) -> bool {
        self.actions.iter().any(|(k, _)| k == DEFAULT)
    }

    /// The actions shown as buttons (all but `default`).
    pub fn buttons(&self) -> impl Iterator<Item = &(String, String)> {
        self.actions.iter().filter(|(k, _)| k != DEFAULT)
    }
}

/// The action key invoked by clicking the card itself.
pub const DEFAULT: &str = "default";

/// The main loop's word to the server thread.
pub enum Cmd {
    /// A card is gone (`NotificationClosed`).
    Closed(u32, Reason),
    /// One of a card's actions was clicked (`ActionInvoked`).
    Action(u32, String),
}

/// Why a card went away (`NotificationClosed` reasons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
}

pub enum Event {
    Show(Note),
    /// The sender closed it (CloseNotification).
    Close(u32),
}

pub struct Notifier {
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

impl Notifier {
    pub fn spawn() -> Option<Self> {
        Self::spawn_with(run)
    }

    /// With `serve` in the thread's place: tests give it one of their own.
    pub(crate) fn spawn_with(serve: impl FnOnce(OwnedFd, Receiver<Cmd>, Sender<Event>, OwnedFd) -> Result<(), Box<dyn std::error::Error>> + Send + 'static) -> Option<Self> {
        let (wake, wake_w) = pipe()?;
        let (cmd_r, cmd_w) = pipe()?;
        let (tx, cmd_rx) = channel();
        let (ev_tx, rx) = channel();
        std::thread::Builder::new()
            .name("xiq-notify".into())
            .spawn(move || {
                if let Err(e) = serve(cmd_r, cmd_rx, ev_tx, wake_w) {
                    eprintln!("xiq: notifications: {e}");
                }
            })
            .ok()?;
        Some(Self { tx, cmd_w, rx, wake })
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    pub fn take(&self) -> Vec<Event> {
        drain(self.wake.as_raw_fd());
        self.rx.try_iter().collect()
    }

    /// A card is gone: tell the sender.
    pub fn closed(&self, id: u32, why: Reason) {
        if self.tx.send(Cmd::Closed(id, why)).is_ok() {
            poke(&self.cmd_w);
        }
    }

    /// Action `key` of card `id` was clicked: tell the sender.
    pub fn invoke(&self, id: u32, key: &str) {
        if self.tx.send(Cmd::Action(id, key.to_string())).is_ok() {
            poke(&self.cmd_w);
        }
    }
}

/// Strip markup (`<b>`, `<a href…>`, …) and decode entities.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let mut res = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(i) = rest.find('&') {
        res.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e <= 8);
        let decoded = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n if n.starts_with("#x") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        });
        match (decoded, end) {
            (Some(c), Some(e)) => {
                res.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                res.push('&');
                rest = &rest[1..];
            }
        }
    }
    res.push_str(rest);
    res.trim().to_string()
}

/// Cover-crop RGBA(A) pixels to `edge`², premultiplied.
fn cover(rgba: &[u8], w: u32, h: u32, stride: u32, channels: u32, edge: u32) -> Vec<u32> {
    let side = w.min(h).max(1);
    let (ox, oy) = ((w - side) / 2, (h - side) / 2);
    let mut out = vec![0u32; (edge * edge) as usize];
    for y in 0..edge {
        for x in 0..edge {
            let sx = ox + x * side / edge;
            let sy = oy + y * side / edge;
            let i = (sy * stride + sx * channels) as usize;
            if i + channels as usize > rgba.len() {
                continue;
            }
            let (r, g, b) = (rgba[i] as u32, rgba[i + 1] as u32, rgba[i + 2] as u32);
            let a = if channels == 4 { rgba[i + 3] as u32 } else { 255 };
            out[(y * edge + x) as usize] = a << 24 | (r * a / 255) << 16 | (g * a / 255) << 8 | (b * a / 255);
        }
    }
    out
}

/// A file path / file:// URL -> decoded image, cover-cropped to `edge`².
fn load_file(p: &str, edge: u32) -> Option<Arc<Vec<u32>>> {
    let path = p.strip_prefix("file://").unwrap_or(p);
    if !path.starts_with('/') {
        return None;
    }
    let img = crate::bar::art::decode(&std::fs::read(path).ok()?)?;
    Some(Arc::new(cover(&img.rgba, img.w, img.h, img.w * 4, 4, edge)))
}

/// The `image-data` hint: (iiibiiay) width, height, rowstride, has_alpha,
/// bits per sample, channels, data.
fn image_data(v: &dyn RefArg, edge: u32) -> Option<Arc<Vec<u32>>> {
    let mut it = v.as_iter()?;
    let w = it.next()?.as_i64()? as u32;
    let h = it.next()?.as_i64()? as u32;
    let stride = it.next()?.as_i64()? as u32;
    let _alpha = it.next()?;
    let _bits = it.next()?;
    let channels = it.next()?.as_i64()? as u32;
    let data: Vec<u8> = it.next()?.as_iter()?.filter_map(|b| b.as_u64().map(|x| x as u8)).collect();
    (w > 0 && h > 0 && channels >= 3).then(|| Arc::new(cover(&data, w, h, stride, channels, edge)))
}

fn hint<'a>(hints: &'a PropMap, keys: &[&str]) -> Option<&'a dyn RefArg> {
    keys.iter().find_map(|k| hints.get(*k)).map(|v| &*v.0 as &dyn RefArg)
}

/// The `actions` array's (key, label) pairs; a dangling key is dropped, an
/// empty label shows the key.
fn pairs(flat: Vec<String>) -> Vec<(String, String)> {
    flat.as_chunks::<2>().0.iter()
        .map(|p| {
            let label = plain(&p[1]);
            (p[0].clone(), if label.is_empty() { p[0].clone() } else { label })
        })
        .collect()
}

fn build(id: u32, app: String, icon: String, summary: String, body: String, actions: Vec<String>, hints: &PropMap, timeout: i32) -> Note {
    let critical = hint(hints, &["urgency"]).and_then(|v| v.as_u64()) == Some(2);
    let image = hint(hints, &["image-data", "image_data"])
        .and_then(|v| image_data(v, IMAGE))
        .or_else(|| hint(hints, &["image-path", "image_path"]).and_then(|v| v.as_str()).and_then(|p| load_file(p, IMAGE)));
    let icon = if icon.is_empty() {
        match hint(hints, &["icon_data"]).and_then(|v| image_data(v, ICON)) {
            Some(px) => Icon::Pixels(px),
            None => Icon::None,
        }
    } else if icon.starts_with('/') || icon.starts_with("file://") {
        load_file(&icon, ICON).map_or(Icon::None, Icon::Pixels)
    } else {
        Icon::Name(icon)
    };
    Note { id, app, summary: plain(&summary), body: plain(&body), icon, image, critical, timeout, actions: pairs(actions) }
}

enum Todo {
    Show(Note),
    Close(u32),
}

fn run(cmd_r: OwnedFd, cmds: Receiver<Cmd>, events: Sender<Event>, wake: OwnedFd) -> Result<(), Box<dyn std::error::Error>> {
    let mut ch = dbus::channel::Channel::get_private(dbus::channel::BusType::Session)?;
    ch.set_watch_enabled(true);
    let conn = Connection::from(ch);
    let reply = conn.request_name(NAME, false, true, false)?;
    if reply != dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply::PrimaryOwner {
        return Err("another notification daemon owns org.freedesktop.Notifications".into());
    }
    let todo: Arc<Mutex<Vec<Todo>>> = Arc::default();
    let next = Arc::new(AtomicU32::new(1));
    // Live ids (for CloseNotification of unknown ids: still answer).
    let live: Arc<Mutex<HashMap<u32, ()>>> = Arc::default();
    {
        let (todo, next, live) = (todo.clone(), next.clone(), live.clone());
        conn.start_receive(
            MatchRule::new_method_call(),
            Box::new(move |msg: Message, c: &Connection| {
                let member = msg.member().map(|m| m.to_string()).unwrap_or_default();
                let iface = msg.interface().map(|m| m.to_string()).unwrap_or_default();
                let reply = match (iface.as_str(), member.as_str()) {
                    (NAME, "GetCapabilities") => {
                        let caps: Vec<&str> = vec!["actions", "body", "body-markup", "icon-static", "persistence"];
                        msg.method_return().append1(caps)
                    }
                    (NAME, "GetServerInformation") => msg.method_return().append2("xiq", "xiq").append2("0.1", "1.2"),
                    (NAME, "Notify") => {
                        let mut it = msg.iter_init();
                        let app: String = it.read().unwrap_or_default();
                        let replaces: u32 = it.read().unwrap_or(0);
                        let icon: String = it.read().unwrap_or_default();
                        let summary: String = it.read().unwrap_or_default();
                        let body: String = it.read().unwrap_or_default();
                        let actions: Vec<String> = it.read().unwrap_or_default();
                        let hints: PropMap = it.read().unwrap_or_default();
                        let timeout: i32 = it.read().unwrap_or(-1);
                        let id = if replaces > 0 { replaces } else { next.fetch_add(1, Ordering::Relaxed) };
                        live.lock().unwrap().insert(id, ());
                        todo.lock().unwrap().push(Todo::Show(build(id, app, icon, summary, body, actions, &hints, timeout)));
                        msg.method_return().append1(id)
                    }
                    (NAME, "CloseNotification") => {
                        let id: u32 = msg.read1().unwrap_or(0);
                        todo.lock().unwrap().push(Todo::Close(id));
                        msg.method_return()
                    }
                    ("org.freedesktop.DBus.Introspectable", "Introspect") => msg.method_return().append1(INTROSPECT),
                    ("org.freedesktop.DBus.Peer", "Ping") => msg.method_return(),
                    _ => return true,
                };
                let _ = c.channel().send(reply);
                true
            }),
        );
    }
    let bus_fd = conn.channel().watch().fd;
    loop {
        let work: Vec<Todo> = std::mem::take(&mut *todo.lock().unwrap());
        if !work.is_empty() {
            for t in work {
                let _ = events.send(match t {
                    Todo::Show(n) => Event::Show(n),
                    Todo::Close(id) => Event::Close(id),
                });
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
            for cmd in cmds.try_iter() {
                match cmd {
                    Cmd::Closed(id, why) => {
                        live.lock().unwrap().remove(&id);
                        if let Ok(m) = Message::new_signal(PATH, NAME, "NotificationClosed") {
                            let _ = conn.channel().send(m.append2(id, why as u32));
                        }
                    }
                    Cmd::Action(id, key) => {
                        if let Ok(m) = Message::new_signal(PATH, NAME, "ActionInvoked") {
                            let _ = conn.channel().send(m.append2(id, key));
                        }
                    }
                }
            }
        }
        while conn.process(std::time::Duration::ZERO)? {}
    }
}

const INTROSPECT: &str = r#"<node><interface name="org.freedesktop.Notifications">
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u" direction="in"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
<signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
</interface></node>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_stripped_and_entities_decoded() {
        assert_eq!(plain("<b>Hi</b> &amp; <i>bye</i> &lt;3 &#x41;&#66;"), "Hi & bye <3 AB");
        assert_eq!(plain("a & b"), "a & b", "a bare ampersand stays");
        assert_eq!(plain(r#"<a href="x">link</a>"#), "link");
    }

    #[test]
    fn actions_pair_up_and_keep_their_order() {
        let flat = ["allow", "Allow", "deny", "", "open", "<b>Open</b>", "dangling"].map(String::from).to_vec();
        assert_eq!(pairs(flat), [("allow".into(), "Allow".into()), ("deny".into(), "deny".into()), ("open".into(), "Open".into())]);
    }

    #[test]
    fn cover_crops_to_a_square() {
        // 4x2 RGB: left half red, right half blue -> centre 2x2 crop.
        let px = [255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255];
        let out = cover(&px, 4, 2, 12, 3, 2);
        assert_eq!(out, [0xFFFF0000, 0xFF0000FF, 0xFFFF0000, 0xFF0000FF]);
    }
}
