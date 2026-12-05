//! The images an output scans out: made so that the GPU draws into them and
//! the display's plane takes them, each with its framebuffer. How they are
//! allocated is this file's alone.

use std::io;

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
    for (image, scanout) in made.iter_mut().enumerate() {
        let shared = renderer.share(size, &modifiers);
        let export = shared.map_err(|e| failed("Vulkan", e))?;
        let added = card.add_framebuffer(size, XRGB8888, &export);
        let framebuffer = added.map_err(|e| failed("a framebuffer", e))?;
        *scanout = Scanout { framebuffer, image };
    }
    Ok(made)
}

/// Lets their framebuffers go; the images are the renderer's to drop.
pub fn remove(card: &Card, images: &[Scanout]) {
    // Nothing to do about failures: closing the card frees them.
    for scanout in images {
        let _ = card.remove_framebuffer(scanout.framebuffer);
    }
}
