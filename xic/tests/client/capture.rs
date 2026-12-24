//! The test client as a tool that captures the screen.

use wire::codec::Args;
use wire::proto::ext_image_copy_capture_frame_v1::{self as frame, req as frames};
use wire::proto::ext_image_copy_capture_session_v1::{self as session, req as sessions};
use wire::proto::{Iface, ext_image_copy_capture_manager_v1 as manager};
use wire::proto::{ext_output_image_capture_source_manager_v1 as outputs, wl_shm::format};
use wire::proto::{xic_pick_v1 as pick, xic_picker_v1 as picker};
use xic::event_loop::EventLoop;

use super::{Graphics, Seen, TestClient, pool_file};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Size(u32, u32),
    Format(u32),
    Device(Vec<u8>),
    Dmabuf(u32, Vec<u8>),
    Done,
    Stopped,
    Transform(u32),
    Damage([i32; 4]),
    Time(u64, u32),
    Ready,
    Failed(u32),
    /// Of the user's pick: its kind, name and size.
    Picked(u32, String, (i32, i32)),
    Cancelled,
}

pub fn parse(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    let heard = match iface {
        Iface::ExtImageCopyCaptureSessionV1 => match session::Event::parse(opcode, args).unwrap() {
            session::Event::BufferSize { width, height } => Heard::Size(width, height),
            session::Event::ShmFormat { format } => Heard::Format(format),
            session::Event::DmabufDevice { device } => Heard::Device(device.to_vec()),
            session::Event::DmabufFormat { format, modifiers } => {
                Heard::Dmabuf(format, modifiers.to_vec())
            }
            session::Event::Done => Heard::Done,
            session::Event::Stopped => Heard::Stopped,
        },
        Iface::XicPickV1 => match pick::Event::parse(opcode, args).unwrap() {
            pick::Event::Cancelled => Heard::Cancelled,
            pick::Event::Picked {
                kind,
                name,
                width,
                height,
                ..
            } => Heard::Picked(kind, name.to_owned(), (width, height)),
        },
        _ => match frame::Event::parse(opcode, args).unwrap() {
            frame::Event::Transform { transform } => Heard::Transform(transform),
            frame::Event::Damage {
                x,
                y,
                width,
                height,
            } => Heard::Damage([x, y, width, height]),
            frame::Event::PresentationTime {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => Heard::Time(u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo), tv_nsec),
            frame::Event::Ready => Heard::Ready,
            frame::Event::Failed { reason } => Heard::Failed(reason),
        },
    };
    Some(Seen::Capture(object, heard))
}

/// The managers and monitor a capture is made with.
#[derive(Clone, Copy)]
pub struct Capture {
    pub sources: u32,
    pub manager: u32,
    pub output: u32,
}

impl TestClient {
    pub fn capture_globals(&mut self) -> Capture {
        Capture {
            sources: self.bound("ext_output_image_capture_source_manager_v1"),
            manager: self.bound("ext_image_copy_capture_manager_v1"),
            output: self.bound("wl_output"),
        }
    }

    pub fn capture_source(&mut self, c: Capture) -> u32 {
        let id = self.new_object(Iface::ExtImageCaptureSourceV1);
        self.send(|out| outputs::req::create_source(out, c.sources, id, c.output));
        id
    }

    pub fn capture_session(&mut self, c: Capture, options: u32) -> u32 {
        let source = self.capture_source(c);
        let id = self.new_object(Iface::ExtImageCopyCaptureSessionV1);
        self.send(|out| manager::req::create_session(out, c.manager, id, source, options));
        id
    }

    /// Has the user asked for something of `kinds` to share with `app`.
    pub fn pick(&mut self, picker: u32, kinds: u32, app: &str) -> u32 {
        let id = self.new_object(Iface::XicPickV1);
        self.send(|out| picker::req::pick(out, picker, id, kinds, app));
        id
    }

    /// A capture session on what was picked, the pointer in its pictures.
    pub fn capture_picked(&mut self, manager: u32, picked: u32) -> u32 {
        let source = self.new_object(Iface::ExtImageCaptureSourceV1);
        self.send(|out| pick::req::create_source(out, picked, source));
        let id = self.new_object(Iface::ExtImageCopyCaptureSessionV1);
        self.send(|out| manager::req::create_session(out, manager, id, source, 1));
        id
    }

    pub fn capture_frame(&mut self, session: u32) -> u32 {
        let id = self.new_object(Iface::ExtImageCopyCaptureFrameV1);
        self.send(|out| sessions::create_frame(out, session, id));
        id
    }

    pub fn end_frame(&mut self, frame: u32) {
        self.send(|out| frames::destroy(out, frame));
    }

    pub fn attach_capture(&mut self, frame: u32, buffer: u32) {
        self.send(|out| frames::attach_buffer(out, frame, buffer));
    }

    pub fn stale(&mut self, frame: u32, [x, y, w, h]: [i32; 4]) {
        self.send(|out| frames::damage_buffer(out, frame, x, y, w, h));
    }

    pub fn take(&mut self, frame: u32) {
        self.send(|out| frames::capture(out, frame));
    }

    /// A shared-memory buffer of this size, filled with `fill`, and its file.
    pub fn picture(
        &mut self,
        graphics: Graphics,
        (w, h): (i32, i32),
        fill: u32,
    ) -> (u32, std::fs::File) {
        use std::os::unix::fs::FileExt;
        let bytes = fill.to_ne_bytes().repeat((w * h) as usize);
        let fd = pool_file(bytes.len() as u64);
        let file = std::fs::File::from(fd.try_clone().unwrap());
        file.write_all_at(&bytes, 0).unwrap();
        let pool = self.pool(graphics, fd, bytes.len() as i32);
        let buffer = self.buffer_in(pool, [0, w, h, w * 4], format::XRGB8888);
        (buffer, file)
    }

    /// What the session or frame `object` has said.
    pub fn heard(&mut self, server: &mut EventLoop, object: u32) -> Vec<Heard> {
        self.roundtrip(server);
        let of = |s: &Seen| match s {
            Seen::Capture(by, heard) if *by == object => Some(heard.clone()),
            _ => None,
        };
        let heard = self.seen.iter().filter_map(of).collect();
        self.seen.retain(|s| of(s).is_none());
        heard
    }
}
