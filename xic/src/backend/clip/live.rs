//! The monitor's pictures, drawn by xic into one buffer and encoded from it
//! into the memory clips are made of.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use clip::h264::{self, Parameters};
use clip::ring::Ring;
use layout::Size;
use pipewire::parameter;

use super::Wanted;
use super::file::Clip;
use super::hear::Hearing;
use crate::backend::drm_node::DrmNode;
use crate::backend::poll::PollSet;
use crate::backend::screencast::memory::Memory;
use crate::backend::screencast::screen::{Heard, Screen, Shape};
use crate::config::CLIP_RATE;
use crate::render::vulkan::ahead::{Order, Part};
use crate::render::vulkan::video::{Encoder, Opened, group::Frame};
use crate::surface::dmabuf::XRGB;

/// xic answers within a frame or two.
const LONGEST_ANSWER: Duration = Duration::from_secs(5);
/// More than a clip is long, for the group it begins in and for seconds that
/// take more than their share.
pub const SPARE: usize = 3;

pub struct Live {
    screen: Screen,
    buffer: u32,
    encoder: Encoder,
    frame: Frame,
    parameters: Parameters,
    ring: Ring,
    /// Reused: the picture as a clip has it.
    bytes: Vec<u8>,
}

fn hear_until<T>(
    screen: &mut Screen,
    mut wanted: impl FnMut(&Screen, Heard) -> Option<T>,
) -> io::Result<T> {
    let mut polled = PollSet::default();
    loop {
        while let Some(heard) = screen.hear() {
            if let Some(found) = wanted(screen, heard) {
                return Ok(found);
            }
        }
        polled.clear();
        polled.watch(screen.as_fd(), screen.unsent());
        if polled.wait(Some(LONGEST_ANSWER))? == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        screen.read()?;
    }
}

impl Live {
    pub fn open(socket: UnixStream, wanted: &Wanted) -> io::Result<Self> {
        let mut screen = Screen::new(socket)?;
        hear_until(&mut screen, |_, heard| {
            (heard == Heard::Monitors).then_some(())
        })?;
        let monitors = screen.monitors().iter();
        let monitor = { monitors }.find(|m| m.name == wanted.connector).cloned();
        let monitor = monitor.ok_or_else(|| io::Error::other("the game's monitor is gone"))?;
        screen.choose(&monitor, false)?;
        let shape = hear_until(&mut screen, |_, heard| match heard {
            Heard::Shape(shape) => Some(shape),
            _ => None,
        })?;
        Self::of(screen, &shape, wanted)
    }

    fn of(mut screen: Screen, shape: &Shape, wanted: &Wanted) -> io::Result<Self> {
        let size = Size {
            w: shape.size.0,
            h: shape.size.1,
        };
        let frame = Frame::of(size, CLIP_RATE);
        let frame = frame.ok_or_else(|| io::Error::other("no clips of a monitor this size"))?;
        let device = shape.device.map(DrmNode::from_device);
        let gpu = Opened::new(device).map_err(io::Error::other)?;
        let mut layouts = gpu.layouts();
        layouts.retain(|l| shape.modifiers.contains(l));
        let memory = Memory::on(shape.device);
        let chosen = memory.choose(size, &layouts);
        let none = || io::Error::other("no buffer both xic and the encoder take");
        let (modifier, _) = chosen.ok_or_else(none)?;
        let planes = memory.make(size, &parameter::Memory::Dmabuf(modifier))?;
        let buffer = screen.buffer(&planes, shape.size, modifier)?;
        let parts = planes.into_iter().map(|plane| Part {
            fd: Arc::new(plane.descriptor.into()),
            offset: plane.offset,
            stride: plane.stride,
        });
        let order = Order {
            width: size.w,
            height: size.h,
            fourcc: XRGB,
            modifier,
            planes: parts.collect(),
        };
        let bits = u64::from(wanted.megabits) * 1_000_000;
        let encoder = gpu.encoder(&order, frame, CLIP_RATE, bits);
        let encoder = encoder.map_err(io::Error::other)?;
        let parameters = Parameters::of(encoder.head());
        let parameters = parameters.ok_or_else(|| io::Error::other("no parameter sets"))?;
        let seconds = wanted.seconds as usize + SPARE;
        Ok(Live {
            screen,
            buffer,
            encoder,
            frame,
            parameters,
            ring: Ring::new(
                bits as usize / 8 * seconds * 5 / 4,
                seconds * CLIP_RATE as usize * 2,
            ),
            bytes: Vec::new(),
        })
    }

    /// Whether xic is still drawing the picture asked for.
    pub fn waiting(&self) -> bool {
        self.screen.waiting()
    }

    pub fn unsent(&self) -> bool {
        self.screen.unsent()
    }

    pub fn ask(&mut self) -> io::Result<()> {
        self.screen.ask(self.buffer)
    }

    /// What is asked for from now on is not of what was kept last.
    pub fn restart(&mut self) {
        self.encoder.restart();
    }

    /// Takes in what xic said, and encodes the picture it drew if `keep`;
    /// false once the monitor is no longer like it was.
    pub fn read(&mut self, keep: bool) -> io::Result<bool> {
        self.screen.read()?;
        while let Some(heard) = self.screen.hear() {
            match heard {
                Heard::Ready(at) if keep => self.encode(at)?,
                Heard::Ready(_) | Heard::Monitors => {}
                // A new shape is told of with it, if that is why.
                Heard::Failed => {}
                Heard::Shape(_) | Heard::Stopped => return Ok(false),
            }
        }
        Ok(true)
    }

    fn encode(&mut self, at: Duration) -> io::Result<()> {
        let encoded = self.encoder.encode().map_err(io::Error::other)?;
        self.bytes.clear();
        h264::append(encoded.bytes, &mut self.bytes);
        self.ring.push(&self.bytes, encoded.key, at);
        Ok(())
    }

    /// The last `length` of what was kept.
    pub fn clip<'a>(&'a self, length: Duration, hearing: Option<&'a Hearing>) -> Clip<'a> {
        Clip {
            ring: &self.ring,
            length,
            size: self.frame.shown,
            parameters: &self.parameters,
            rate: CLIP_RATE,
            hearing,
        }
    }
}

impl AsFd for Live {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.screen.as_fd()
    }
}
