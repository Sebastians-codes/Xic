//! `xic-gpu`: what Vulkan reports about this machine's GPUs, which one the
//! host compositor names, and which one xic would render on.
#![deny(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;

use xic::backend::gpu_choice;
use xic::log::{self, Level};
use xic::render::vulkan::{self, Renderer};

fn report() -> io::Result<()> {
    let mut out = io::stdout().lock();
    for gpu in vulkan::gpus().map_err(io::Error::other)? {
        let node = |n: Option<_>| {
            n.map_or_else(
                || "-".to_owned(),
                |n: xic::backend::drm_node::DrmNode| n.to_string(),
            )
        };
        writeln!(
            out,
            "{}: primary {}, render {}, global priority {:?}",
            gpu.name,
            node(gpu.primary),
            node(gpu.render),
            gpu.priority_extension
        )?;
    }
    let wanted = gpu_choice::from_environment()?;
    let named = wanted.map_or_else(|| "nothing".to_owned(), |n| n.to_string());
    writeln!(out, "XIC_GPU or the host compositor names: {named}")?;
    let renderer = Renderer::new(wanted).map_err(io::Error::other)?;
    writeln!(out, "xic renders on: {}", renderer.description())
}

fn main() -> ExitCode {
    log::init();
    match report() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            xic::log!(Level::Error, "{error}");
            ExitCode::FAILURE
        }
    }
}
