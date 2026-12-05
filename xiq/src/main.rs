//! xiq — a tiny, optimized Wayland desktop shell.
//!
//! The binary is just the integration layer: connect to the compositor, run
//! one `poll()` over the Wayland socket plus a 1 Hz timerfd, and drive
//! [`AppState`]. All rendering lives in `render` (pure, tested), all protocol
//! decoding in `wayland`, buffer management in `shm`, orchestration in `app`.


mod app;
mod bar;
mod config;
mod ipc;
mod launcher;
mod lock;
mod model;
mod services;
mod ui;
mod widgets;
mod wl;

use std::error::Error;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};

use wayland_client::Connection;

use app::AppState;
use ui::render::font::{FontSet, Painter};

static STOP: AtomicBool = AtomicBool::new(false);

fn load_first(paths: &[&str]) -> Option<Painter> {
    paths.iter().find_map(|p| Painter::new(p).ok())
}

/// Everything the main loop waits on, one `poll()` for all of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Src {
    Wayland,
    Tick,
    Compositor,
    Mpris,
    Art,
    Volume,
    Backlight,
    Control,
    Icons,
    Sys,
    Peak,
    Tray,
    Notify,
    Wall,
}

fn main() -> Result<(), Box<dyn Error>> {
    // `xiq <command>`: act as the client of the running bar.
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `xiq lock`: the lock screen (its own process, not a client).
    if args.first().map(String::as_str) == Some("lock") {
        std::process::exit(lock::run(&args[1..]));
    }
    if !args.is_empty() {
        std::process::exit(ipc::client(&args));
    }
    // The bar runs as a child of a tiny supervisor (this same binary, before
    // it loads anything) that restarts it if it crashes. Over a handed-in
    // connection it runs by itself: see `supervises`.
    let set = |name| std::env::var_os(name).is_some();
    if supervises(set("XIQ_CHILD"), set("WAYLAND_SOCKET")) {
        std::process::exit(supervise());
    }

    // Control socket for keybinds (`xiq volume up`, ...) — and the single-
    // instance lock: a live xiq already holds it, so this one leaves before
    // drawing anything (exit 0: nothing for a restart loop to retry).
    let control = match ipc::Server::bind() {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            eprintln!("xiq: {e}; exiting");
            return Ok(());
        }
        Err(e) => {
            eprintln!("xiq: control socket unavailable: {e}");
            None
        }
    };

    unsafe {
        // Keep the allocator lean for a long-running, mostly idle process:
        // at most 2 malloc arenas (each worker thread would otherwise get its
        // own, each holding on to its peak), and allocations >= 128 KiB
        // (rasterizer scratch, decoded images) always go to mmap and back to
        // the OS on free (glibc's default *raises* that threshold after the
        // first big free, so such buffers then pile up in the heap).
        libc::mallopt(libc::M_ARENA_MAX, 2);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        libc::signal(libc::SIGINT, on_sig as *const () as usize);
        libc::signal(libc::SIGTERM, on_sig as *const () as usize);
    }

    let mono = load_first(&config::MONO_FONTS).ok_or("no usable mono font found")?;
    let sans = load_first(&config::SANS_FONTS).unwrap_or_else(|| {
        // Fall back to a second mono instance so the sans path never fails.
        load_first(&config::MONO_FONTS).expect("mono font vanished")
    });
    let fonts = FontSet::new(mono, sans);

    let conn = Connection::connect_to_env()?;
    let (globals, mut evq) = wayland_client::globals::registry_queue_init::<AppState>(&conn)?;
    let qh = evq.handle();

    let mut app = AppState::new(fonts);
    app.display = Some(conn.display());
    app.qh = Some(qh.clone());
    // Bind everything announced during the initial roundtrip.
    for g in globals.contents().clone_list() {
        app.on_global(globals.registry(), g.name, &g.interface, g.version, &qh);
    }

    // Fill the clock/date now instead of after the first 1 Hz tick, so the
    // first frame already has the right bump width.
    app.on_tick(&clock_string(), &date_string());

    // Live workspaces/title: niri or Hyprland, picked from the environment.
    app.backend = services::compositor::detect();
    match app.backend.as_ref().map(|b| (b.name(), b.state().clone())) {
        Some((name, initial)) => {
            // Hyprland queried its state on connect; niri's arrives on the fd.
            app.model.set_comp(&initial);
            eprintln!("xiq: compositor backend: {name}");
        }
        None => eprintln!("xiq: no supported compositor IPC (niri/Hyprland); workspaces disabled"),
    }

    app.poll_services(); // real volume/brightness on the first frame
    match app.mpris.as_ref().map(|m| m.now_playing()) {
        Some(np) => {
            // Show what's already playing at startup, without the drop-in.
            app.set_now_playing(&np);
            if np.playing {
                app.drop_reveal.set(1.0);
            }
        }
        None => eprintln!("xiq: no session D-Bus; now playing disabled"),
    }
    if app.vol_events.is_none() {
        eprintln!("xiq: pactl not found; polling volume every 2 s");
    }

    // Lock before suspend / on `loginctl lock-session` (logind).
    app::idle::start_logind();

    let tfd = timerfd_1hz();
    let wl_fd = conn.backend().poll_fd().as_raw_fd();
    let mut last = monotonic_ns();

    'outer: loop {
        if STOP.load(Ordering::Relaxed) {
            break;
        }
        let _ = evq.flush();

        // Reserve the right to read before polling (RAII: dropped on a
        // timer-only iteration, releasing the reservation).
        let guard = conn.prepare_read();
        // Sources that exist right now (each can disappear at runtime).
        let mut srcs: Vec<(Src, i32, i16)> = vec![(Src::Wayland, wl_fd, libc::POLLIN), (Src::Tick, tfd, libc::POLLIN)];
        let optional = [
            (Src::Compositor, app.backend.as_ref().map(|b| b.fd())),
            (Src::Mpris, app.mpris.as_ref().map(|m| m.fd())),
            (Src::Art, app.art_loader.as_ref().map(|a| a.fd())),
            (Src::Volume, app.vol_events.as_ref().map(|v| v.fd())),
            (Src::Control, control.as_ref().map(|c| c.fd())),
            (Src::Icons, app.icons.as_ref().map(|i| i.fd())),
            (Src::Sys, app.sys_worker.as_ref().map(|w| w.fd())),
            (Src::Peak, app.peak_fd()),
            (Src::Tray, app.tray.as_ref().map(|t| t.fd())),
            (Src::Notify, app.notifier.as_ref().map(|n| n.fd())),
            (Src::Wall, app.wall_fd()),
        ];
        srcs.extend(optional.into_iter().filter_map(|(s, fd)| Some((s, fd?, libc::POLLIN))));
        if let Some(fd) = app.backlight_watch.as_ref().map(|w| w.fd()) {
            // sysfs change notifications arrive as POLLPRI.
            srcs.push((Src::Backlight, fd, libc::POLLPRI));
        }
        let mut pfds: Vec<libc::pollfd> =
            srcs.iter().map(|&(_, fd, events)| libc::pollfd { fd, events, revents: 0 }).collect();
        // Spin at ~120 Hz while animating; otherwise block until an event or
        // the 1 Hz clock tick. Idle CPU stays ~0.
        let was_animating = app.any_active();
        // A frame still waiting (its frame callback withheld — e.g. a
        // surface under windows — or no free buffer yet) must not wait for
        // the next unrelated event: wake soon and retry.
        let timeout = if was_animating && app.only_visualizer() {
            app.ambient_wait_ms()
        } else if was_animating {
            // (Frame-rate cap: wake right when the next capped frame is due.)
            app.cap_wait_ms().unwrap_or(8)
        } else if app.frames_pending() {
            app.cap_wait_ms().map_or(20, |w| w.min(20))
        } else {
            -1
        };
        // A notification expiring: wake for it.
        let soonest = [app.next_note_deadline(), app.next_wall_deadline(), app.next_menu_deadline(), app.next_clock_deadline()].into_iter().flatten().min();
        let timeout = match soonest {
            Some(d) => {
                let ms = d.as_millis().min(60_000) as i32 + 1;
                if timeout < 0 { ms } else { timeout.min(ms) }
            }
            None => timeout,
        };
        let r = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as u64, timeout) };
        if r < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(e.into());
        }

        let ready = |s: Src| srcs.iter().zip(&pfds).any(|((src, _, _), p)| *src == s && p.revents != 0);
        if ready(Src::Wayland) {
            if let Some(g) = guard {
                match g.read() {
                    Ok(_) => {}
                    // Readable per poll(), but nothing there after all: normal,
                    // not a disconnect (treating it as one silently quit xiq).
                    Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => {
                        eprintln!("xiq: lost the compositor connection: {e}");
                        break;
                    }
                }
            }
            loop {
                match evq.dispatch_pending(&mut app) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("xiq: dispatch: {e}");
                        break 'outer;
                    }
                }
            }
        } else {
            drop(guard);
        }

        if ready(Src::Tick) {
            let mut c: u64 = 0;
            unsafe {
                libc::read(tfd, &mut c as *mut u64 as *mut _, 8);
            }
            app.on_tick(&clock_string(), &date_string());
        }

        if ready(Src::Compositor) {
            app.on_backend_readable();
        }
        if ready(Src::Mpris) {
            app.on_mpris_readable();
        }
        if ready(Src::Art) {
            app.on_art_readable();
        }
        if ready(Src::Volume) {
            app.on_volume_event();
        }
        if ready(Src::Backlight) {
            app.on_backlight_event();
        }
        if ready(Src::Icons) {
            app.on_icons_readable();
        }
        if ready(Src::Sys) {
            app.on_sys_readable();
        }
        if ready(Src::Peak) {
            app.on_peak_readable();
        }
        if ready(Src::Tray) {
            app.on_tray_readable();
        }
        if ready(Src::Notify) {
            app.on_notify_readable();
        }
        if ready(Src::Wall) {
            app.on_wall_readable();
        }
        if ready(Src::Control) {
            if let Some(c) = control.as_ref() {
                c.serve(|cmd| app.handle_ipc(cmd));
            }
        }

        // Advance animations by real elapsed time (drives the reveal slide).
        // Advance by real elapsed time — except on the first frame after the
        // loop sat idle in poll(): that gap isn't animation time, and feeding
        // it in made animations started by this wake-up (opening a panel,
        // the launcher) skip ahead or finish instantly.
        let now = monotonic_ns();
        let dt = if was_animating { (now.saturating_sub(last)) as f32 / 1e9 } else { 0.0 };
        last = now;
        let t0 = std::time::Instant::now();
        app.step(dt);
        let t1 = std::time::Instant::now();
        app.render(&qh);
        app.dbg_time(t1 - t0, t1.elapsed());
    }
    Ok(())
}

/// The running bar's pid, for the supervisor's signal handler.
static CHILD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

extern "C" fn forward_sig(sig: i32) {
    STOP.store(true, Ordering::SeqCst);
    let pid = CHILD.load(Ordering::SeqCst);
    if pid > 0 {
        unsafe { libc::kill(pid, sig) };
    }
}

/// Whether this process is to be the supervisor rather than the bar, given
/// whether it is a supervisor's child and whether it was handed a connection
/// (`WAYLAND_SOCKET`). Such a connection serves one process once: a new bar
/// on it would be refused by the compositor. Whoever handed it in (xic) has
/// to start xiq again, with a new one.
fn supervises(child: bool, handed_socket: bool) -> bool {
    !child && !handed_socket
}

/// Keep the bar up: run it (`XIQ_CHILD=1`) and restart it after a crash.
/// A clean exit (quit, SIGTERM, "another xiq is running") ends it; so do
/// five crashes in a row within 10 s of starting each (a broken build:
/// don't spin). Stop signals are passed on to the bar. Restarts re-run the
/// path xiq was started by, so they pick up a freshly installed build.
fn supervise() -> i32 {
    unsafe {
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(sig, forward_sig as *const () as usize);
        }
    }
    let exe = std::env::args_os().next().filter(|a| std::path::Path::new(a).is_absolute()).map(std::path::PathBuf::from);
    let Some(exe) = exe.or_else(|| std::env::current_exe().ok()) else { return 1 };
    let mut fails = 0;
    loop {
        let start = std::time::Instant::now();
        let mut child = match std::process::Command::new(&exe).env("XIQ_CHILD", "1").spawn() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("xiq: can't start {}: {e}", exe.display());
                return 1;
            }
        };
        CHILD.store(child.id() as i32, Ordering::SeqCst);
        let status = child.wait();
        CHILD.store(0, Ordering::SeqCst);
        if STOP.load(Ordering::SeqCst) || status.as_ref().is_ok_and(|s| s.success()) {
            return 0;
        }
        fails = if start.elapsed() < std::time::Duration::from_secs(10) { fails + 1 } else { 1 };
        if fails >= 5 {
            eprintln!("xiq: crashed {fails} times in a row; giving up");
            return 1;
        }
        eprintln!("xiq: the bar exited ({status:?}); restarting");
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

fn monotonic_ns() -> u64 {
    unsafe {
        let mut ts: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
        (ts.tv_sec as u64) * 1_000_000_000 + (ts.tv_nsec as u64)
    }
}

extern "C" fn on_sig(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

fn timerfd_1hz() -> i32 {
    unsafe {
        let fd = libc::timerfd_create(libc::CLOCK_MONOTONIC, libc::TFD_CLOEXEC);
        let mut its: libc::itimerspec = std::mem::zeroed();
        its.it_interval.tv_sec = 1;
        its.it_value.tv_sec = 1;
        libc::timerfd_settime(fd, 0, &its, std::ptr::null_mut());
        fd
    }
}

/// Reading wall-clock time is an integration concern; the model stays pure.
/// Minutes precision, matching the notch's `SystemClock.Minutes`.
fn clock_string() -> String {
    unsafe {
        let t: libc::time_t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    }
}

/// "TUE · NOV 24" — uppercase weekday, month, day, matching the notch date.
fn date_string() -> String {
    const WD: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
    const MO: [&str; 12] = [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    ];
    unsafe {
        let t: libc::time_t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        let wd = WD[tm.tm_wday.max(0).min(6) as usize];
        let mo = MO[tm.tm_mon.max(0).min(11) as usize];
        format!("{wd} · {mo} {}", tm.tm_mday)
    }
}

#[cfg(test)]
mod supervision {
    use super::supervises;

    #[test]
    fn accepts_supervising_a_bar_that_connects_by_name() {
        assert!(supervises(false, false));
        assert!(!supervises(true, false), "the bar itself");
    }

    #[test]
    fn rejects_supervising_over_a_handed_in_socket() {
        assert!(!supervises(false, true));
        assert!(!supervises(true, true));
    }
}

#[cfg(test)]
mod globals_probe {
    /// `cargo test list_globals -- --ignored --nocapture`: the compositor's
    /// protocols (e.g. is there a background-effect / blur protocol?).
    #[test]
    #[ignore]
    fn list_globals() {
        let conn = wayland_client::Connection::connect_to_env().unwrap();
        let (globals, _q) = wayland_client::globals::registry_queue_init::<crate::app::AppState>(&conn).unwrap();
        for g in globals.contents().clone_list() {
            println!("{} v{}", g.interface, g.version);
        }
    }
}
