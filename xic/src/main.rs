//! The xic binary: arguments and backend choice. Thin; the work lives in the
//! library and the workspace crates.
#![deny(unsafe_code)]

use std::io;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use xic::backend::clock::Clock;
use xic::backend::nested::{Nested, host_socket};
use xic::event_loop::EventLoop;
use xic::log::{self, Level};
use xic::server::Settings;
use xic::{args, config, desktop};

fn main() -> ExitCode {
    log::init();
    let options = match args::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            xic::log!(Level::Error, "{error}\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    match nested(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    }
}

fn nested(options: args::Options) -> io::Result<()> {
    let variable = |name| std::env::var(name).ok();
    let path = host_socket(
        variable("WAYLAND_DISPLAY").as_deref(),
        variable("XDG_RUNTIME_DIR").as_deref(),
    )?;
    let host = Nested::new(UnixStream::connect(path)?, Clock::real())?;
    let desktop = desktop::Options {
        demo: options.demo,
        alt_is_mod: variable(config::NESTED_MOD_VARIABLE).as_deref() == Some("alt"),
    };
    EventLoop::nested(Settings::default(), host, desktop).run()
}
