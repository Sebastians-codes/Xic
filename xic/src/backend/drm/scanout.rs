//! The images an output scans out: made so that the GPU draws into them and
//! the display's plane takes them, each with its framebuffer. How they are
//! allocated is this file's alone.

use std::io;
use std::os::fd::AsFd;

use layout::Size;

use super::XRGB8888;
use super::card::Card;
use super::flips::IMAGES;
use crate::render::vulkan::Renderer;

#[derive(Debug, Clone, Copy)]
pub struct Scanout {
    pub framebuffer: u32,
    /// The renderer's index of the image.
    pub image: usize,
}

fn failed(what: &str, error: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{what}: {error}"))
}

/// An output's images, `size` large, in a layout that is among `plane`'s, the
/// ones its plane scans out.
pub fn make(
    renderer: &mut Renderer,
    card: &Card,
    size: Size,
    plane: &[u64],
) -> io::Result<[Scanout; IMAGES]> {
    // Where the display scans out from is where the buffers are made.
    let own = card.as_fd().try_clone_to_owned()?;
    renderer.allocate_on(own).map_err(|e| failed("Vulkan", e))?;
    let mut modifiers = renderer.modifiers();
    modifiers.retain(|m| plane.contains(m));
    if modifiers.is_empty() {
        let why = "the display and the GPU share no image layout";
        return Err(io::Error::other(why));
    }
    let mut made = [Scanout {
        framebuffer: 0,
        image: 0,
    }; IMAGES];
    for scanout in &mut made {
        let shared = renderer.share_at(size, &modifiers);
        let (image, export) = shared.map_err(|e| failed("Vulkan", e))?;
        let added = card.add_framebuffer(size, XRGB8888, &export);
        let framebuffer = added.map_err(|e| failed("a framebuffer", e))?;
        *scanout = Scanout { framebuffer, image };
    }
    Ok(made)
}

/// Lets the images and their framebuffers go. Nothing may be drawing.
pub fn remove(renderer: &mut Renderer, card: &Card, images: &[Scanout]) -> io::Result<()> {
    for scanout in images {
        // Nothing to do about a failure: closing the card frees it.
        let _ = card.remove_framebuffer(scanout.framebuffer);
        let freed = renderer.unshare(scanout.image);
        freed.map_err(|e| failed("Vulkan", e))?;
    }
    Ok(())
}
