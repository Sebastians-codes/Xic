//! The xic binary: arguments and backend choice. Thin; the work lives in the
//! library and the workspace crates.
#![deny(unsafe_code)]

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;

use xic::args::{self, Command};
use xic::backend::clip;
use xic::backend::clock::Clock;
use xic::backend::control::client::{self, Named};
use xic::backend::copies;
use xic::backend::desktop_entries;
use xic::backend::drm::vt;
use xic::backend::gpu_choice;
use xic::backend::helper;
use xic::backend::limits;
use xic::backend::log_writer;
use xic::backend::nested::{Nested, host_socket};
use xic::backend::priority;
use xic::backend::screencast;
use xic::backend::shot;
use xic::backend::signals::Signals;
use xic::backend::state_file;
use xic::backend::tty::{
    self,
    open::{self, Wanted},
};
use xic::backend::udev;
use xic::backend::xcursor::Themes;
use xic::control::Request;
use xic::event_loop::EventLoop;
use xic::event_loop::hardware::Hardware;
use xic::game;
use xic::log::{self, Level};
use xic::render::choice::{self, Preference};
use xic::server::Settings;
use xic::{config, desktop, record};

fn main() -> ExitCode {
    helper::take_name(std::env::args_os().nth(1).as_deref());
    log::init();
    xic::latency::init();
    let command = match args::parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            xic::log!(Level::Error, "{error}\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    // Running, the log is written off the loop; asked something, at once.
    let running = matches!(command, Command::Run { .. } | Command::Tty { probe: false });
    if running && let Err(error) = log_writer::start() {
        xic::log!(Level::Warn, "the log is written in the loop: {error}");
    }
    let done = match command {
        Command::Run { demo, chosen } if demo == 0 && !chosen && on_a_terminal() => tty(false),
        Command::Run { demo, .. } => nested(demo),
        Command::Tty { probe } => tty(probe),
        Command::Portal => screencast::run(),
        Command::Shot(cut) => shot::run(&cut),
        Command::Copies => copies::run(),
        Command::Clip(wanted) => clip::run(&wanted),
        Command::Record(wanted) => clip::record::run(&wanted),
        Command::Sound(wanted) => clip::alone::run(wanted),
        Command::RestoreTerminal => vt::restore(),
        Command::Replay { file, dump, until } => replay(&file, dump, until),
        Command::Version => say_version(),
        Command::Ask(request) => ask(&request),
    };
    let status = match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    };
    log_writer::stop();
    status
}

fn nested(demo: u32) -> io::Result<()> {
    let variable = |name| std::env::var(name).ok();
    let path = host_socket(
        variable("WAYLAND_DISPLAY").as_deref(),
        variable("XDG_RUNTIME_DIR").as_deref(),
    )?;
    let mut host = Nested::new(UnixStream::connect(path)?, Clock::real())?;
    // Only once the host has answered: until there is a loop to read them,
    // signals must end us as usual.
    let signals = Signals::take()?;
    let wanted = choice::preference(variable(config::RENDERER_VARIABLE).as_deref())
        .map_err(io::Error::other)?;
    if wanted == Preference::Vulkan {
        let named = variable(config::GPU_VARIABLE);
        let named = gpu_choice::wanted(named.as_deref(), None, None)?;
        host.use_vulkan(named);
    }
    let options = desktop::Options {
        demo,
        alt_is_mod: variable(config::NESTED_MOD_VARIABLE).as_deref() == Some("alt"),
    };
    let mut server = EventLoop::nested(Settings::default(), host, options);
    begin(&mut server)?;
    server.end_on(signals);
    server.use_system_randomness()?;
    if let Some(file) = variable(config::REOPEN_VARIABLE).filter(|f| !f.is_empty()) {
        server.remember_windows(file.into());
        server.reopen_windows(entry_folders());
    }
    server.wait_for_monitor()?;
    // The host draws the pointer; captures of the window need one of ours.
    let (themes, size) = cursors();
    server.capture_pointer(themes, size);
    // The host's session bus has the host's portal.
    let own_bus = variable(config::NESTED_BUS_VARIABLE).is_some_and(|v| !v.is_empty());
    serve(server, None, own_bus)
}

/// xic on the virtual terminal it was started on.
fn on_the_display() -> io::Result<()> {
    let variable = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
    let signals = Signals::take()?;
    let card = variable(config::DRM_DEVICE_VARIABLE);
    let connector = variable(config::CONNECTOR_VARIABLE);
    let bus = variable("DBUS_SYSTEM_BUS_ADDRESS");
    // Bound before the first look at the connectors, so that what a monitor
    // says while xic opens the display is kept for the loop.
    let monitor = udev::Monitor::new();
    let display = open::open(Wanted {
        direct: variable(config::DIRECT_VARIABLE).is_some(),
        card: card.as_deref().map(Path::new),
        connector: connector.as_deref(),
        session: variable("XDG_SESSION_ID"),
        bus: bus.as_deref(),
    })?;
    let options = desktop::Options {
        demo: 0,
        alt_is_mod: false,
    };
    let mut server = EventLoop::tty(Settings::default(), display.drm, options);
    let session = display.session.is_some();
    if let Some(session) = display.session {
        // Without udev's word, what is plugged in later stays unseen.
        let failed = monitor.as_ref().err();
        failed.inspect(|e| xic::log!(Level::Warn, "no device messages: {e}"));
        server.use_hardware(Hardware::new(Some(session), monitor.ok()));
        // The first look may have been a stale one, before the card was ours.
        server.displays_unsure();
    }
    draw_pointer(&mut server);
    if let Some(runtime) = variable("XDG_RUNTIME_DIR") {
        server.hold_games_at(Path::new(&runtime).join(game::LOCK_FILE));
    }
    begin(&mut server)?;
    let locked = variable(config::LOCK_VARIABLE).is_some();
    if locked {
        // Covered before there is a picture; the locker comes with the
        // session.
        server.cover();
    }
    // Only logind gives the input devices; opened directly, the console
    // keeps the keyboard.
    if session {
        server.start_input(Path::new("/sys"))?;
    }
    server.end_on(signals);
    server.use_system_randomness()?;
    let among = |name| variable(name).map(Into::into);
    let given = std::env::var_os(config::REOPEN_VARIABLE);
    if let Some(file) = state_file::chosen(given, among("XDG_STATE_HOME"), among("HOME")) {
        server.remember_windows(file);
        server.reopen_windows(entry_folders());
    }
    server.start_output();
    if variable(config::PANIC_VARIABLE).is_some() {
        server.panic_after(config::PANIC_AFTER);
    }
    serve(server, locked.then_some(&config::BOOT_LOCKER), true)
}

/// Where the desktop entries are that start apps again.
fn entry_folders() -> Vec<std::path::PathBuf> {
    let [data, home, others] = ["XDG_DATA_HOME", "HOME", "XDG_DATA_DIRS"].map(std::env::var_os);
    desktop_entries::folders(data, home, others)
}

/// The pointer, with the user's cursor theme.
fn draw_pointer(server: &mut EventLoop) {
    let (themes, size) = cursors();
    server.draw_pointer(themes, size);
}

/// The user's cursor theme and size.
fn cursors() -> (Themes, u32) {
    let variable = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
    let (name, path) = (variable("XCURSOR_THEME"), variable("XCURSOR_PATH"));
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let themes = Themes::new(name.as_deref(), path.as_deref(), home.as_deref());
    let size = variable("XCURSOR_SIZE").and_then(|s| s.parse().ok());
    (themes, size.unwrap_or(config::CURSOR_SIZE))
}

/// What every backend's run starts with: the recording, if one is asked for,
/// and then the look, which a replay so puts on as this run did.
fn begin(server: &mut EventLoop) -> io::Result<()> {
    xic::log!(Level::Info, "xic {}", xic::VERSION);
    if let Err(error) = limits::raise_descriptors() {
        xic::log!(Level::Warn, "the descriptor limit stays low: {error}");
    }
    if let Some(file) = std::env::var_os(config::RECORD_VARIABLE).filter(|f| !f.is_empty()) {
        server.record_to(Path::new(&file))?;
    }
    server.start_look();
    Ok(())
}

/// Opens the socket, starts the session's programs, and `locker` if the
/// screen starts covered, and runs.
fn serve(
    mut server: EventLoop,
    locker: Option<&'static config::Privileged>,
    own_bus: bool,
) -> io::Result<()> {
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        let name = server.listen(Path::new(&runtime))?;
        xic::log!(
            Level::Info,
            "clients can connect with WAYLAND_DISPLAY={name}"
        );
        let x11 = config::XWAYLAND.then(|| (config::SATELLITE, config::X_ROOT.into()));
        server.start_session(&config::SESSION, x11);
        if own_bus && config::PORTAL.enabled {
            server.run_privileged(&config::PORTAL);
        }
        let asked = std::env::var(config::PORTAL_VARIABLE).is_ok_and(|v| v == "own");
        if (own_bus || asked) && config::SCREENCAST.enabled {
            server.run_privileged(&config::SCREENCAST);
        }
        let ready = std::env::var(config::ON_READY_VARIABLE).ok();
        if let Some(script) = ready.filter(|s| !s.is_empty()) {
            server.announce_ready(&script);
        }
        if let Some(locker) = locker {
            server.run_privileged(locker);
        }
    }
    server.show_overlay(std::env::var_os(config::OVERLAY_VARIABLE).is_some_and(|v| !v.is_empty()));
    // Last: what starting takes is nobody's frame.
    run_ahead();
    server.run()
}

/// Puts the loop, which runs on this thread, ahead of normal processes.
fn run_ahead() {
    let setting = std::env::var(config::PRIORITY_VARIABLE).ok();
    if !priority::wanted(setting.as_deref()) {
        return;
    }
    match priority::ahead() {
        Ok(()) => xic::log!(Level::Info, "the loop runs at nice {}", config::NICE),
        Err(error) => xic::log!(Level::Info, "no raised priority: {error}"),
    }
}

fn say_version() -> io::Result<()> {
    writeln!(io::stdout().lock(), "xic {}", xic::VERSION)
}

/// Started on a virtual terminal, with no compositor to run in.
fn on_a_terminal() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    !set("WAYLAND_DISPLAY") && std::env::var_os("XDG_SESSION_TYPE").is_some_and(|v| v == "tty")
}

/// The virtual terminal's backend, or only a look at what is there.
fn tty(probe: bool) -> io::Result<()> {
    if !probe {
        return on_the_display();
    }
    let variable = |name| std::env::var(name).ok();
    let who = tty::whoami(variable("XDG_SESSION_ID"))?;
    let session = tty::session(variable("DBUS_SYSTEM_BUS_ADDRESS").as_deref(), &who);
    tty::probe(&mut io::stdout().lock(), Path::new("/sys"), session)
}

/// `xic dump` and `xic set`.
fn ask(request: &Request) -> io::Result<()> {
    let socket = Named::from_environment().find();
    let answer = socket.and_then(|socket| client::ask(&socket, request));
    io::stdout().write_all(answer.map_err(io::Error::other)?.as_bytes())
}

fn replay(file: &Path, dump: bool, until: Option<usize>) -> io::Result<()> {
    let replayed = record::replay(&std::fs::read(file)?, Settings::default(), until)?;
    if dump {
        io::stdout().write_all(replayed.dump().as_bytes())?;
    } else {
        xic::log!(Level::Info, "replayed {} records", replayed.steps);
    }
    Ok(())
}
