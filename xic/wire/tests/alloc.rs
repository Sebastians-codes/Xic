//! Steady-state encoding, sending, receiving and decoding allocate nothing.

mod counting;

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use counting::allocations;

use wire::conn::{Conn, Fill, Flush};
use wire::proto::{wl_keyboard, wl_shm, wl_surface, xdg_toplevel};

/// Sends a string, an array, integers and a descriptor, and decodes them.
fn round(client: &mut Conn, server: &mut Conn, fd: &OwnedFd) {
    let fd = fd.try_clone().unwrap();
    client
        .send(|out| {
            xdg_toplevel::req::set_title(out, 7, "a window title")?;
            wl_surface::req::damage(out, 5, 0, 0, 640, 480)?;
            wl_keyboard::ev::enter(out, 9, 1, 5, &[1, 2, 3])?;
            wl_shm::req::create_pool(out, 3, 4, fd, 64)
        })
        .unwrap();
    assert_eq!(client.flush().unwrap(), Flush::Done);
    assert_eq!(server.fill().unwrap(), Fill::Read);
    let mut decoded = 0;
    while let Some(mut message) = server.next_message().unwrap() {
        let (opcode, args) = (message.opcode, &mut message.args);
        match message.object {
            7 => drop(xdg_toplevel::Request::parse(opcode, args).unwrap()),
            5 => drop(wl_surface::Request::parse(opcode, args).unwrap()),
            9 => drop(wl_keyboard::Event::parse(opcode, args).unwrap()),
            _ => drop(wl_shm::Request::parse(opcode, args).unwrap()),
        }
        decoded += 1;
    }
    assert_eq!(decoded, 4);
}

#[test]
fn the_counter_sees_allocations() {
    assert!(allocations(|| drop(std::hint::black_box(vec![1_u8; 32]))) >= 1);
}

#[test]
fn encoding_and_decoding_messages_allocates_nothing() {
    let (a, b) = UnixStream::pair().unwrap();
    let mut client = Conn::new(a, 1 << 16).unwrap();
    let mut server = Conn::new(b, 1 << 16).unwrap();
    let fd: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
    round(&mut client, &mut server, &fd);
    let counted = allocations(|| {
        for _ in 0..1000 {
            round(&mut client, &mut server, &fd);
        }
    });
    assert_eq!(counted, 0);
}
