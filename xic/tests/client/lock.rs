//! The test client as a locker.

use wire::codec::Args;
use wire::proto::wl_shm::format;
use wire::proto::{
    Iface, ext_session_lock_manager_v1 as manager, ext_session_lock_surface_v1 as covering,
    ext_session_lock_v1 as session, wl_shm_pool,
};

use super::{Graphics, Seen, TestClient, pool_file};

pub fn parse(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    match iface {
        Iface::ExtSessionLockV1 => Some(match session::Event::parse(opcode, args).unwrap() {
            session::Event::Locked => Seen::Locked(object),
            session::Event::Finished => Seen::NotLocked(object),
        }),
        Iface::ExtSessionLockSurfaceV1 => {
            let covering::Event::Configure {
                serial,
                width,
                height,
            } = covering::Event::parse(opcode, args).unwrap();
            Some(Seen::Cover {
                object,
                serial,
                size: (width as i32, height as i32),
            })
        }
        _ => None,
    }
}

impl TestClient {
    pub fn lock(&mut self, locker: u32) -> u32 {
        let id = self.new_object(Iface::ExtSessionLockV1);
        self.send(|out| manager::req::lock(out, locker, id));
        id
    }

    pub fn lock_surface(&mut self, lock: u32, surface: u32, output: u32) -> u32 {
        let id = self.new_object(Iface::ExtSessionLockSurfaceV1);
        self.send(|out| session::req::get_lock_surface(out, lock, id, surface, output));
        id
    }

    /// The latest configure of a lock surface.
    pub fn cover(&self, object: u32) -> (u32, (i32, i32)) {
        let found = self.seen.iter().rev().find_map(|s| match s {
            Seen::Cover {
                object: o,
                serial,
                size,
            } if *o == object => Some((*serial, *size)),
            _ => None,
        });
        found.unwrap_or_else(|| panic!("no configure: {:?}", self.seen))
    }

    pub fn ack_cover(&mut self, object: u32, serial: u32) {
        self.send(|out| covering::req::ack_configure(out, object, serial));
    }

    pub fn unlock(&mut self, lock: u32) {
        self.send(|out| session::req::unlock_and_destroy(out, lock));
    }

    pub fn destroy_lock(&mut self, lock: u32) {
        self.send(|out| session::req::destroy(out, lock));
    }

    pub fn destroy_cover(&mut self, object: u32) {
        self.send(|out| covering::req::destroy(out, object));
    }

    /// A buffer of one colour.
    pub fn painted(&mut self, g: Graphics, size: (i32, i32), colour: u32) -> u32 {
        self.painted_as(g, size, colour, format::XRGB8888)
    }

    /// The same of a format: `ARGB8888` lets through, its colour already
    /// multiplied by the alpha.
    pub fn painted_as(&mut self, g: Graphics, (w, h): (i32, i32), colour: u32, format: u32) -> u32 {
        let len = w * h * 4;
        let file = std::fs::File::from(pool_file(len as u64));
        let row: Vec<u8> = (0..w * h).flat_map(|_| colour.to_ne_bytes()).collect();
        std::os::unix::fs::FileExt::write_all_at(&file, &row, 0).unwrap();
        let pool = self.pool(g, file.into(), len);
        let buffer = self.buffer_in(pool, [0, w, h, w * 4], format);
        self.send(|out| wl_shm_pool::req::destroy(out, pool));
        buffer
    }
}
