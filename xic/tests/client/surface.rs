//! The test client's surfaces, pools and buffers.

use std::fs::{File, OpenOptions};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use wire::proto::wl_shm::format;
use wire::proto::{Iface, wl_buffer, wl_compositor, wl_shm, wl_shm_pool};
use wire::proto::{wl_subcompositor, wl_surface};
use xic::event_loop::EventLoop;

use super::TestClient;

/// A fresh nameless file of `len` bytes to share as pool memory.
pub fn pool_file(len: u64) -> OwnedFd {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("pool-{}-{n}", std::process::id());
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut options = OpenOptions::new();
    let file: File = options
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    file.set_len(len).unwrap();
    file.into()
}

/// The bound globals for drawing.
#[derive(Clone, Copy)]
pub struct Graphics {
    pub compositor: u32,
    pub shm: u32,
    pub subcompositor: u32,
}

impl TestClient {
    /// Binds the drawing globals; the registry must have announced them.
    pub fn graphics(&mut self) -> Graphics {
        let mut bind = |name: &str| {
            let (global, version) = self.global(name).expect(name);
            self.bind(global, name, version)
        };
        Graphics {
            compositor: bind("wl_compositor"),
            shm: bind("wl_shm"),
            subcompositor: bind("wl_subcompositor"),
        }
    }

    pub fn surface(&mut self, g: Graphics) -> u32 {
        let id = self.new_object(Iface::WlSurface);
        self.send(|out| wl_compositor::req::create_surface(out, g.compositor, id));
        id
    }

    pub fn region(&mut self, g: Graphics) -> u32 {
        let id = self.new_object(Iface::WlRegion);
        self.send(|out| wl_compositor::req::create_region(out, g.compositor, id));
        id
    }

    pub fn pool(&mut self, g: Graphics, fd: OwnedFd, size: i32) -> u32 {
        let id = self.new_object(Iface::WlShmPool);
        self.send(|out| wl_shm::req::create_pool(out, g.shm, id, fd, size));
        id
    }

    /// `[offset, width, height, stride]` of a buffer in `pool`.
    pub fn buffer_in(&mut self, pool: u32, shape: [i32; 4], format: u32) -> u32 {
        let id = self.new_object(Iface::WlBuffer);
        let [offset, width, height, stride] = shape;
        self.send(|out| {
            wl_shm_pool::req::create_buffer(out, pool, id, offset, width, height, stride, format)
        });
        id
    }

    /// A 4x4 buffer in a pool of its own.
    pub fn buffer(&mut self, g: Graphics) -> u32 {
        let pool = self.pool(g, pool_file(64), 64);
        let buffer = self.buffer_in(pool, [0, 4, 4, 16], format::XRGB8888);
        self.send(|out| wl_shm_pool::req::destroy(out, pool));
        buffer
    }

    pub fn destroy_buffer(&mut self, buffer: u32) {
        self.send(|out| wl_buffer::req::destroy(out, buffer));
    }

    pub fn attach(&mut self, surface: u32, buffer: Option<u32>) {
        self.send(|out| wl_surface::req::attach(out, surface, buffer, 0, 0));
    }

    pub fn commit(&mut self, surface: u32) {
        self.send(|out| wl_surface::req::commit(out, surface));
    }

    /// How many of its commits wait.
    pub fn waiting(&self, server: &EventLoop) -> usize {
        let client = server.server().client(self.id);
        client.map_or(0, |c| c.waiting())
    }

    pub fn frame(&mut self, surface: u32) -> u32 {
        let id = self.new_object(Iface::WlCallback);
        self.send(|out| wl_surface::req::frame(out, surface, id));
        id
    }

    /// A surface showing a buffer; returns both.
    pub fn window(&mut self, g: Graphics) -> (u32, u32) {
        let surface = self.surface(g);
        let buffer = self.buffer(g);
        self.attach(surface, Some(buffer));
        self.commit(surface);
        (surface, buffer)
    }

    pub fn subsurface(&mut self, g: Graphics, surface: u32, parent: u32) -> u32 {
        let id = self.new_object(Iface::WlSubsurface);
        self.send(|out| {
            wl_subcompositor::req::get_subsurface(out, g.subcompositor, id, surface, parent)
        });
        id
    }

    /// Says the surface is in sight, or not, as whatever displays it would.
    pub fn show(&mut self, server: &mut EventLoop, surface: u32, shown: bool) {
        self.pump(server);
        server.set_shown(self.id, surface, shown);
    }
}
