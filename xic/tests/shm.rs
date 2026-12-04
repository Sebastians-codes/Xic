//! Shared memory over the wire: pools and buffers are checked before use.

mod client;

use client::{Graphics, Scenario, TestClient, pool_file};
use wire::proto::wl_display;
use wire::proto::wl_shm::{error, format};
use wire::proto::wl_shm_pool;
use xic::surface::shm::MAX_POOLS;

fn beside_b(act: impl FnOnce(&mut TestClient, Graphics)) -> Scenario {
    Scenario::new().client("b").client("a").run(|c| {
        let g = c.graphics();
        act(c, g);
    })
}

fn accepts(act: impl FnOnce(&mut TestClient, Graphics)) {
    beside_b(act).expect_alive();
}

fn rejects(code: u32, act: impl FnOnce(&mut TestClient, Graphics)) {
    let scenario = beside_b(act).expect_error(code).client("b").expect_alive();
    assert_eq!(scenario.connected(), 1);
}

fn pool_of(file: u64, size: i32) -> impl FnOnce(&mut TestClient, Graphics) {
    move |c, g| {
        c.pool(g, pool_file(file), size);
    }
}

#[test]
fn a_pool_needs_a_positive_size() {
    accepts(pool_of(64, 64));
    rejects(error::INVALID_STRIDE, pool_of(64, 0));
    rejects(error::INVALID_STRIDE, pool_of(64, -1));
}

#[test]
fn a_pool_cannot_be_larger_than_its_file() {
    accepts(pool_of(4096, 64));
    rejects(error::INVALID_FD, pool_of(64, 65));
}

fn buffer_of(shape: [i32; 4], format: u32) -> impl FnOnce(&mut TestClient, Graphics) {
    move |c, g| {
        let pool = c.pool(g, pool_file(64), 64);
        c.buffer_in(pool, shape, format);
    }
}

#[test]
fn buffers_must_lie_inside_the_pool() {
    accepts(buffer_of([0, 4, 4, 16], format::ARGB8888));
    for bad in [[-1, 4, 4, 16], [4, 4, 4, 16], [0, 4, 4, 15], [0, 0, 4, 16]] {
        rejects(error::INVALID_STRIDE, buffer_of(bad, format::ARGB8888));
    }
}

#[test]
fn buffers_need_an_offered_format() {
    accepts(buffer_of([0, 1, 1, 4], format::XRGB8888));
    rejects(
        error::INVALID_FORMAT,
        buffer_of([0, 1, 1, 4], format::RGB565),
    );
}

fn resize(file: u64, to: i32) -> impl FnOnce(&mut TestClient, Graphics) {
    move |c, g| {
        let pool = c.pool(g, pool_file(file), 64);
        c.send(|out| wl_shm_pool::req::resize(out, pool, to));
        c.buffer_in(pool, [0, 4, 8, 16], format::XRGB8888);
    }
}

#[test]
fn a_pool_grows_within_its_file_and_never_shrinks() {
    accepts(resize(256, 128));
    rejects(error::INVALID_FD, resize(256, 32));
    rejects(error::INVALID_FD, resize(100, 128));
}

fn pools(count: usize) -> impl FnOnce(&mut TestClient, Graphics) {
    move |c, g| {
        for _ in 0..count {
            c.pool(g, pool_file(4), 4);
            // Few enough descriptors in flight for the socket.
            let _ = c.conn.flush();
        }
    }
}

#[test]
fn a_client_keeps_only_so_many_pools() {
    accepts(pools(MAX_POOLS));
    rejects(wl_display::error::NO_MEMORY, pools(MAX_POOLS + 1));
}

#[test]
fn a_request_for_a_pool_without_a_descriptor_ends_the_client() {
    rejects(wl_display::error::INVALID_METHOD, |c, g| {
        let id = c.new_object(wire::proto::Iface::WlShmPool);
        c.send(|out| {
            out.message(g.shm, 0, |body| {
                body.uint(id)?;
                body.int(64)
            })
        });
    });
}
