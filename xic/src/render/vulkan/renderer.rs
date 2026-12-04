//! The renderer as the rest of xic uses it: hand it a scene, wait when the
//! picture is wanted. A frame writes the scene's rectangles and submits the
//! recorded commands; nothing is allocated unless the size changed.

use std::time::Duration;

use layout::Size;

use super::Error;
use super::commands::Commands;
use super::device::Device;
use super::instances;
use super::pipeline::Pipeline;
use super::target::{CAPACITY, Target};
use crate::backend::drm_node::DrmNode;
use crate::render::scene::Scene;

/// A frame that takes longer than this is a broken GPU.
const LIMIT: u64 = Duration::from_secs(2).as_nanos() as u64;

pub struct Renderer {
    // In the order they must be destroyed: the device last.
    commands: Commands,
    target: Option<Target>,
    pipeline: Pipeline,
    device: Device,
    /// A submitted frame has not been waited for.
    drawing: bool,
    /// A submission or its wait failed: the fence may still be in use, so
    /// nothing more may be submitted.
    broken: bool,
    /// In nanoseconds.
    limit: u64,
}

impl Renderer {
    /// On the GPU owning `wanted`, or the only one.
    pub fn new(wanted: Option<DrmNode>) -> Result<Self, Error> {
        let device = Device::open(wanted)?;
        let pipeline = Pipeline::new(&device.raw)?;
        Ok(Renderer {
            commands: Commands::new(&device)?,
            target: None,
            pipeline,
            device,
            drawing: false,
            broken: false,
            limit: LIMIT,
        })
    }

    /// Shortens how long a frame may take, so a test can run into it.
    pub fn limit_wait(&mut self, limit: Duration) {
        self.limit = u64::try_from(limit.as_nanos()).unwrap_or(u64::MAX);
    }

    /// The GPU's name and queue priority, for logs.
    pub fn description(&self) -> String {
        let priority = match self.device.high_priority {
            true => "high priority queue",
            false => "default priority queue",
        };
        let node = self.device.gpu.render;
        let node = node.map_or_else(|| "unknown".to_owned(), |n| n.to_string());
        format!("{} (render node {node}), {priority}", self.device.gpu.name)
    }

    /// Starts drawing `scene`; it does not wait for the GPU.
    pub fn draw(&mut self, scene: &Scene) -> Result<(), Error> {
        self.finish()?;
        let target = self.sized(scene.size)?;
        let mut count = 0;
        instances::each(scene, |rectangle| {
            if count < CAPACITY {
                target.put(count, rectangle);
            }
            count += 1;
        });
        if count > CAPACITY {
            return Err(Error::TooMuch);
        }
        target.count(count as u32);
        let submitted = self.commands.submit_draw();
        self.checked(submitted)?;
        self.drawing = true;
        Ok(())
    }

    fn usable(&self) -> Result<(), Error> {
        match self.broken {
            true => Err(Error::Broken),
            false => Ok(()),
        }
    }

    /// Gives the renderer up when submitting or waiting failed.
    fn checked(&mut self, result: Result<(), Error>) -> Result<(), Error> {
        self.broken |= result.is_err();
        result
    }

    /// The target for `size`, with the commands recorded for it.
    fn sized(&mut self, size: Size) -> Result<&mut Target, Error> {
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            self.target = None;
            let target = Target::new(&self.device, size)?;
            self.commands.record(&target, &self.pipeline)?;
            self.target = Some(target);
        }
        self.target.as_mut().ok_or(Error::NoFrame)
    }

    /// Waits for the frame being drawn, if any, and returns what drawing it
    /// took on the GPU.
    pub fn finish(&mut self) -> Result<Option<Duration>, Error> {
        self.usable()?;
        if !self.drawing {
            return Ok(None);
        }
        self.drawing = false;
        let waited = self.commands.wait(self.limit);
        self.checked(waited)?;
        let ns = self.commands.drawing_ns(&self.device)?;
        Ok(Some(Duration::from_nanos(ns)))
    }

    /// The pixels of the last frame, `0xAARRGGBB`.
    pub fn read_back(&mut self, pixels: &mut Vec<u32>) -> Result<(), Error> {
        self.finish()?;
        if self.target.is_none() {
            return Err(Error::NoFrame);
        }
        let submitted = self.commands.submit_copy();
        self.checked(submitted)?;
        let waited = self.commands.wait(self.limit);
        self.checked(waited)?;
        if let Some(target) = &self.target {
            target.copy_pixels(pixels);
        }
        Ok(())
    }
}
