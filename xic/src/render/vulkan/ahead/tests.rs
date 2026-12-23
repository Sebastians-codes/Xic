use std::os::fd::AsFd;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use ash::vk::Handle;

use super::*;
use crate::backend::poll::{self, PollSet};
use crate::surface::dmabuf::{Plane, XRGB};

const LIMIT: Duration = Duration::from_secs(1);

/// Makes image N of the N the test sends, refusing 0; says what it frees.
struct Fake {
    makes: Receiver<u64>,
    freed: Sender<u64>,
}

impl Driver for Fake {
    fn make(&self, _: &Order) -> Option<Handles> {
        let number = self.makes.recv_timeout(LIMIT).unwrap_or(0);
        (number > 0).then(|| handles(number))
    }

    fn free(&self, handles: Handles) {
        let _ = self.freed.send(handles.image.as_raw());
    }
}

fn handles(number: u64) -> Handles {
    Handles {
        image: vk::Image::from_raw(number),
        ..Default::default()
    }
}

fn device() -> vk::Device {
    vk::Device::from_raw(7)
}

fn started() -> (Ahead, Sender<u64>, Receiver<u64>) {
    let ((make, makes), (freed, frees)) = (channel(), channel());
    (Ahead::start(Fake { makes, freed }, device()), make, frees)
}

fn buffer() -> Dmabuf {
    let fd = Arc::new(File::open("/dev/null").unwrap().into());
    Dmabuf {
        serial: 1,
        width: 16,
        height: 16,
        fourcc: XRGB,
        modifier: 0,
        planes: vec![Plane {
            counted: Default::default(),
            fd,
            offset: 0,
            stride: 64,
        }],
        early: None,
    }
}

/// The import of a buffer, in a turn that ends with it.
fn begun(importer: &Importer, buffer: &Dmabuf) -> Arc<Import> {
    let import = importer.order(buffer);
    importer.send();
    import
}

fn wait(import: &Import) {
    if let Some(fd) = import.unfinished() {
        let mut polled = PollSet::default();
        polled.watch(fd.as_fd(), false);
        assert_eq!(polled.wait(Some(LIMIT)).unwrap(), 1, "never told");
    }
}

#[test]
fn an_import_is_waited_for_until_it_is_made_and_not_after() {
    let (ahead, make, _) = started();
    let import = begun(ahead.importer(), &buffer());
    let told = import.unfinished().expect("not made yet");
    assert!(!poll::ready(told.as_fd()).unwrap());
    assert_eq!(import.found(device()), Found::Nothing);
    make.send(3).unwrap();
    wait(&import);
    assert!(import.unfinished().is_none());
    assert_eq!(import.found(device()), Found::Made(handles(3)));
    let other = vk::Device::from_raw(8);
    assert_eq!(import.found(other), Found::Nothing, "another renderer's");
}

#[test]
fn a_refused_import_ends_the_wait_too() {
    let (ahead, make, _) = started();
    let import = begun(ahead.importer(), &buffer());
    make.send(0).unwrap();
    wait(&import);
    assert_eq!(import.found(device()), Found::Refused);
}

#[test]
fn an_import_is_freed_once_the_last_that_shares_it_lets_go() {
    let (ahead, make, frees) = started();
    let import = begun(ahead.importer(), &buffer());
    make.send(3).unwrap();
    wait(&import);
    let shown = Arc::clone(&import);
    drop(import);
    // In turn: had the first gone, it would come before this.
    ahead.importer().free(handles(9)).unwrap();
    assert_eq!(frees.recv_timeout(LIMIT), Ok(9));
    drop(shown);
    ahead.importer().send();
    assert_eq!(frees.recv_timeout(LIMIT), Ok(3));
}

#[test]
fn a_buffer_gone_before_its_import_is_made_leaves_nothing() {
    let (ahead, make, frees) = started();
    let first = begun(ahead.importer(), &buffer());
    drop(begun(ahead.importer(), &buffer()));
    make.send(3).unwrap();
    wait(&first);
    let last = begun(ahead.importer(), &buffer());
    make.send(4).unwrap();
    wait(&last);
    assert_eq!(last.found(device()), Found::Made(handles(4)), "one skipped");
    drop((first, last, ahead));
    let mut freed: Vec<u64> = frees.try_iter().collect();
    freed.sort_unstable();
    assert_eq!(freed, [3, 4]);
}

#[test]
fn a_renderer_takes_what_it_made_with_it_though_buffers_stay() {
    let (ahead, make, frees) = started();
    let importer = ahead.importer().clone();
    let import = begun(&importer, &buffer());
    make.send(3).unwrap();
    wait(&import);
    drop(ahead);
    assert_eq!(frees.try_iter().collect::<Vec<_>>(), [3]);
    assert_eq!(import.found(device()), Found::Nothing);
    let late = begun(&importer, &buffer());
    assert!(late.unfinished().is_none(), "nobody to make it");
    assert_eq!(late.found(device()), Found::Nothing);
    assert_eq!(importer.free(handles(5)), Err(handles(5)));
}

/// A submit waits for what the thread has the driver do, so a turn's picture
/// goes first.
#[test]
fn the_thread_gets_a_turns_orders_only_at_its_end() {
    let (ahead, make, frees) = started();
    let import = ahead.importer().order(&buffer());
    make.send(3).unwrap();
    // Straight to the thread: an order sent earlier would be done by then.
    ahead.importer().free(handles(9)).unwrap();
    assert_eq!(frees.recv_timeout(LIMIT), Ok(9));
    assert!(import.unfinished().is_some(), "made during the turn");
    ahead.importer().send();
    wait(&import);
    assert_eq!(import.found(device()), Found::Made(handles(3)));
    drop(import);
    ahead.importer().free(handles(9)).unwrap();
    assert_eq!(frees.recv_timeout(LIMIT), Ok(9), "freed during the turn");
    ahead.importer().send();
    assert_eq!(frees.recv_timeout(LIMIT), Ok(3));
}

/// Closing the last descriptor of a dmabuf frees it, in the driver.
#[test]
fn a_buffers_descriptors_are_closed_by_the_thread() {
    let (ahead, make, _frees) = started();
    let buffer = buffer();
    let fd = Arc::downgrade(&buffer.planes[0].fd);
    let import = begun(ahead.importer(), &buffer);
    make.send(3).unwrap();
    wait(&import);
    drop((buffer, import));
    assert!(fd.strong_count() > 0, "closed by the loop");
    drop(ahead);
    assert_eq!(fd.strong_count(), 0);
}
