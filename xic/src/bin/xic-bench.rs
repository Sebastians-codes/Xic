//! `xic-bench [--vulkan] [WIDTH HEIGHT]`: the CPU time of composed frames on
//! the demo scene, drawn by the CPU renderer or the Vulkan one (then with the
//! GPU's time too). Measure an optimized build:
//! `cargo run --release --bin xic-bench`.
#![deny(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::Duration;

use layout::Size;
use xic::backend::{cpu_time, gpu_choice};
use xic::bench::{self, CpuPainter, Measured, Painter};
use xic::log::{self, Level};
use xic::render::scene::Scene;
use xic::render::vulkan::Renderer;

const DEMO: u32 = 5;
const ROUNDS: usize = 20;

/// Draws with the GPU. A failure ends the run: a number would be a lie.
struct VulkanPainter(Renderer);

impl Painter for VulkanPainter {
    fn paint(&mut self, scene: &Scene) -> u64 {
        if let Err(error) = self.0.draw(scene) {
            fail(&error.to_string());
        }
        // Every frame is drawn whole.
        scene.size.w as u64 * scene.size.h as u64
    }

    fn finish(&mut self) -> Option<Duration> {
        self.0.finish().unwrap_or_else(|e| fail(&e.to_string()))
    }
}

fn fail(why: &str) -> ! {
    xic::log!(Level::Error, "{why}");
    std::process::exit(1)
}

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

fn report(size: Size, vulkan: bool) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let build = if cfg!(debug_assertions) {
        "dev build"
    } else {
        "release build"
    };
    writeln!(out, "{}x{}, {DEMO} demo windows, {build}", size.w, size.h)?;
    let found: Vec<Measured> = if vulkan {
        let wanted = gpu_choice::from_environment()?;
        let renderer = Renderer::new(wanted).map_err(io::Error::other)?;
        writeln!(out, "Vulkan on {}", renderer.description())?;
        let mut painter = VulkanPainter(renderer);
        bench::run(size, DEMO, ROUNDS, &mut painter, cpu_time::thread)
    } else {
        writeln!(out, "CPU renderer")?;
        let mut painter = CpuPainter::default();
        bench::run(size, DEMO, ROUNDS, &mut painter, cpu_time::thread)
    };
    for measured in found {
        writeln!(out, "{measured}")?;
    }
    Ok(())
}

fn main() -> ExitCode {
    log::init();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let vulkan = args.first().is_some_and(|a| a == "--vulkan");
    if vulkan {
        args.remove(0);
    }
    let Some(size) = size(&args) else {
        xic::log!(Level::Error, "usage: xic-bench [--vulkan] [WIDTH HEIGHT]");
        return ExitCode::from(2);
    };
    match report(size, vulkan) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    }
}
