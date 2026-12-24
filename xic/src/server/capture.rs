//! Screen capture (`ext-image-copy-capture-v1`) as clients see it: their
//! sessions, what buffers each is told to bring, the frames they ask for and
//! what became of them. Drawing the pictures is the loop's
//! (`event_loop/capture.rs`).

mod picked;
mod target;
mod view;

use std::time::Duration;

use layout::Rect;
use wire::proto::ext_image_copy_capture_frame_v1::{self as frame, ev as frame_ev, failure_reason};
use wire::proto::ext_image_copy_capture_session_v1::ev;
use wire::proto::{Iface, wl_output, wl_shm};

use super::{ClientId, Cx, Data, Fault, Server};
use crate::log::Level;
use crate::surface::BufferId;
use crate::surface::dmabuf::XRGB;
use crate::surface::shm::XRGB8888;

pub use picked::{Captured, Kinds, Picked, Question};
pub use target::Target;
pub use view::{Seen, View};

/// The most rectangles of buffer damage kept; more become the one round all.
const MOST_DAMAGE: usize = 16;

/// What a frame object has been told.
#[derive(Debug, Default)]
pub struct Frame {
    /// Its session.
    session: u64,
    buffer: Option<BufferId>,
    /// What the client says is stale in its buffer.
    damage: Vec<Rect>,
    /// `capture` was sent.
    asked: bool,
}

#[derive(Debug)]
struct Session {
    key: u64,
    client: ClientId,
    object: u32,
    /// `None` once there is nothing to capture.
    of: Option<Captured>,
    cursors: bool,
    /// The size and whether dmabufs were offered, as last told.
    told: Option<((i32, i32), bool)>,
    /// Its frame object, while there is one.
    frame: Option<u32>,
    /// Counts the captures asked for; the last one waits while `waiting`.
    asked: u64,
    waiting: bool,
}

#[derive(Debug, Default)]
pub struct Captures {
    sessions: Vec<Session>,
    made: u64,
    /// What the clients shown less than a monitor are shown.
    views: Vec<(ClientId, View)>,
    /// What the user is asked, the first of them now.
    asked: Vec<picked::Asked>,
    alone: Vec<picked::Alone>,
    /// A frame made over another was logged.
    superseded: bool,
}

impl Captures {
    fn find(&mut self, key: u64) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.key == key)
    }

    pub(super) fn gone(&mut self, client: ClientId) {
        self.sessions.retain(|s| s.client != client);
        self.views.retain(|v| v.0 != client);
        self.asker_gone(client);
    }
}

/// A capture somebody waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Job {
    pub key: u64,
    /// Tells this request from the session's earlier ones.
    pub request: u64,
    /// The monitor's registry name; `None` for a window, wherever it is.
    pub output: Option<u32>,
    pub size: (i32, i32),
    /// What of the monitor, if not all of it.
    pub seen: Option<Seen>,
    /// The pointer is to be in the picture.
    pub cursors: bool,
}

/// Why a frame could not be filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unknown,
    /// The buffer is not what the session asks for.
    Constraints,
    Stopped,
}

impl Failure {
    fn reason(self) -> u32 {
        match self {
            Failure::Unknown => failure_reason::UNKNOWN,
            Failure::Constraints => failure_reason::BUFFER_CONSTRAINTS,
            Failure::Stopped => failure_reason::STOPPED,
        }
    }
}

impl Cx<'_> {
    /// A session on `of`, or on nothing: then it is stopped at once.
    pub fn capture_session(
        &mut self,
        id: u32,
        of: Option<Captured>,
        cursors: bool,
    ) -> Result<(), Fault> {
        let captures = &mut self.shared.captures;
        captures.made += 1;
        let key = captures.made;
        self.resources.set(id, Data::CaptureSession(key));
        let mut new = Session {
            key,
            client: self.client,
            object: id,
            of,
            cursors,
            told: None,
            frame: None,
            asked: 0,
            waiting: false,
        };
        match of.and_then(|of| self.shared.capture_size(self.client, of)) {
            Some(size) => {
                let dmabufs = self.shared.dmabuf.is_some();
                new.told = Some((size, dmabufs));
                self.shared.captures.sessions.push(new);
                self.tell_constraints(id, size)
            }
            None => {
                new.of = None;
                self.shared.captures.sessions.push(new);
                self.send(id, |out| ev::stopped(out, id))
            }
        }
    }

    fn tell_constraints(&mut self, id: u32, (w, h): (i32, i32)) -> Result<(), Fault> {
        self.send(id, |out| ev::buffer_size(out, id, w as u32, h as u32))?;
        self.send(id, |out| ev::shm_format(out, id, wl_shm::format::XRGB8888))?;
        if let Some(offer) = &self.shared.dmabuf {
            let modifiers: Vec<u8> = offer
                .formats
                .iter()
                .filter(|f| f.fourcc == XRGB && f.drawable)
                .flat_map(|f| f.modifier.to_ne_bytes())
                .collect();
            if !modifiers.is_empty() {
                let device = offer.device.to_ne_bytes();
                self.send(id, |out| ev::dmabuf_device(out, id, &device))?;
                self.send(id, |out| ev::dmabuf_format(out, id, XRGB, &modifiers))?;
            }
        }
        self.send(id, |out| ev::done(out, id))
    }

    /// The session object goes; a capture of it that waits fails.
    pub fn end_capture_session(&mut self, id: u32) -> Result<(), Fault> {
        let Data::CaptureSession(key) = *self.resources.data(id) else {
            return Ok(());
        };
        let sessions = &mut self.shared.captures.sessions;
        let Some(at) = sessions.iter().position(|s| s.key == key) else {
            return Ok(());
        };
        let ended = sessions.remove(at);
        match ended.frame.filter(|_| ended.waiting) {
            Some(frame) => self.fail_frame(frame, Failure::Stopped),
            None => Ok(()),
        }
    }

    pub fn capture_frame(&mut self, id: u32, new: u32, version: u32) -> Result<(), Fault> {
        let Data::CaptureSession(key) = *self.resources.data(id) else {
            return Err(Fault::invalid_object(id, "not a capture session"));
        };
        let captures = &mut self.shared.captures;
        let mut over = false;
        if let Some(session) = captures.find(key) {
            over = session.frame.replace(new).is_some();
            // What the last one waited for is not made.
            session.waiting = false;
        }
        // The protocol has an error for this. The screen-share portal does it
        // when its stream pauses and resumes, and forgets the first frame, so
        // that one is told nothing: the error would end the share, and so
        // would `failed`, which it takes to be about the new one.
        if over && !std::mem::replace(&mut captures.superseded, true) {
            crate::log!(
                Level::Warn,
                "a program asked for a capture frame without destroying its last: \
                 the new one takes its place"
            );
        }
        self.create(new, Iface::ExtImageCopyCaptureFrameV1, version)?;
        let state = Frame {
            session: key,
            ..Frame::default()
        };
        self.resources.set(new, Data::CaptureFrame(Box::new(state)));
        Ok(())
    }

    /// The frame object `id`, if nothing was asked of it yet.
    fn untouched(&mut self, id: u32) -> Result<&mut Frame, Fault> {
        match self.resources.data_mut(id) {
            Some(Data::CaptureFrame(state)) if !state.asked => Ok(state),
            _ => Err(Fault::protocol(
                id,
                frame::error::ALREADY_CAPTURED,
                "the frame was captured",
            )),
        }
    }

    pub fn capture_attach(&mut self, id: u32, buffer: u32) -> Result<(), Fault> {
        let found = self.resources.buffer(buffer);
        let found = found.ok_or(Fault::invalid_object(id, "not a buffer"))?;
        self.untouched(id)?.buffer = Some(found);
        Ok(())
    }

    pub fn capture_damage(&mut self, id: u32, [x, y, w, h]: [i32; 4]) -> Result<(), Fault> {
        let state = self.untouched(id)?;
        if x < 0 || y < 0 || w <= 0 || h <= 0 {
            return Err(Fault::protocol(
                id,
                frame::error::INVALID_BUFFER_DAMAGE,
                "damage outside the buffer",
            ));
        }
        // No buffer reaches past this, so sums of these do not overflow.
        const FAR: i32 = 1 << 20;
        let rect = Rect::new(x.min(FAR), y.min(FAR), w.min(FAR), h.min(FAR));
        if state.damage.len() == MOST_DAMAGE {
            let all = state.damage.drain(..).fold(rect, round);
            state.damage.push(all);
        } else {
            state.damage.push(rect);
        }
        Ok(())
    }

    pub fn capture(&mut self, id: u32) -> Result<(), Fault> {
        let state = self.untouched(id)?;
        let (key, buffer) = (state.session, state.buffer);
        let Some(buffer) = buffer else {
            return Err(Fault::protocol(
                id,
                frame::error::NO_BUFFER,
                "no buffer attached",
            ));
        };
        state.asked = true;
        let session = self.shared.captures.find(key);
        // One another has taken the place of.
        if session.as_ref().is_some_and(|s| s.frame != Some(id)) {
            return Ok(());
        }
        let Some(of) = session.and_then(|s| s.of) else {
            return self.fail_frame(id, Failure::Stopped);
        };
        let size = self.shared.capture_size(self.client, of);
        if !size.is_some_and(|size| self.capture_fits(buffer, size)) {
            return self.fail_frame(id, Failure::Constraints);
        }
        if let Some(session) = self.shared.captures.find(key) {
            session.asked += 1;
            session.waiting = true;
        }
        Ok(())
    }

    /// Whether a buffer is what a session of this size asks for.
    fn capture_fits(&self, buffer: BufferId, size: (i32, i32)) -> bool {
        use crate::surface::shm::Memory;
        let Some(buffer) = self.resources.shm.buffer(buffer) else {
            return false;
        };
        let layout = buffer.layout;
        let format = match &buffer.memory {
            Memory::Pool(_) => layout.format == XRGB8888 && layout.stride % 4 == 0,
            Memory::Dmabuf(dmabuf) => dmabuf.fourcc == XRGB,
            Memory::Pixel(_) => false,
        };
        format && (layout.width, layout.height) == size
    }

    pub fn end_capture_frame(&mut self, id: u32) {
        let Data::CaptureFrame(state) = self.resources.data(id) else {
            return;
        };
        let key = state.session;
        if let Some(session) = self.shared.captures.find(key)
            && session.frame == Some(id)
        {
            session.frame = None;
            session.waiting = false;
        }
    }

    fn fail_frame(&mut self, id: u32, why: Failure) -> Result<(), Fault> {
        self.send(id, |out| frame_ev::failed(out, id, why.reason()))
    }

    fn ready_frame(&mut self, id: u32, damage: &[Rect], at: Duration) -> Result<(), Fault> {
        let normal = wl_output::transform::NORMAL;
        self.send(id, |out| frame_ev::transform(out, id, normal))?;
        for rect in damage {
            let (x, y, w, h) = (rect.loc.x, rect.loc.y, rect.size.w, rect.size.h);
            self.send(id, |out| frame_ev::damage(out, id, x, y, w, h))?;
        }
        let (seconds, nanoseconds) = (at.as_secs(), at.subsec_nanos());
        self.send(id, |out| {
            let high = (seconds >> 32) as u32;
            frame_ev::presentation_time(out, id, high, seconds as u32, nanoseconds)
        })?;
        self.send(id, |out| frame_ev::ready(out, id))
    }
}

/// The rectangle round both.
fn round(a: Rect, b: Rect) -> Rect {
    let x = a.loc.x.min(b.loc.x);
    let y = a.loc.y.min(b.loc.y);
    let right = a.right().max(b.right());
    let bottom = a.bottom().max(b.bottom());
    Rect::new(x, y, right - x, bottom - y)
}

impl Server {
    /// Tells the sessions whose monitor changed or went, and puts the
    /// captures waited for into `jobs`.
    pub fn capture_jobs(&mut self, jobs: &mut Vec<Job>) {
        jobs.clear();
        let mut at = 0;
        while let Some(session) = self.shared.captures.sessions.get(at) {
            let (key, client, object) = (session.key, session.client, session.object);
            if let Some(of) = session.of {
                let size = self.shared.capture_size(client, of);
                let now = size.map(|size| (size, self.shared.dmabuf.is_some()));
                if now != session.told {
                    self.capture_changed(key, client, object, now.map(|n| n.0));
                }
            }
            let session = &self.shared.captures.sessions.get(at);
            if let Some(s) = session
                && let (true, Some(of), Some((size, _))) = (s.waiting, s.of, s.told)
            {
                jobs.push(Job {
                    key: s.key,
                    request: s.asked,
                    output: match of {
                        Captured::Output(output) => Some(output),
                        Captured::Window(_) => None,
                    },
                    size,
                    seen: self.shared.captures.seen(s.client, of),
                    cursors: s.cursors,
                });
            }
            at += 1;
        }
    }

    /// Whether any capture session is open.
    pub fn capturing(&self) -> bool {
        !self.shared.captures.sessions.is_empty()
    }

    /// Whether request `request` of session `key` still waits.
    pub fn capture_current(&self, key: u64, request: u64) -> bool {
        let mut sessions = self.shared.captures.sessions.iter();
        sessions.any(|s| s.key == key && s.waiting && s.asked == request)
    }

    /// Whether the session of this key is still there.
    pub fn captured(&self, key: u64) -> bool {
        self.shared.captures.sessions.iter().any(|s| s.key == key)
    }

    /// The session's monitor is now `size` large, or gone: it is told, and a
    /// capture that waits fails.
    fn capture_changed(
        &mut self,
        key: u64,
        client: ClientId,
        object: u32,
        size: Option<(i32, i32)>,
    ) {
        let dmabufs = self.shared.dmabuf.is_some();
        let Some(session) = self.shared.captures.find(key) else {
            return;
        };
        let resized = session.told.map(|t| t.0) != size;
        session.told = size.map(|size| (size, dmabufs));
        if size.is_none() {
            session.of = None;
        }
        // Only new dmabufs: what waits still fits.
        let failed = session.frame.filter(|_| session.waiting && resized);
        if failed.is_some() {
            session.waiting = false;
        }
        self.on_client(client, |cx| {
            match size {
                Some(size) => cx.tell_constraints(object, size)?,
                None => cx.send(object, |out| ev::stopped(out, object))?,
            }
            match (failed, size) {
                (Some(frame), Some(_)) => cx.fail_frame(frame, Failure::Constraints),
                (Some(frame), None) => cx.fail_frame(frame, Failure::Stopped),
                (None, _) => Ok(()),
            }
        });
    }

    /// The capture of session `key` is in its buffer, `damage` of it changed
    /// since the last one, as the monitor shows it at `at`.
    pub fn capture_ready(&mut self, key: u64, damage: &[Rect], at: Duration) {
        if let Some((client, frame)) = self.capture_over(key) {
            self.on_client(client, |cx| cx.ready_frame(frame, damage, at));
        }
    }

    pub fn capture_failed(&mut self, key: u64, why: Failure) {
        if let Some((client, frame)) = self.capture_over(key) {
            self.on_client(client, |cx| cx.fail_frame(frame, why));
        }
    }

    /// The waiting capture of `key` waits no more: whose frame it was.
    fn capture_over(&mut self, key: u64) -> Option<(ClientId, u32)> {
        let session = self.shared.captures.find(key)?;
        let frame = session.frame.filter(|_| session.waiting)?;
        session.waiting = false;
        Some((session.client, frame))
    }
}
