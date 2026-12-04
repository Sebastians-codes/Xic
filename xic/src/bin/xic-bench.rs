//! `xic-bench [--vulkan] [WIDTH HEIGHT]`: the CPU time of composed frames on
//! the demo scene, drawn by the CPU renderer or the Vulkan one (then with the
//! GPU's time too). Measure an optimized build:
//! `cargo run --release --bin xic-bench`.
#![deny(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::Duration;

use layout::{Rect, Size};
use xic::backend::{cpu_time, gpu_choice};
use xic::bench::{self, CpuPainter, Measured, Painter};
use xic::log::{self, Level};
use xic::render::cpu::{self, NoPixels};
use xic::render::scene::Scene;
use xic::render::vulkan::Renderer;

const DEMO: u32 = 5;
const ROUNDS: usize = 20;

/// Draws with the GPU, what changed since the frame before, as the window
/// does. A failure ends the run: a number would be a lie.
struct VulkanPainter {
    renderer: Renderer,
    holds: Option<Scene>,
    areas: Vec<Rect>,
}

impl Painter for VulkanPainter {
    fn paint(&mut self, scene: &Scene) -> u64 {
        cpu::damage(self.holds.as_ref(), scene, &mut self.areas);
        // The demo has no client windows.
        let whole = self.holds.as_ref().is_none_or(|h| h.size != scene.size);
        let drawn = match whole {
            true => self.renderer.draw(scene, &mut NoPixels),
            false => self
                .renderer
                .draw_image(0, scene, &self.areas, &mut NoPixels),
        };
        if let Err(error) = drawn {
            fail(&error.to_string());
        }
        self.holds.get_or_insert_default().copy_from(scene);
        let area = |r: &Rect| r.size.w as u64 * r.size.h as u64;
        self.areas.iter().map(area).sum()
    }

    fn finish(&mut self) -> Option<Duration> {
        self.renderer
            .finish()
            .unwrap_or_else(|e| fail(&e.to_string()))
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
        let mut painter = VulkanPainter {
            renderer,
            holds: None,
            areas: Vec::new(),
        };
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
