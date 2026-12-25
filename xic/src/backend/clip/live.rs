//! The monitor's pictures, drawn by xic into one buffer and encoded from it.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use clip::h264::{self, Parameters};
use layout::Size;
use pipewire::parameter;

use crate::backend::drm_node::DrmNode;
use crate::backend::poll::PollSet;
use crate::backend::screencast::memory::Memory;
use crate::backend::screencast::screen::{Heard, Screen, Shape};
use crate::config::CLIP_RATES;
use crate::render::vulkan::ahead::{Order, Part};
use crate::render::vulkan::video::{Encoder, Opened, group::Frame};
use crate::surface::dmabuf::XRGB;

const LEAST_BITS: u64 = 8_000_000;
/// xic answers within a frame or two.
const LONGEST_ANSWER: Duration = Duration::from_secs(5);

pub struct Live {
    screen: Screen,
    buffer: u32,
    encoder: Encoder,
    frame: Frame,
    rate: u32,
    parameters: Parameters,
    /// Reused: the picture as a file has it.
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
    /// Of the monitor on `connector`, the pointer in it or not, `bits` a
    /// second for all of it and less for less, and `rate` pictures.
    pub fn open(
        socket: UnixStream,
        connector: &str,
        pointer: bool,
        bits: u64,
        rate: u32,
    ) -> io::Result<Self> {
        let mut screen = Screen::new(socket)?;
        hear_until(&mut screen, |_, heard| {
            (heard == Heard::Monitors).then_some(())
        })?;
        let monitors = screen.monitors().iter();
        let monitor = { monitors }.find(|m| m.name == connector).cloned();
        let monitor = monitor.ok_or_else(|| io::Error::other("the monitor is gone"))?;
        screen.choose(&monitor, pointer)?;
        let shape = hear_until(&mut screen, |_, heard| match heard {
            Heard::Shape(shape) => Some(shape),
            _ => None,
        })?;
        let bits = share(bits, shape.size, monitor.pixels);
        Self::of(screen, &shape, bits, rate)
    }

    fn of(mut screen: Screen, shape: &Shape, bits: u64, rate: u32) -> io::Result<Self> {
        let size = Size {
            w: shape.size.0,
            h: shape.size.1,
        };
        let found = smoothest(size, rate);
        let (frame, rate) =
            found.ok_or_else(|| io::Error::other("no video of this size can be made"))?;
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
        let encoder = gpu.encoder(&order, frame, rate, bits);
        let encoder = encoder.map_err(io::Error::other)?;
        let parameters = Parameters::of(encoder.head());
        let parameters = parameters.ok_or_else(|| io::Error::other("no parameter sets"))?;
        Ok(Live {
            screen,
            buffer,
            encoder,
            frame,
            rate,
            parameters,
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

    pub fn size(&self) -> (u32, u32) {
        self.frame.shown
    }

    /// Pictures a second, as many as there are at most.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn parameters(&self) -> &Parameters {
        &self.parameters
    }

    /// Takes in what xic said, and gives `take` the picture it drew, encoded:
    /// whether it needs no other, and when it was drawn. False once the
    /// monitor is no longer like it was.
    pub fn read(
        &mut self,
        mut take: Option<impl FnMut(&[u8], bool, Duration)>,
    ) -> io::Result<bool> {
        self.screen.read()?;
        while let Some(heard) = self.screen.hear() {
            match heard {
                Heard::Ready(at) => {
                    if let Some(take) = &mut take {
                        let key = self.encode(false)?;
                        take(&self.bytes, key, at);
                    }
                }
                Heard::Monitors | Heard::Picked(_) | Heard::Cancelled => {}
                // A new shape is told of with it, if that is why.
                Heard::Failed => {}
                Heard::Shape(_) | Heard::Stopped => return Ok(false),
            }
        }
        Ok(true)
    }

    /// The picture read last once more: its bytes, and whether it needs no
    /// other. Only once there was one.
    pub fn again(&mut self) -> io::Result<(&[u8], bool)> {
        let key = self.encode(true)?;
        Ok((&self.bytes, key))
    }

    /// Into `bytes`; whether the picture needs no other.
    fn encode(&mut self, again: bool) -> io::Result<bool> {
        let encoded = match again {
            true => self.encoder.again(),
            false => self.encoder.encode(),
        };
        let encoded = encoded.map_err(io::Error::other)?;
        self.bytes.clear();
        h264::append(encoded.bytes, &mut self.bytes);
        Ok(encoded.key)
    }
}

/// A picture of `size` as videos have it, and how many a second there can be of
/// it: the `rate` asked for, or the most below it.
fn smoothest(size: Size, rate: u32) -> Option<(Frame, u32)> {
    let rates = CLIP_RATES.iter().rev().filter(|&&r| r <= rate);
    { rates }.find_map(|&r| Some((Frame::of(size, r)?, r)))
}

/// What a part of a monitor gets of the `bits` meant for all of it: small
/// pictures need more for each pixel.
fn share(bits: u64, part: (i32, i32), whole: (i32, i32)) -> u64 {
    let area = |(w, h): (i32, i32)| u64::from(w.unsigned_abs()) * u64::from(h.unsigned_abs());
    let (part, whole) = (area(part), area(whole).max(1));
    let even = bits * part.min(whole) / whole;
    (even * 2).clamp(LEAST_BITS.min(bits), bits)
}

impl AsFd for Live {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.screen.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_rate_asked_for_where_a_video_can_have_it() {
        let rate = |w, h, rate| smoothest(Size { w, h }, rate).map(|(_, r)| r);
        assert_eq!(rate(2560, 1600, 120), Some(120));
        assert_eq!(rate(2560, 1600, 60), Some(60));
        assert_eq!(rate(2560, 1600, 30), Some(30));
        assert_eq!(rate(1920, 1080, 120), Some(120));
    }

    #[test]
    fn rejects_more_than_a_large_picture_can_have_but_not_the_picture() {
        let rate = |w, h, rate| smoothest(Size { w, h }, rate).map(|(_, r)| r);
        assert_eq!(rate(3840, 2160, 120), Some(60));
        assert_eq!(rate(7680, 4320, 120), None);
    }

    #[test]
    fn a_part_gets_its_share_and_a_small_one_no_less_than_it_needs() {
        const M: u64 = 1_000_000;
        let whole = (2560, 1600);
        assert_eq!(share(60 * M, whole, whole), 60 * M);
        assert_eq!(share(60 * M, (1280, 800), whole), 30 * M);
        assert_eq!(share(60 * M, (160, 64), whole), LEAST_BITS);
        assert_eq!(share(4 * M, (160, 64), whole), 4 * M);
        assert_eq!(share(60 * M, (9000, 9000), whole), 60 * M);
    }
}
