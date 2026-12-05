//! The xic binary: arguments and backend choice. Thin; the work lives in the
//! library and the workspace crates.
#![deny(unsafe_code)]

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;

use xic::args::{self, Command};
use xic::backend::clock::Clock;
use xic::backend::control::client::{self, Named};
use xic::backend::gpu_choice;
use xic::backend::nested::{Nested, host_socket};
use xic::backend::signals::Signals;
use xic::backend::tty;
use xic::control::Request;
use xic::event_loop::{EventLoop, Input};
use xic::log::{self, Level};
use xic::render::choice::{self, Preference};
use xic::server::Settings;
use xic::{config, desktop, record};

fn main() -> ExitCode {
    log::init();
    let command = match args::parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            xic::log!(Level::Error, "{error}\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    let done = match command {
        Command::Run { demo, chosen } if demo == 0 && !chosen && on_a_terminal() => tty(false),
        Command::Run { demo, .. } => nested(demo),
        Command::Tty { probe } => tty(probe),
        Command::Replay { file, dump, until } => replay(&file, dump, until),
        Command::Ask(request) => ask(&request),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    }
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
    if let Some(file) = std::env::var_os(config::RECORD_VARIABLE).filter(|f| !f.is_empty()) {
        server.record_to(Path::new(&file))?;
    }
    // After the recorder: a replay turns them on as this run did.
    let animations = if config::ANIMATIONS { "on" } else { "off" };
    server.input(Input::Set {
        key: "animations".to_owned(),
        value: animations.to_owned(),
    });
    server.end_on(signals);
    server.use_system_randomness()?;
    server.wait_for_monitor()?;
    if let Some(runtime) = variable("XDG_RUNTIME_DIR") {
        let name = server.listen(Path::new(&runtime))?;
        xic::log!(
            Level::Info,
            "clients can connect with WAYLAND_DISPLAY={name}"
        );
        let x11 = config::XWAYLAND.then(|| (config::SATELLITE, config::X_ROOT.into()));
        server.start_session(&config::SESSION, x11);
    }
    server.show_overlay(std::env::var_os(config::OVERLAY_VARIABLE).is_some_and(|v| !v.is_empty()));
    server.run()
}

/// Started on a virtual terminal, with no compositor to run in.
fn on_a_terminal() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    !set("WAYLAND_DISPLAY") && std::env::var_os("XDG_SESSION_TYPE").is_some_and(|v| v == "tty")
}

/// The virtual terminal's backend, which so far only looks at what is there.
fn tty(probe: bool) -> io::Result<()> {
    let variable = |name| std::env::var(name).ok();
    let who = tty::whoami(variable("XDG_SESSION_ID"))?;
    let session = tty::session(variable("DBUS_SYSTEM_BUS_ADDRESS").as_deref(), &who);
    if !probe {
        xic::log!(Level::Info, "nothing is drawn on a terminal yet: listing");
    }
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
