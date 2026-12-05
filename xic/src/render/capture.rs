//! A picture taken of a monitor's scene for a program to read, beside what
//! the monitor is shown. Pure here; the GPU's is in `vulkan`.

use layout::Rect;

use super::cpu::{Canvas, Pixels};
use super::scene::Scene;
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
}

impl<'a> Picture<'a> {
    pub fn dmabuf(&self) -> Option<&'a Dmabuf> {
        match *self {
            Picture::Dmabuf(dmabuf) => Some(dmabuf),
            Picture::Memory { .. } => None,
        }
    }
}

/// How a capture the GPU draws is doing.
#[derive(Debug)]
pub enum Progress<'a> {
    Pending,
    /// Drawn: its pixels, rows of the scene's width, unless it went into a
    /// dmabuf.
    Done(Option<&'a [u32]>),
    /// It never will be.
    Lost,
}

/// With the CPU, which draws into memory only.
pub fn cpu(scene: &Scene, picture: Picture<'_>, pixels: &mut impl Pixels) -> Result<(), String> {
    let Picture::Memory { into, areas } = picture else {
        return Err("the CPU renderer draws into no dmabuf".to_owned());
    };
    let size = scene.size;
    into.resize(size.w.max(0) as usize * size.h.max(0) as usize, 0);
    let mut canvas = Canvas { pixels: into, size };
    canvas.draw(scene, areas, pixels);
    Ok(())
}
