//! `xic-bench --pace FPS [SECONDS]`: how evenly the compositor at
//! `WAYLAND_DISPLAY` shows a window drawing that often.
//!
//! `xic-bench [--vulkan [--blur]] [--effects] [WIDTH HEIGHT]`: the CPU time
//! of composed frames on the demo scene, drawn by the CPU renderer or the
//! Vulkan one (then with the GPU's time too), with `--effects` rounded and
//! seen through as SPEC.md has it, and with `--blur` under a blurred bar
//! across the top and a blurred panel in the middle. Measure an optimized
//! build:
//! `cargo run --release --bin xic-bench`.
#![deny(unsafe_code)]

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::Duration;

use layout::{Rect, Size};
use xic::backend::nested::{host_socket, pace};
use xic::backend::{cpu_time, gpu_choice};
use xic::bench::{self, CpuPainter, Measured, Painter};
use xic::log::{self, Level};
use xic::render::blur::{self, Blur};
use xic::render::cpu::{self, NoPixels};
use xic::render::scene::{Backdrop, Content, Element, Scene, SurfaceKey};
use xic::render::vulkan::Renderer;
use xic::server::Handle;

const DEMO: u32 = 5;
const ROUNDS: usize = 20;

/// Draws with the GPU, what changed since the frame before, as the window
/// does. A failure ends the run: a number would be a lie.
struct VulkanPainter {
    renderer: Renderer,
    holds: Option<Scene>,
    areas: Vec<Rect>,
    spreading: blur::Spread,
    /// The scene with the blurred places put over it, if asked for.
    blurred: Option<Scene>,
}

/// The scene with a bar and a panel that ask for blur laid over it.
fn with_blur(into: &mut Scene, scene: &Scene) {
    into.copy_from(scene);
    let (w, h) = (scene.size.w, scene.size.h);
    let places = [
        Rect::new(0, 0, w, 40),
        Rect::new(w / 3, h / 4, w / 3, h / 2),
    ];
    for (n, area) in (1..).zip(places) {
        let key = SurfaceKey {
            client: Handle::made(n),
            surface: Handle::made(n),
        };
        let blur = Blur::default();
        let content = Content::Backdrop(Backdrop { key, area, blur });
        into.elements.push(Element::new(content, area, 0));
    }
}

impl Painter for VulkanPainter {
    fn paint(&mut self, scene: &Scene) -> u64 {
        let mut blurred = self.blurred.take();
        let scene = match &mut blurred {
            Some(into) => {
                with_blur(into, scene);
                into
            }
            None => scene,
        };
        cpu::damage(self.holds.as_ref(), scene, &mut self.areas);
        self.spreading
            .spread(self.holds.as_ref(), scene, &mut self.areas);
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
        self.blurred = blurred;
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

fn report(size: Size, vulkan: bool, [effects, blurred]: [bool; 2]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let build = if cfg!(debug_assertions) {
        "dev build"
    } else {
        "release build"
    };
    let look = match (effects, blurred) {
        (true, true) => "with effects and blur",
        (true, false) => "with effects",
        (false, true) => "with blur",
        (false, false) => "no effects",
    };
    writeln!(
        out,
        "{}x{}, {DEMO} demo windows, {look}, {build}",
        size.w, size.h
    )?;
    let found: Vec<Measured> = if vulkan {
        let wanted = gpu_choice::from_environment()?;
        let renderer = Renderer::new(wanted).map_err(io::Error::other)?;
        writeln!(out, "Vulkan on {}", renderer.description())?;
        let mut painter = VulkanPainter {
            renderer,
            holds: None,
            areas: Vec::new(),
            spreading: Default::default(),
            blurred: blurred.then(Scene::default),
        };
        bench::run(size, DEMO, effects, ROUNDS, &mut painter, cpu_time::thread)
    } else {
        writeln!(out, "CPU renderer")?;
        let mut painter = CpuPainter::default();
        bench::run(size, DEMO, effects, ROUNDS, &mut painter, cpu_time::thread)
    };
    for measured in found {
        writeln!(out, "{measured}")?;
    }
    Ok(())
}

/// The rate and length `--pace` asks for.
fn pacing(args: &[String]) -> Option<(u32, Duration)> {
    let number = |s: &String| s.parse::<u32>().ok().filter(|&n| (1..=1000).contains(&n));
    let (rate, seconds) = match args {
        [rate] => (number(rate)?, 10),
        [rate, seconds] => (number(rate)?, number(seconds)?),
        _ => return None,
    };
    Some((rate, Duration::from_secs(seconds.into())))
}

fn pace(rate: u32, length: Duration) -> io::Result<()> {
    let variable = |name| std::env::var(name).ok();
    let display = variable("WAYLAND_DISPLAY");
    let runtime = variable("XDG_RUNTIME_DIR");
    let socket = host_socket(display.as_deref(), runtime.as_deref())?;
    let report = pace::play(UnixStream::connect(socket)?, rate, length)?;
    writeln!(io::stdout().lock(), "{report}")
}

fn main() -> ExitCode {
    log::init();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--pace") {
        let Some((rate, length)) = pacing(&args[1..]) else {
            xic::log!(Level::Error, "usage: xic-bench --pace FPS [SECONDS]");
            return ExitCode::from(2);
        };
        return ended(pace(rate, length));
    }
    let vulkan = taken(&mut args, "--vulkan");
    let blurred = vulkan && taken(&mut args, "--blur");
    let effects = taken(&mut args, "--effects");
    let Some(size) = size(&args) else {
        let usage = "usage: xic-bench [--vulkan [--blur]] [--effects] [WIDTH HEIGHT]";
        xic::log!(Level::Error, "{usage}");
        return ExitCode::from(2);
    };
    ended(report(size, vulkan, [effects, blurred]))
}

/// Whether `flag` leads what is left of the arguments; it is taken off.
fn taken(args: &mut Vec<String>, flag: &str) -> bool {
    let found = args.first().is_some_and(|a| a == flag);
    if found {
        args.remove(0);
    }
    found
}

fn ended(result: io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    }
}
