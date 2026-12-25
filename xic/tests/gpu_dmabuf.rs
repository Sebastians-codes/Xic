//! A dmabuf from another allocation, sampled where it is, on this machine's
//! GPU (`cargo test --features hw`).
#![cfg(feature = "hw")]

mod validated;

#[path = "../wire/tests/counting/mod.rs"]
mod counting;

use std::os::fd::{AsFd, BorrowedFd};
use std::sync::Arc;
use std::time::Duration;

use counting::allocations;
use layout::{Rect, Size};
use validated::Validated;
use xic::backend::fence::{self, Access, Timelines};
use xic::backend::gpu_choice;
use xic::backend::poll::PollSet;
use xic::backend::syncobj;
use xic::render::cpu::{self, Canvas, Image, NoPixels, Pixels};
use xic::render::scene::{Content, Element, Scene, Shown, SurfaceKey};
use xic::render::vulkan::Renderer;
use xic::server::Handle;
use xic::surface::HISTORY;
use xic::surface::dmabuf::{Dmabuf, Early, Plane, XRGB};

const SIZE: Size = Size { w: 640, h: 360 };
const INSIDE: Size = Size { w: 256, h: 192 };

fn renderer() -> Renderer {
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    Renderer::new(wanted).expect("a GPU to render with")
}

/// What the client draws into its buffer: a few rectangles.
fn picture(shade: u32) -> Scene {
    let fill = |x, y, w, h, colour| Element::new(Content::Fill, Rect::new(x, y, w, h), colour);
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: INSIDE,
        elements: vec![
            fill(0, 0, INSIDE.w, INSIDE.h, 0x10_2030 + shade),
            fill(10, 20, 100, 50, 0xff_8000),
            fill(200, 150, 80, 80, 0x00_ff40),
        ],
    }
}

/// A client's dmabuf, drawn by a renderer of its own.
struct Client {
    _gpu: Renderer,
    buffers: Vec<Dmabuf>,
    shown: usize,
}

impl Client {
    fn new(count: usize) -> Self {
        let mut gpu = renderer();
        let (_, formats) = renderer().client_formats().expect("dmabuf support");
        let theirs: Vec<u64> = formats
            .iter()
            .filter(|f| f.fourcc == XRGB && f.planes == 1)
            .map(|f| f.modifier)
            .collect();
        let both: Vec<u64> = gpu
            .modifiers()
            .into_iter()
            .filter(|m| theirs.contains(m))
            .collect();
        let buffers = (0..count)
            .map(|n| {
                let export = gpu.share(INSIDE, &both).expect("an exportable image");
                let drawn = picture(n as u32 * 0x40);
                let whole = [Rect::new(0, 0, INSIDE.w, INSIDE.h)];
                gpu.draw_image(n, &drawn, &whole, &mut NoPixels).unwrap();
                gpu.finish().unwrap();
                let planes = export.planes.iter().map(|&(offset, stride)| Plane {
                    fd: Arc::new(export.fd.try_clone().unwrap().into()),
                    offset,
                    stride,
                });
                Dmabuf {
                    serial: 1 + n as u64,
                    width: INSIDE.w,
                    height: INSIDE.h,
                    fourcc: XRGB,
                    modifier: export.modifier,
                    planes: planes.collect(),
                    early: None,
                }
            })
            .collect();
        Client {
            _gpu: gpu,
            buffers,
            shown: 0,
        }
    }
}

fn name() -> SurfaceKey {
    SurfaceKey {
        client: Handle::made(1),
        surface: Handle::made(1),
    }
}

impl Pixels for Client {
    fn row(&mut self, _: &Shown, _: (i32, i32), _: (i32, i32), _: &mut [u32]) {}

    fn image(&mut self, _: SurfaceKey) -> Option<Image> {
        let shown = &self.buffers[self.shown];
        Some(Image {
            width: shown.width,
            height: shown.height,
            opaque: true,
            import: Some(shown.serial),
        })
    }

    fn dmabuf(&self, _: SurfaceKey) -> Option<&Dmabuf> {
        Some(&self.buffers[self.shown])
    }
}

/// A window showing the client's buffer, moved to `left`.
fn window(left: i32, version: u64) -> Scene {
    let shown = Shown {
        key: name(),
        source: [0, 0, INSIDE.w * 256, INSIDE.h * 256],
        transform: Default::default(),
        version,
        recent: [Rect::default(); HISTORY],
    };
    let place = Rect::new(left, 40, INSIDE.w, INSIDE.h);
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: SIZE,
        elements: vec![
            Element::new(Content::Fill, Rect::new(0, 0, SIZE.w, SIZE.h), 0x20_2020),
            Element::new(Content::Surface(shown), place, 0),
        ],
    }
}

/// The CPU's picture of the window, with the buffer's content drawn as it is.
fn reference(left: i32, shade: u32) -> Vec<u32> {
    let mut scene = window(left, 1);
    scene.elements.truncate(1);
    for mut element in picture(shade).elements {
        let mut rect = element.rect;
        rect.loc.x += left;
        rect.loc.y += 40;
        element.clip = Some(Rect::new(left, 40, INSIDE.w, INSIDE.h));
        element.rect = rect;
        scene.elements.push(element);
    }
    let mut pixels = vec![0; (SIZE.w * SIZE.h) as usize];
    let mut areas = Vec::new();
    cpu::damage(None, &scene, &mut areas);
    Canvas {
        pixels: &mut pixels,
        size: SIZE,
    }
    .draw(&scene, &areas, &mut NoPixels);
    pixels
}

#[test]
fn an_imported_dmabuf_shows_what_its_owner_drew() {
    let _validated = Validated::ask();
    let (mut ours, mut client) = (renderer(), Client::new(2));
    let mut got = Vec::new();
    for (round, left) in [(0, 30), (1, 100), (0, 7)] {
        client.shown = round;
        ours.draw(&window(left, round as u64), &mut client).unwrap();
        ours.read_back(&mut got).unwrap();
        let wanted = reference(left, round as u32 * 0x40);
        let differ = (0..got.len())
            .filter(|&i| got[i] & 0x00ff_ffff != wanted[i])
            .count();
        assert_eq!(differ, 0, "round {round} at {left}");
    }
}

/// Has `gpu` import a buffer as the server does as it is made.
fn order(gpu: &Renderer, buffer: &mut Dmabuf) {
    let importer = gpu.importer();
    buffer.early = Some(Early {
        import: importer.order(buffer),
        counted: Default::default(),
    });
    importer.send();
    let import = &buffer.early.as_ref().unwrap().import;
    if let Some(made) = import.unfinished() {
        assert!(ready(made.as_fd(), Duration::from_secs(2)), "never made");
    }
}

/// Shown, let go while shown, and left over once their renderer is gone.
#[test]
fn dmabufs_imported_ahead_show_the_same_and_go_cleanly() {
    let _validated = Validated::ask();
    let (mut ours, mut client) = (renderer(), Client::new(2));
    client.buffers.iter_mut().for_each(|b| order(&ours, b));
    let mut got = Vec::new();
    let mut show = |ours: &mut Renderer, client: &mut Client, round: usize, n: u64| {
        client.shown = round;
        ours.draw(&window(30, n), client).unwrap();
        ours.read_back(&mut got).unwrap();
        let wanted = reference(30, round as u32 * 0x40);
        let same = got.iter().zip(&wanted).all(|(g, w)| g & 0x00ff_ffff == *w);
        assert!(same, "buffer {round}");
    };
    show(&mut ours, &mut client, 0, 0);
    show(&mut ours, &mut client, 1, 1);
    // The texture still shows it: only the next picture lets it go.
    client.buffers[1].early = None;
    show(&mut ours, &mut client, 0, 2);
    ours.importer().send();
    drop(ours);
    let mut next = renderer();
    show(&mut next, &mut client, 0, 0);
}

#[test]
fn frames_of_a_client_rotating_its_dmabufs_allocate_nothing() {
    let _validated = Validated::ask();
    let (mut ours, mut client) = (renderer(), Client::new(3));
    let scenes: Vec<Scene> = (0..60).map(|n| window(n % 5, n as u64)).collect();
    for (n, scene) in scenes.iter().enumerate().take(12) {
        client.shown = n % 3;
        ours.draw(scene, &mut client).unwrap();
    }
    ours.finish().unwrap();
    let counted = allocations(|| {
        for (n, scene) in scenes.iter().enumerate().skip(12) {
            client.shown = n % 3;
            ours.draw(scene, &mut client).unwrap();
            ours.finish().unwrap();
        }
    });
    assert_eq!(counted, 0);
}

/// Whether a dmabuf or fence descriptor reads as ready for what `events` ask.
fn ready(fd: BorrowedFd<'_>, wait: Duration) -> bool {
    let mut polled = PollSet::default();
    polled.watch(fd, false);
    polled.wait(Some(wait)).unwrap() == 1
}

/// What is handed to the host: the frame is not waited for, its fence goes
/// with the image's dmabuf, and the dmabuf reads as written once it signals.
#[test]
fn a_frames_fence_goes_with_the_shared_image() {
    let _validated = Validated::ask();
    let mut ours = renderer();
    let modifiers = ours.modifiers();
    let export = ours.share(INSIDE, &modifiers).expect("an exportable image");
    let whole = [Rect::new(0, 0, INSIDE.w, INSIDE.h)];
    ours.draw_image(0, &picture(0), &whole, &mut NoPixels)
        .unwrap();
    let taken = ours.take_fence();
    assert_eq!(taken.is_some(), ours.fences_frames());
    let Some(frame) = taken else {
        // A thread waits for it instead, and says when it is drawn.
        let done = ours.waiting_on().expect("a waiting thread");
        assert!(ready(done, Duration::from_secs(1)), "never drawn");
        assert!(!ours.busy().unwrap());
        assert!(ours.waiting_on().is_none());
        // And again for the next one, which finishing also takes.
        ours.draw_image(0, &picture(1), &whole, &mut NoPixels)
            .unwrap();
        assert!(ours.waiting_on().is_some());
        assert!(ours.finish().unwrap().is_some());
        assert!(ours.waiting_on().is_none());
        return;
    };
    fence::attach(export.fd.as_fd(), frame.as_fd(), Access::Write).expect("the dmabuf takes it");
    let limit = Duration::from_secs(1);
    assert!(ready(frame.as_fd(), limit), "the frame never finished");
    assert!(ready(export.fd.as_fd(), limit), "the dmabuf stays busy");
    // The fence status may lag the file by a moment.
    ours.finish().unwrap();
    assert!(!ours.busy().unwrap());
    // The next frame has a fence of its own.
    ours.draw_image(0, &picture(1), &whole, &mut NoPixels)
        .unwrap();
    assert!(ours.take_fence().is_some() || ours.finish().unwrap().is_some());
}

/// The kernel's timelines, shared between two openings of the render node as
/// between a client and us: a point is waited for without blocking, and a
/// release point signals once a buffer's fences have.
#[test]
fn timeline_points_follow_signals_and_a_buffers_fences() {
    let _validated = Validated::ask();
    let mut ours = renderer();
    let (node, _) = ours.client_formats().expect("dmabuf support");
    let client = syncobj::Device::open(node).expect("a node with timelines");
    let theirs = client.create().unwrap();
    let shared = theirs.share().unwrap();
    let device = syncobj::Device::open(node).unwrap();
    let timelines = Timelines::Kernel(device);
    let imported = timelines.import(&shared).unwrap();

    let limit = Duration::from_secs(1);
    let wait = imported.wait(1).unwrap().expect("nothing signalled yet");
    assert!(!ready(wait.as_fd(), Duration::ZERO));
    theirs.signal(1).unwrap();
    assert!(ready(wait.as_fd(), limit), "the signal never arrived");
    assert!(imported.wait(1).unwrap().is_none());

    let modifiers = ours.modifiers();
    let export = ours.share(INSIDE, &modifiers).expect("an exportable image");
    let whole = [Rect::new(0, 0, INSIDE.w, INSIDE.h)];
    ours.draw_image(0, &picture(0), &whole, &mut NoPixels)
        .unwrap();
    match ours.take_fence() {
        Some(frame) => fence::attach(export.fd.as_fd(), frame.as_fd(), Access::Read).unwrap(),
        None => drop(ours.finish().unwrap()),
    }
    imported.release(2, Some(export.fd.as_fd())).unwrap();
    let released = theirs.watch(2).unwrap();
    assert!(
        ready(released.as_fd(), limit),
        "the release point never signalled"
    );
    assert!(theirs.reached(2).unwrap());
    // Without a buffer's fences to follow it signals at once.
    imported.release(3, None).unwrap();
    assert!(theirs.reached(3).unwrap());
}
