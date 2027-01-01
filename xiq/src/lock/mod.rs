//! `xiq lock`: the lock screen, its own process (a bar crash can't touch
//! it, and the password handling stays small).
//!
//! It takes the compositor's session lock (`ext-session-lock-v1`): every
//! output gets a lock surface and nothing else shows or gets input until
//! we unlock. If this process dies while locked, the compositor stays
//! locked (recover from a TTY) — the protocol's safe failure.
//!
//! Prints `locked` on stdout once the lock is in force (the bar waits for
//! it before letting the machine suspend). One instance at a time
//! for each compositor.

mod link;
pub mod pam;
pub mod secret;
mod session;
#[cfg(test)]
mod tests;
mod view;

use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::{self, ExtSessionLockV1};

use crate::launcher::Key;
use crate::ui::render::fb::Buf;
use crate::ui::render::font::{FontSet, Painter};
use crate::wl::keyboard::Keyboard;

use secret::Secret;
use view::{Hit, Song, Status, View};

/// One output's lock surface.
struct Screen {
    /// The output's global: what its events are told apart by, as outputs
    /// come and go.
    global: u32,
    output: WlOutput,
    name: String,
    surface: Option<WlSurface>,
    lock_surface: Option<ExtSessionLockSurfaceV1>,
    size: Option<(u32, u32)>,
    bg: Vec<u32>,
    /// Its wallpaper's accent and secondary, where xiq goes by them.
    colours: Option<(crate::config::Rgba, crate::config::Rgba)>,
    /// Its buffers (two: one shown, one to draw) and which are free.
    pool: Option<Pool>,
    dirty: bool,
    /// Click targets in the last frame.
    hits: Vec<(crate::ui::render::fb::Rect, Hit)>,
}

struct Pool {
    _fd: OwnedFd,
    map: memmap2::MmapMut,
    _pool: WlShmPool,
    bufs: [WlBuffer; 2],
    busy: [bool; 2],
    w: u32,
    h: u32,
}

struct State {
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    seat: Option<WlSeat>,
    keyboard_proxy: Option<WlKeyboard>,
    manager: Option<ExtSessionLockManagerV1>,
    lock: Option<ExtSessionLockV1>,
    screens: Vec<Screen>,
    locked: bool,
    /// Another locker holds the session (or the lock was refused).
    finished: bool,
    keyboard: Keyboard,
    password: Secret,
    status: Status,
    /// When a wrong password came back (the pill shakes for a moment).
    wrong_at: Option<Instant>,
    checking: Option<Receiver<Result<(), String>>>,
    unlock: bool,
    fonts: FontSet,
    wallpapers: serde_json::Value,
    pointer: Option<WlPointer>,
    /// The screen under the pointer (its global) and where on it.
    ptr: Option<(u32, f64, f64)>,
    hover: Option<Hit>,
    /// The song playing (MPRIS) and its art.
    mpris: Option<crate::services::mpris::Mpris>,
    np: crate::services::NowPlaying,
    art_loader: Option<crate::bar::art::ArtLoader>,
    art: Option<(String, std::sync::Arc<Vec<u32>>)>,
    /// The boot lock's switches to other compositors.
    sessions: Vec<session::Compositor>,
}

fn state_dir() -> Option<PathBuf> {
    Some(crate::services::state::home()?.join("xiq"))
}

/// The wallpaper xiq shows on output `name` (its saved state).
fn wallpaper_for(w: &serde_json::Value, name: &str) -> Option<PathBuf> {
    let per = if w["per_monitor"].as_bool().unwrap_or(false) { w["monitors"][name].as_str() } else { None };
    per.or_else(|| w["current"].as_str()).map(PathBuf::from).filter(|p| p.is_file())
}

/// The accent and secondary xiq has with this wallpaper, if it goes by it.
fn colours_for(w: &serde_json::Value, path: &std::path::Path) -> Option<(crate::config::Rgba, crate::config::Rgba)> {
    use crate::services::wallpaper as walls;
    if !w["match_colours"].as_bool().unwrap_or(false) {
        return None;
    }
    // (It was made small when it was put up.)
    let palette = walls::palette(&walls::small(path)?)?;
    let picked = w["accent_picks"][path.to_string_lossy().as_ref()].as_u64().map(|k| k.min(255) as u8);
    let [r, g, b, _] = crate::config::bg();
    let (accent, second) = palette.taken(picked, [r, g, b])?;
    let solid = |[r, g, b]: [u8; 3], a| [r, g, b, a];
    Some((solid(accent, 255), solid(second, crate::config::theme_track()[3])))
}

/// "Only one of us" for this compositor: the lock file `name`, held for the
/// process's life.
fn single_instance(name: &str) -> Option<OwnedFd> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = std::ffi::CString::new(dir.join(name).into_os_string().into_encoded_bytes()).ok()?;
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_CREAT | libc::O_RDWR | libc::O_CLOEXEC, 0o600) };
    if fd < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    (unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(fd)
}

fn now_strings() -> (String, String) {
    const WD: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MO: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    unsafe {
        let t = crate::tick::now();
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (format!("{:02}:{:02}", tm.tm_hour, tm.tm_min), format!("{} {} {}", WD[tm.tm_wday as usize % 7], tm.tm_mday, MO[tm.tm_mon as usize % 12]).to_uppercase())
    }
}

/// `xiq lock`: returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let boot = args.iter().any(|a| a == "--boot");
    if !pam::installed() {
        eprintln!("xiq lock: PAM has neither an xiq-lock nor a login service; not locking — no password could unlock");
        return 2;
    }
    let Ok(password) = Secret::new() else {
        eprintln!("xiq lock: no memory for a password");
        return 1;
    };
    let handed = std::env::var_os("WAYLAND_SOCKET").is_some();
    let display = std::env::var("WAYLAND_DISPLAY").ok();
    let mut _instance = None;
    if let Some(name) = link::instance_file(handed, display.as_deref()) {
        _instance = single_instance(&name);
        if _instance.is_none() {
            eprintln!("xiq lock: another xiq lock holds {name}; leaving it to that one");
            return 0;
        }
    }
    crate::app::picker::load_theme();
    let load = |l: &[&str]| l.iter().find_map(|p| Painter::new(p).ok());
    let (Some(mono), Some(sans)) = (load(&crate::config::MONO_FONTS), load(&crate::config::SANS_FONTS).or_else(|| load(&crate::config::MONO_FONTS))) else {
        eprintln!("xiq lock: no usable font");
        return 1;
    };
    let wallpapers = state_dir()
        .and_then(|d| std::fs::read_to_string(d.join("wallpaper.json")).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let conn = match Connection::connect_to_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("xiq lock: no Wayland display: {e}");
            return 1;
        }
    };
    let Ok((globals, mut queue)) = registry_queue_init::<State>(&conn) else { return 1 };
    let qh = queue.handle();
    let mut st = State::new(password, FontSet::new(mono, sans));
    st.wallpapers = wallpapers;
    st.mpris = crate::services::mpris::Mpris::connect();
    st.art_loader = crate::bar::art::ArtLoader::spawn(crate::bar::art::Reach::Disk);
    st.sessions = if boot { session::choices() } else { Vec::new() };
    st.refresh_song();
    for g in globals.contents().clone_list() {
        st.bind(globals.registry(), g.name, &g.interface, g.version, &qh);
    }
    let _ = queue.roundtrip(&mut st); // outputs' names
    if !st.ask_lock(&qh) {
        eprintln!("xiq lock: the compositor has no session lock (ext-session-lock-v1)");
        return 1;
    }

    let mut announced = false;
    let mut connected = true;
    while connected && !st.unlock && !st.finished {
        if st.locked && !announced {
            announced = true;
            println!("locked");
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }
        st.poll_auth();
        st.render(&qh);
        let _ = conn.flush();
        // Wake for Wayland events, the next clock minute, a shaking pill or
        // a pending password check.
        let busy = st.checking.is_some() || st.wrong_at.is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        let timeout = if busy { 16 } else { 1000 };
        let Some(guard) = queue.prepare_read() else {
            let _ = queue.dispatch_pending(&mut st);
            continue;
        };
        let fd = guard.connection_fd().as_raw_fd();
        let mut pfds = vec![libc::pollfd { fd, events: libc::POLLIN, revents: 0 }];
        let extra: Vec<i32> = [st.mpris.as_ref().map(|m| m.fd()), st.art_loader.as_ref().map(|l| l.fd())].into_iter().flatten().collect();
        pfds.extend(extra.iter().map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }));
        let r = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as u64, timeout) };
        if r > 0 && pfds[0].revents != 0 {
            connected = link::read(guard);
        } else {
            drop(guard);
        }
        if pfds[1..].iter().any(|p| p.revents != 0) {
            st.on_media();
        }
        // The art worker, if its pipe hung up (the player's bus says so
        // itself in `on_media`).
        if pfds[1..].iter().any(|p| Some(p.fd) == st.art_loader.as_ref().map(|l| l.fd()) && crate::services::hung_up(p.revents)) {
            st.art_loader = None;
        }
        if queue.dispatch_pending(&mut st).is_err() {
            break;
        }
        if busy {
            for s in &mut st.screens {
                s.dirty = true;
            }
        }
        st.tick_minute();
    }
    if st.unlock {
        if let Some(l) = st.lock.take() {
            l.unlock_and_destroy();
        }
        for s in &st.screens {
            if let Some(ls) = &s.lock_surface {
                ls.destroy();
            }
        }
        let _ = queue.roundtrip(&mut st);
        return 0;
    }
    if !connected && !st.finished {
        eprintln!("xiq lock: the compositor is gone");
        return 1;
    }
    if st.finished && !st.locked {
        eprintln!("xiq lock: the session couldn't be locked (another locker?)");
        return 1;
    }
    0
}

impl State {
    fn new(password: Secret, fonts: FontSet) -> Self {
        State {
            compositor: None,
            shm: None,
            seat: None,
            keyboard_proxy: None,
            manager: None,
            lock: None,
            screens: Vec::new(),
            locked: false,
            finished: false,
            keyboard: Keyboard::default(),
            password,
            status: Status::Idle,
            wrong_at: None,
            checking: None,
            unlock: false,
            fonts,
            wallpapers: Default::default(),
            pointer: None,
            ptr: None,
            hover: None,
            mpris: None,
            np: Default::default(),
            art_loader: None,
            art: None,
            sessions: Vec::new(),
        }
    }

    /// Asks for the session lock and covers every output. False where the
    /// compositor has no session lock.
    fn ask_lock(&mut self, qh: &QueueHandle<Self>) -> bool {
        let Some(manager) = self.manager.clone() else { return false };
        self.lock = Some(manager.lock(qh, ()));
        for i in 0..self.screens.len() {
            self.make_surface(i, qh);
        }
        true
    }

    fn bind(&mut self, reg: &WlRegistry, name: u32, iface: &str, version: u32, qh: &QueueHandle<Self>) {
        match iface {
            "wl_compositor" => self.compositor = Some(reg.bind(name, version.min(5), qh, ())),
            "wl_shm" => self.shm = Some(reg.bind(name, 1, qh, ())),
            "wl_seat" if self.seat.is_none() => self.seat = Some(reg.bind(name, version.min(7), qh, ())),
            "wl_output" => {
                let output: WlOutput = reg.bind(name, version.min(4), qh, name);
                self.screens.push(Screen { global: name, output, name: String::new(), surface: None, lock_surface: None, size: None, bg: Vec::new(), colours: None, pool: None, dirty: true, hits: Vec::new() });
            }
            "ext_session_lock_manager_v1" => self.manager = Some(reg.bind(name, 1, qh, ())),
            _ => {}
        }
    }

    fn make_surface(&mut self, i: usize, qh: &QueueHandle<Self>) {
        let (Some(comp), Some(lock)) = (self.compositor.clone(), self.lock.clone()) else { return };
        let s = &mut self.screens[i];
        if s.surface.is_some() {
            return;
        }
        let surface = comp.create_surface(qh, ());
        let ls = lock.get_lock_surface(&surface, &s.output, qh, s.global);
        s.surface = Some(surface);
        s.lock_surface = Some(ls);
    }

    /// Output `global` is gone: its surfaces go with it. The lock stays; the
    /// compositor keeps covered whatever comes in its place until that has a
    /// surface of ours.
    fn remove_output(&mut self, global: u32) {
        let Some(at) = self.screens.iter().position(|s| s.global == global) else { return };
        let s = self.screens.remove(at);
        if let Some(ls) = s.lock_surface {
            ls.destroy();
        }
        if let Some(surface) = s.surface {
            surface.destroy();
        }
        if s.output.version() >= 3 {
            s.output.release();
        }
        if self.ptr.is_some_and(|p| p.0 == global) {
            self.ptr = None;
            self.update_hover();
        }
    }

    fn screen_mut(&mut self, global: u32) -> Option<&mut Screen> {
        self.screens.iter_mut().find(|s| s.global == global)
    }

    /// Every output shows it all (the password box too): which of them is
    /// lit, or stays, is not something a client can know.
    fn redraw(&mut self) {
        for s in &mut self.screens {
            s.dirty = true;
        }
    }

    fn tick_minute(&mut self) {
        static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        let (c, _) = now_strings();
        let mut l = LAST.lock().unwrap();
        if *l != c {
            *l = c;
            self.redraw();
        }
    }

    fn on_key(&mut self, k: Key) {
        if self.checking.is_some() {
            return; // (typing waits for the answer)
        }
        if self.status == Status::Wrong {
            self.status = Status::Idle;
        }
        match k {
            Key::Text(t) => self.password.push(t),
            Key::Backspace => self.password.pop(),
            Key::BackWord | Key::BackAll | Key::Escape => self.password.clear(),
            Key::Enter if !self.password.is_empty() => {
                let Ok(fresh) = Secret::new() else { return };
                let pw = std::mem::replace(&mut self.password, fresh);
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let r = pam::authenticate(&pw);
                    drop(pw);
                    let _ = tx.send(r);
                });
                self.checking = Some(rx);
                self.status = Status::Checking;
            }
            _ => {}
        }
        self.redraw();
    }

    fn poll_auth(&mut self) {
        let Some(rx) = &self.checking else { return };
        match rx.try_recv() {
            Ok(Ok(())) => {
                self.checking = None;
                self.unlock = true;
            }
            Ok(Err(e)) => {
                eprintln!("xiq lock: {e}");
                self.checking = None;
                self.status = Status::Wrong;
                self.wrong_at = Some(Instant::now());
                self.redraw();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(_) => {
                self.checking = None;
                self.status = Status::Wrong;
            }
        }
    }

    /// Player or art news.
    fn on_media(&mut self) {
        let changed = match self.mpris.as_mut().map(|m| m.on_readable()) {
            Some(Err(())) => {
                eprintln!("xiq lock: session bus closed; now playing disabled");
                self.mpris = None;
                false
            }
            read => read == Some(Ok(true)),
        };
        if changed {
            self.refresh_song();
        }
        if let Some(l) = &self.art_loader {
            for (url, img) in l.take() {
                if url == self.np.art_url {
                    if let Some(img) = img {
                        let n = 256;
                        self.art = Some((url, std::sync::Arc::new(crate::bar::art::cover_square(&img, n))));
                        self.redraw();
                    }
                }
            }
        }
    }

    fn refresh_song(&mut self) {
        let Some(m) = &self.mpris else { return };
        let np = m.now_playing();
        if np.art_url != self.np.art_url && !np.art_url.is_empty() {
            if let Some(l) = &self.art_loader {
                l.request(&np.art_url);
            }
        }
        self.np = np;
        self.redraw();
    }

    /// The click target under the pointer.
    fn hit(&self) -> Option<Hit> {
        let (global, x, y) = self.ptr?;
        let (x, y) = (x as u32, y as u32);
        let screen = self.screens.iter().find(|s| s.global == global)?;
        screen.hits.iter().find(|(r, _)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom()).map(|(_, h)| *h)
    }

    fn click(&mut self) {
        let Some(hit) = self.hit() else { return };
        let player = self.np.player.clone();
        match hit {
            Hit::Prev => self.mpris.iter().for_each(|m| m.previous(&player)),
            Hit::PlayPause => self.mpris.iter().for_each(|m| m.play_pause(&player)),
            Hit::Next => self.mpris.iter().for_each(|m| m.next(&player)),
            Hit::Session(at) => {
                if let Some(&to) = self.sessions.get(usize::from(at)) {
                    session::switch(to, state_dir());
                }
            }
        }
    }

    fn update_hover(&mut self) {
        let h = self.hit();
        if h != self.hover {
            self.hover = h;
            self.redraw();
        }
    }

    fn caps(&self) -> bool {
        self.keyboard.caps()
    }

    fn render(&mut self, qh: &QueueHandle<Self>) {
        let (clock, date) = now_strings();
        let shake = self.wrong_at.map_or(0.0, |t| {
            let s = t.elapsed().as_secs_f32();
            if s > 0.45 { 0.0 } else { (s * 55.0).sin() * 14.0 * (1.0 - s / 0.45) }
        });
        let caps = self.caps();
        let shm = self.shm.clone();
        let labels: Vec<&str> = self.sessions.iter().map(|c| c.label()).collect();
        for i in 0..self.screens.len() {
            let s = &mut self.screens[i];
            let (Some((w, h)), true, Some(surface)) = (s.size, s.dirty, s.surface.clone()) else { continue };
            let Some(shm) = shm.as_ref() else { return };
            if s.pool.as_ref().is_none_or(|p| p.w != w || p.h != h) {
                s.pool = Pool::new(shm, w, h, qh, s.global);
            }
            if s.bg.len() != (w * h) as usize {
                let wallpaper = wallpaper_for(&self.wallpapers, &s.name);
                s.bg = view::background(wallpaper.as_deref(), w, h);
                s.colours = wallpaper.and_then(|path| colours_for(&self.wallpapers, &path));
            }
            let Some(pool) = s.pool.as_mut() else { continue };
            let Some(slot) = pool.busy.iter().position(|b| !b) else { continue };
            let song = (!self.np.player.is_empty()).then(|| Song {
                title: if self.np.title.is_empty() { "Unknown" } else { &self.np.title },
                artist: &self.np.artist,
                playing: self.np.playing,
                art: self.art.as_ref().filter(|(u, _)| *u == self.np.art_url).map(|(_, px)| (px, 256)),
            });
            let v = View {
                clock: &clock,
                date: &date,
                typed: self.password.count(),
                status: self.status,
                caps,
                shake,
                song,
                sessions: &labels,
                hover: self.hover,
            };
            let n = (w * h) as usize;
            let px = unsafe { std::slice::from_raw_parts_mut(pool.map.as_mut_ptr().add(slot * n * 4) as *mut u32, n) };
            let mut b = Buf::new(px, w, h, w);
            crate::config::set_wall_colours(s.colours);
            s.hits = view::frame(&mut b, &s.bg, w, h, &v, &self.fonts);
            crate::config::set_wall_colours(None);
            pool.busy[slot] = true;
            surface.attach(Some(&pool.bufs[slot]), 0, 0);
            surface.damage_buffer(0, 0, w as i32, h as i32);
            surface.commit();
            s.dirty = false;
        }
    }
}

impl Pool {
    fn new(shm: &WlShm, w: u32, h: u32, qh: &QueueHandle<State>, screen: u32) -> Option<Self> {
        // Sealed and whole pages: a compositor may read it where it is.
        let size = ((w * h * 4) as usize * 2).next_multiple_of(crate::wl::shm::PAGE);
        let fd = crate::wl::shm::memory(size, true).ok()?;
        let map = unsafe { memmap2::MmapMut::map_mut(fd.as_raw_fd()) }.ok()?;
        let pool = shm.create_pool(fd.as_fd(), size as i32, qh, ());
        let mk = |k: usize| pool.create_buffer((k as u32 * w * h * 4) as i32, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, qh, (screen, k));
        let bufs = [mk(0), mk(1)];
        Some(Pool { _fd: fd, map, _pool: pool, bufs, busy: [false; 2], w, h })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        for b in &self.bufs {
            b.destroy();
        }
        self._pool.destroy();
    }
}

// --- Wayland events --------------------------------------------------------

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(st: &mut Self, reg: &WlRegistry, ev: wl_registry::Event, _: &GlobalListContents, _: &Connection, qh: &QueueHandle<Self>) {
        match ev {
            // A monitor plugged in while locked: lock it too.
            wl_registry::Event::Global { name, interface, version } => {
                st.bind(reg, name, &interface, version, qh);
                if interface == "wl_output" && st.lock.is_some() {
                    let i = st.screens.len() - 1;
                    st.make_surface(i, qh);
                }
            }
            wl_registry::Event::GlobalRemove { name } => st.remove_output(name),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for State {
    fn event(st: &mut Self, out: &WlOutput, ev: wl_output::Event, _: &u32, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Name { name } = ev {
            if let Some(s) = st.screens.iter_mut().find(|s| &s.output == out) {
                s.name = name;
            }
        }
    }
}

impl Dispatch<ExtSessionLockV1, ()> for State {
    fn event(st: &mut Self, _: &ExtSessionLockV1, ev: ext_session_lock_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            ext_session_lock_v1::Event::Locked => st.locked = true,
            ext_session_lock_v1::Event::Finished => st.finished = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, u32> for State {
    fn event(st: &mut Self, ls: &ExtSessionLockSurfaceV1, ev: ext_session_lock_surface_v1::Event, global: &u32, _: &Connection, _: &QueueHandle<Self>) {
        if let ext_session_lock_surface_v1::Event::Configure { serial, width, height } = ev {
            ls.ack_configure(serial);
            if let Some(s) = st.screen_mut(*global) {
                s.size = Some((width.max(1), height.max(1)));
                s.dirty = true;
            }
        }
    }
}

impl Dispatch<WlBuffer, (u32, usize)> for State {
    fn event(st: &mut Self, _: &WlBuffer, ev: wl_buffer::Event, key: &(u32, usize), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = ev {
            if let Some(p) = st.screen_mut(key.0).and_then(|s| s.pool.as_mut()) {
                p.busy[key.1] = false;
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(st: &mut Self, seat: &WlSeat, ev: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = ev {
            if caps.contains(wl_seat::Capability::Keyboard) && st.keyboard_proxy.is_none() {
                st.keyboard_proxy = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Pointer) && st.pointer.is_none() {
                st.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(st: &mut Self, _: &WlKeyboard, ev: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } => st.keyboard.set_keymap(fd, size),
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => {
                if let Some(k) = st.keyboard.press(key) {
                    st.on_key(k);
                }
            }
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Released), .. } => st.keyboard.release(key),
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                st.keyboard.set_modifiers(mods_depressed, mods_latched, mods_locked, group);
                st.redraw(); // (Caps Lock may have changed)
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => st.keyboard.set_repeat(rate, delay),
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(st: &mut Self, _: &WlPointer, ev: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_pointer::Event::Enter { surface, surface_x, surface_y, .. } => {
                st.ptr = st.screens.iter().find(|s| s.surface.as_ref() == Some(&surface)).map(|s| (s.global, surface_x, surface_y));
                st.update_hover();
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                if let Some(p) = st.ptr.as_mut() {
                    (p.1, p.2) = (surface_x, surface_y);
                }
                st.update_hover();
            }
            wl_pointer::Event::Leave { .. } => {
                st.ptr = None;
                st.update_hover();
            }
            wl_pointer::Event::Button { state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => st.click(),
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(State: ignore WlCompositor);
wayland_client::delegate_noop!(State: ignore WlSurface);
wayland_client::delegate_noop!(State: ignore WlShm);
wayland_client::delegate_noop!(State: ignore WlShmPool);
wayland_client::delegate_noop!(State: ignore ExtSessionLockManagerV1);
