use std::cell::{Cell, RefCell};
use std::fs::File;

use super::*;
use crate::surface::dmabuf::Plane;

/// A plane that numbers its framebuffers and takes what it is told to.
#[derive(Default)]
struct Fake {
    made: Cell<u32>,
    removed: RefCell<Vec<u32>>,
    refuses: Cell<Option<i32>>,
}

impl Primary for Fake {
    fn adopt(&self, _: &Dmabuf) -> io::Result<u32> {
        self.made.set(self.made.get() + 1);
        Ok(self.made.get())
    }

    fn test(&self, _: u32) -> io::Result<()> {
        match self.refuses.get() {
            Some(code) => Err(io::Error::from_raw_os_error(code)),
            None => Ok(()),
        }
    }

    fn remove(&self, framebuffer: u32) {
        self.removed.borrow_mut().push(framebuffer);
    }
}

fn buffer(serial: u64) -> Dmabuf {
    let fd = std::sync::Arc::new(File::open("/dev/null").unwrap().into());
    Dmabuf {
        serial,
        width: 2560,
        height: 1600,
        fourcc: ARGB,
        modifier: 0x0300_0000_0060_6014,
        planes: vec![Plane {
            counted: Default::default(),
            fd,
            offset: 0,
            stride: 10240,
        }],
        early: None,
    }
}

fn asked(direct: &mut Direct, plane: &Fake, serial: u64) -> Option<u32> {
    direct.framebuffer(plane, &buffer(serial), [None, None], "a game")
}

#[test]
fn accepts_a_buffer_once_tried_and_asks_no_more() {
    let (mut direct, plane) = (Direct::default(), Fake::default());
    assert_eq!(asked(&mut direct, &plane, 1), Some(1));
    assert_eq!(asked(&mut direct, &plane, 2), Some(2));
    assert_eq!(asked(&mut direct, &plane, 1), Some(1));
    assert_eq!((direct.of(2), plane.made.get()), (Some(2), 2));
    // Composing took over: the clients' memory is held no more.
    direct.retire(&plane);
    assert_eq!(*plane.removed.borrow(), [2, 1]);
    assert_eq!(direct.of(1), None);
    assert_eq!(asked(&mut direct, &plane, 1), Some(3));
}

#[test]
fn rejects_a_buffer_the_kernels_test_refuses_for_good() {
    let (mut direct, plane) = (Direct::default(), Fake::default());
    plane.refuses.set(Some(libc::EINVAL));
    assert_eq!(asked(&mut direct, &plane, 1), None);
    assert_eq!(*plane.removed.borrow(), [1]);
    plane.refuses.set(None);
    direct.retire(&plane);
    assert_eq!(asked(&mut direct, &plane, 1), None, "known still");
    assert_eq!(plane.made.get(), 1);
}

#[test]
fn a_test_refused_while_the_display_is_anothers_teaches_nothing() {
    let (mut direct, plane) = (Direct::default(), Fake::default());
    plane.refuses.set(Some(libc::EACCES));
    assert_eq!(asked(&mut direct, &plane, 1), None);
    plane.refuses.set(None);
    assert_eq!(asked(&mut direct, &plane, 1), Some(2));
}

#[test]
fn a_flip_refused_after_all_keeps_its_framebuffer_until_composing() {
    let (mut direct, plane) = (Direct::default(), Fake::default());
    asked(&mut direct, &plane, 1);
    direct.refuse(1);
    assert!(direct.refused(1) && plane.removed.borrow().is_empty());
    assert_eq!(asked(&mut direct, &plane, 1), None);
    direct.retire(&plane);
    assert_eq!(*plane.removed.borrow(), [1]);
    assert!(direct.refused(1));
}

#[test]
fn the_oldest_buffer_goes_when_there_are_too_many_but_never_one_on_screen() {
    let (mut direct, plane) = (Direct::default(), Fake::default());
    for serial in 1..=MOST as u64 {
        asked(&mut direct, &plane, serial);
    }
    direct.framebuffer(&plane, &buffer(100), [Some(1), None], "a game");
    assert_eq!(*plane.removed.borrow(), [2], "1 is on screen");
    assert_eq!(direct.of(1), Some(1));
}

#[test]
fn a_buffer_with_alpha_goes_to_the_plane_as_opaque() {
    assert_eq!((opaque(ARGB), opaque(ABGR)), (XRGB, XBGR));
    assert_eq!((opaque(XRGB), opaque(XBGR)), (XRGB, XBGR));
}

#[test]
fn the_log_names_a_buffers_format_and_layout() {
    let said = describe(&buffer(1));
    assert!(
        said.starts_with("AR24 2560x1600 modifier 0x0300000000606014"),
        "{said}"
    );
    assert!(said.contains("0+10240"), "{said}");
}

#[test]
fn accepts_a_reason_that_only_changed_its_size_as_nothing_new() {
    let growing = |n| Some(Why::Scene(Refused::Partial(n, n)));
    assert!(same(growing(1428), growing(1600)));
    assert!(same(Some(Why::Off), Some(Why::Off)));
    assert!(same(None, None));
}

#[test]
fn rejects_another_reason_or_scanning_out_as_the_same() {
    let partial = Some(Why::Scene(Refused::Partial(1600, 1600)));
    assert!(!same(partial, Some(Why::Scene(Refused::Sized(1600, 1600)))));
    assert!(!same(partial, Some(Why::Off)));
    assert!(!same(partial, None));
    assert!(!same(None, Some(Why::Kernel)));
}
