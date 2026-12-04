//! Asking the host which GPU it renders with, against a made-up host.

use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use wire::codec::Out;
use wire::proto::{wl_callback, wl_registry, zwp_linux_dmabuf_feedback_v1};
use xic::backend::drm_node::DrmNode;
use xic::backend::nested::probe::main_device;

/// A host that has already said everything: the answers wait in the socket
/// for the probe's questions, whose ids are fixed.
fn host(dmabuf: Option<u32>, device: Option<&[u8]>) -> (UnixStream, UnixStream) {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let mut out = Out::default();
    wl_registry::ev::global(&mut out, 2, 1, "wl_compositor", 6).unwrap();
    if let Some(version) = dmabuf {
        wl_registry::ev::global(&mut out, 2, 7, "zwp_linux_dmabuf_v1", version).unwrap();
    }
    wl_callback::ev::done(&mut out, 3, 0).unwrap();
    theirs.write_all(&out.bytes).unwrap();
    let mut out = Out::default();
    let table: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
    zwp_linux_dmabuf_feedback_v1::ev::format_table(&mut out, 5, table, 0).unwrap();
    if let Some(device) = device {
        zwp_linux_dmabuf_feedback_v1::ev::main_device(&mut out, 5, device).unwrap();
    }
    zwp_linux_dmabuf_feedback_v1::ev::done(&mut out, 5).unwrap();
    wl_callback::ev::done(&mut out, 6, 0).unwrap();
    let mut conn = wire::conn::Conn::new(theirs.try_clone().unwrap(), 4096).unwrap();
    if dmabuf.is_some_and(|v| v >= 4) {
        conn.send(|to| {
            to.bytes.extend_from_slice(&out.bytes);
            to.fds.extend(out.fds.drain(..));
            Ok(())
        })
        .unwrap();
        conn.flush().unwrap();
    }
    (ours, theirs)
}

#[test]
fn accepts_the_main_device_the_host_names() {
    let device = 0xe281_u64.to_ne_bytes();
    let (socket, _host) = host(Some(5), Some(&device));
    let wanted = DrmNode {
        major: 226,
        minor: 129,
    };
    assert_eq!(main_device(socket).unwrap(), Some(wanted));
}

#[test]
fn a_host_without_feedback_names_nothing() {
    for version in [None, Some(3)] {
        let (socket, _host) = host(version, None);
        assert_eq!(main_device(socket).unwrap(), None);
    }
    let (socket, _host) = host(Some(4), None);
    assert_eq!(main_device(socket).unwrap(), None);
}

#[test]
fn rejects_a_device_number_of_the_wrong_size() {
    let (socket, _host) = host(Some(4), Some(&[1, 2, 3, 4]));
    assert!(main_device(socket).is_err());
}

#[test]
fn rejects_a_host_that_hangs_up() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    drop(theirs);
    assert!(main_device(ours).is_err());
}
