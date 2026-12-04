//! Asks the host compositor which GPU it renders with (`zwp_linux_dmabuf_v1`
//! default feedback), over a connection of its own: no window is made. It
//! blocks, so it is for startup and tools, never for the loop.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use wire::codec::{Error, NewId};
use wire::conn::{Conn, Fill};
use wire::proto::{
    Iface, wl_callback, wl_display, wl_registry, zwp_linux_dmabuf_feedback_v1, zwp_linux_dmabuf_v1,
};

use super::broken;
use crate::backend::drm_node::DrmNode;
use crate::backend::poll::PollSet;

/// The version of `zwp_linux_dmabuf_v1` that has feedback.
const FEEDBACK_SINCE: u32 = 4;
const LIMIT: Duration = Duration::from_secs(2);

// Our objects; there are never others.
const REGISTRY: u32 = 2;
const GLOBALS: u32 = 3;
const DMABUF: u32 = 4;
const FEEDBACK: u32 = 5;
const DONE: u32 = 6;

#[derive(Default)]
struct Heard {
    dmabuf: Option<u32>,
    node: Option<DrmNode>,
    announced: bool,
    finished: bool,
}

fn malformed(_: Error) -> io::Error {
    broken("malformed event")
}

/// The GPU the host behind `socket` prefers; `None` if it does not say.
pub fn main_device(socket: UnixStream) -> io::Result<Option<DrmNode>> {
    let mut conn = Conn::new(socket, 4096)?;
    send(&mut conn, |out| {
        wl_display::req::get_registry(out, 1, REGISTRY)?;
        wl_display::req::sync(out, 1, GLOBALS)
    })?;
    let mut heard = Heard::default();
    let started = Instant::now();
    let mut asked = false;
    while !heard.finished {
        if heard.announced && !asked {
            let Some(name) = heard.dmabuf else {
                return Ok(None);
            };
            ask(&mut conn, name)?;
            asked = true;
        }
        let left = LIMIT.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(broken("no answer in time"));
        }
        let mut polled = PollSet::default();
        polled.watch(conn.as_fd(), false);
        polled.wait(Some(left))?;
        let fill = conn.fill().map_err(|e| broken(&format!("{e:?}")))?;
        while hear(&mut conn, &mut heard)? {}
        if fill == Fill::Closed && !heard.finished {
            return Err(broken("closed"));
        }
    }
    Ok(heard.node)
}

fn send(
    conn: &mut Conn,
    write: impl FnOnce(&mut wire::codec::Out) -> Result<(), Error>,
) -> io::Result<()> {
    conn.send(write).map_err(|e| broken(&format!("{e:?}")))?;
    conn.flush().map(drop)
}

fn ask(conn: &mut Conn, name: u32) -> io::Result<()> {
    let new = NewId {
        interface: Iface::ZwpLinuxDmabufV1.name(),
        version: FEEDBACK_SINCE,
        id: DMABUF,
    };
    send(conn, |out| {
        wl_registry::req::bind(out, REGISTRY, name, new)?;
        zwp_linux_dmabuf_v1::req::get_default_feedback(out, DMABUF, FEEDBACK)?;
        wl_display::req::sync(out, 1, DONE)
    })
}

/// Handles the next buffered event; false when there is none.
fn hear(conn: &mut Conn, heard: &mut Heard) -> io::Result<bool> {
    let next = conn.next_message().map_err(|e| broken(&format!("{e:?}")))?;
    let Some(mut message) = next else {
        return Ok(false);
    };
    let (opcode, args) = (message.opcode, &mut message.args);
    match message.object {
        1 => {
            if let wl_display::Event::Error { .. } =
                wl_display::Event::parse(opcode, args).map_err(malformed)?
            {
                return Err(broken("protocol error"));
            }
        }
        REGISTRY => {
            if let wl_registry::Event::Global {
                name,
                interface,
                version,
            } = wl_registry::Event::parse(opcode, args).map_err(malformed)?
                && interface == Iface::ZwpLinuxDmabufV1.name()
                && version >= FEEDBACK_SINCE
            {
                heard.dmabuf = Some(name);
            }
        }
        GLOBALS | DONE => {
            wl_callback::Event::parse(opcode, args).map_err(malformed)?;
            heard.announced = true;
            heard.finished |= message.object == DONE;
        }
        // Formats announced on binding, ahead of the feedback.
        DMABUF => {
            zwp_linux_dmabuf_v1::Event::parse(opcode, args).map_err(malformed)?;
        }
        FEEDBACK => {
            // Parsed whatever it is, so its descriptor is claimed.
            let event =
                zwp_linux_dmabuf_feedback_v1::Event::parse(opcode, args).map_err(malformed)?;
            if let zwp_linux_dmabuf_feedback_v1::Event::MainDevice { device } = event {
                let bytes = device.try_into().map_err(|_| broken("odd device number"))?;
                heard.node = Some(DrmNode::from_device(u64::from_ne_bytes(bytes)));
            }
        }
        _ => return Err(broken("event from no object")),
    }
    Ok(true)
}
