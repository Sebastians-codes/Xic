//! `xic-bench [WIDTH HEIGHT]`: the CPU time of composed frames on the demo
//! scene. Measure an optimized build: `cargo run --release --bin xic-bench`.
#![deny(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;

use layout::Size;
use xic::backend::cpu_time;
use xic::bench;
use xic::log::{self, Level};

const DEMO: u32 = 5;
const ROUNDS: usize = 20;

fn size(args: &[String]) -> Option<Size> {
    let side = |s: &String| s.parse().ok().filter(|&n| (1..=16384).contains(&n));
    match args {
        [] => Some(Size { w: 2560, h: 1600 }),
        [w, h] => Some(Size {
            w: side(w)?,
            h: side(h)?,
        }),
        _ => None,
    }
}

fn report(size: Size) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let build = if cfg!(debug_assertions) {
        "dev build"
    } else {
        "release build"
    };
    writeln!(out, "{}x{}, {DEMO} demo windows, {build}", size.w, size.h)?;
    for measured in bench::run(size, DEMO, ROUNDS, cpu_time::thread) {
        writeln!(out, "{measured}")?;
    }
    Ok(())
}

fn main() -> ExitCode {
    log::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(size) = size(&args) else {
        xic::log!(Level::Error, "usage: xic-bench [WIDTH HEIGHT]");
        return ExitCode::from(2);
    };
    match report(size) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    }
}
