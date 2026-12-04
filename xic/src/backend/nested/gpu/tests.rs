use std::io::Read;
use std::os::unix::net::UnixStream;

use super::*;
use crate::backend::clock::Clock;
use crate::server::{Object, Objects};
use wire::proto::{Iface, zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1};

/// Everything the host would read, as `(object, opcode, body)`.
fn requests(host: &mut UnixStream) -> Vec<(u32, u16, Vec<u8>)> {
    host.set_nonblocking(true).unwrap();
    let mut bytes = Vec::new();
    // Ends with `WouldBlock` once all is read.
    let _ = host.read_to_end(&mut bytes);
    let mut found = Vec::new();
    let mut rest = &bytes[..];
    while rest.len() >= 8 {
        let word = |at: usize| u32::from_ne_bytes(rest[at..at + 4].try_into().unwrap());
        let size = (word(4) >> 16) as usize;
        found.push((word(0), word(4) as u16, rest[8..size].to_vec()));
        rest = &rest[size..];
    }
    found
}

fn export() -> Export {
    Export {
        fd: std::fs::File::open("/dev/null").unwrap().into(),
        modifier: 0,
        planes: vec![(0, 64)],
    }
}

/// libwayland's rule, which the host enforces: a client's new id is a freed
/// one or the next unused.
#[test]
fn the_host_is_told_new_ids_in_the_order_they_were_taken() {
    let (ours, mut host) = UnixStream::pair().unwrap();
    let mut nested = Nested::new(ours, Clock::manual()).unwrap();
    let dmabuf = nested.objects.add(Role::Dmabuf).unwrap();
    nested.setup.dmabuf = dmabuf;
    // Two buffers, as when the host still holds the first.
    for serial in [1, 2] {
        let size = Size { w: 16, h: 16 };
        nested.host_buffer(serial, size, export()).unwrap();
    }
    nested.flush().unwrap();

    let mut ids = Objects::default();
    let any = Object {
        iface: Iface::WlCallback,
        version: 1,
    };
    // The registry and sync of the start, then the dmabuf bound here.
    for id in 2..=dmabuf {
        ids.insert(id, any).unwrap();
    }
    for (object, opcode, body) in requests(&mut host) {
        if object == 1 {
            continue;
        }
        // Both requests that make objects name them in their first word.
        let tables = match object == dmabuf {
            true => zwp_linux_dmabuf_v1::REQUESTS,
            false => zwp_linux_buffer_params_v1::REQUESTS,
        };
        let name = tables[usize::from(opcode)].name;
        if name == "create_params" || name == "create_immed" {
            let new = u32::from_ne_bytes(body[..4].try_into().unwrap());
            assert_eq!(ids.insert(new, any), Ok(()), "id {new} out of order");
        }
    }
}

#[test]
fn accepts_the_cache_folder_named_or_the_one_under_home() {
    let path = |p: &str| Some(PathBuf::from(p));
    assert_eq!(cache_folder(path("/c"), path("/h")), path("/c/xic"));
    assert_eq!(cache_folder(None, path("/h")), path("/h/.cache/xic"));
    assert_eq!(
        cache_folder(path("relative"), path("/h")),
        path("/h/.cache/xic")
    );
}

#[test]
fn rejects_a_cache_folder_without_an_absolute_path() {
    let path = |p: &str| Some(PathBuf::from(p));
    assert_eq!(cache_folder(None, None), None);
    assert_eq!(cache_folder(path(""), path("home")), None);
}
