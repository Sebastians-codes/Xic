//! A picture taken of a monitor's scene for a program to read, beside what
//! the monitor is shown. Pure here; the GPU's is in `vulkan`.

use layout::Rect;

use super::cpu::{Canvas, Pixels};
use super::scene::{Scene, SurfaceKey};
use crate::surface::dmabuf::Dmabuf;

/// What the picture is drawn into.
#[derive(Debug)]
pub enum Picture<'a> {
    /// Words of our own, rows of the scene's width. At least the `areas`
    /// hold the picture afterwards.
    Memory {
        into: &'a mut Vec<u32>,
        areas: &'a [Rect],
    },
    /// A client's dmabuf, all of it, before this returns.
    Dmabuf(&'a Dmabuf),
    /// Memory of the GPU's, which scenes then show as the surface `key`,
    /// nothing being seen through it if it is `opaque`.
    Kept { key: SurfaceKey, opaque: bool },
}

/// How a capture the GPU draws is doing.
#[derive(Debug)]
pub enum Progress<'a> {
    Pending,
    /// Drawn: its pixels, rows of the scene's width, unless it went into a
    /// dmabuf or is kept.
    Done(Option<&'a [u32]>),
    /// It never will be.
    Lost,
}

/// With the CPU, which draws into memory only.
pub fn cpu(scene: &Scene, picture: Picture<'_>, pixels: &mut impl Pixels) -> Result<(), String> {
    let Picture::Memory { into, areas } = picture else {
        return Err("the CPU renderer draws into memory only".to_owned());
    };
    let size = scene.size;
    into.resize(size.w.max(0) as usize * size.h.max(0) as usize, 0);
    let mut canvas = Canvas { pixels: into, size };
    canvas.draw(scene, areas, pixels);
    Ok(())
}

/// How clear a picture is that the CPU, which knows no such thing, drew twice:
/// `over_black` and `over_white`. The first becomes the picture, premultiplied.
pub fn clear_through(over_black: &mut [u32], over_white: &[u32]) {
    let channel = |p: u32, at: u32| (p >> at) & 0xff;
    for (black, &white) in over_black.iter_mut().zip(over_white) {
        let apart = |at| channel(white, at).saturating_sub(channel(*black, at));
        let clear = apart(0).max(apart(8)).max(apart(16));
        *black = (*black & 0x00ff_ffff) | (255 - clear) << 24;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_differs_over_black_and_white_is_that_clear() {
        let mut picture = [0x0020_4060, 0, 0xff20_0000];
        clear_through(&mut picture, &[0x0020_4060, 0x00ff_ffff, 0x00a0_8080]);
        assert_eq!(picture, [0xff20_4060, 0, 0x7f20_0000]);
    }
}
