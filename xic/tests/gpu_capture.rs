//! Pictures drawn for programs that capture the screen, on this machine's GPU
//! (`cargo test --features hw`): read back, and into a program's dmabuf.
#![cfg(feature = "hw")]

mod validated;

use std::sync::Arc;
use std::time::Duration;

use layout::{Rect, Size};
use validated::Validated;
use xic::backend::gpu_choice;
use xic::backend::poll::PollSet;
use xic::render::capture::{Picture, Progress};
use xic::render::cpu::{self, Canvas, Image, NoPixels, Pixels};
use xic::render::scene::{Content, Element, Scene, Shown, SurfaceKey};
use xic::render::vulkan::Renderer;
use xic::server::Handle;
use xic::surface::HISTORY;
use xic::surface::dmabuf::{Dmabuf, Early, Plane, XBGR, XRGB};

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
            .filter(|f| f.drawable && f.planes == 1)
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

fn duplicate(dmabuf: &Dmabuf, serial: u64) -> Dmabuf {
    let planes = dmabuf.planes.iter().map(|p| Plane {
        fd: Arc::new(p.fd.try_clone().unwrap().into()),
        offset: p.offset,
        stride: p.stride,
    });
    Dmabuf {
        serial,
        width: dmabuf.width,
        height: dmabuf.height,
        fourcc: dmabuf.fourcc,
        modifier: dmabuf.modifier,
        planes: planes.collect(),
        early: None,
    }
}

/// Draws a capture as the loop does, but waits for it.
fn take(
    gpu: &mut Renderer,
    scene: &Scene,
    into: Option<&Dmabuf>,
    pixels: &mut impl Pixels,
) -> Vec<u32> {
    gpu.capture_start(scene, into, pixels).unwrap();
    gpu.finish().unwrap();
    match gpu.captured() {
        Progress::Done(words) => words.map_or_else(Vec::new, <[u32]>::to_vec),
        other => panic!("{other:?}"),
    }
}

fn read(gpu: &mut Renderer, scene: &Scene, pixels: &mut impl Pixels) -> Vec<u32> {
    take(gpu, scene, None, pixels)
}

fn differing(got: &[u32], wanted: &[u32]) -> usize {
    assert_eq!(got.len(), wanted.len());
    let pairs = got.iter().zip(wanted);
    pairs.filter(|&(&g, &w)| g & 0x00ff_ffff != w).count()
}

/// A program captures into what xic offers it as drawable: block-linear on
/// this machine's GPU, which draws into no linear buffer.
#[test]
fn what_is_offered_to_draw_into_is_what_the_gpu_draws_in() {
    let gpu = renderer();
    let (_, formats) = gpu.client_formats().expect("dmabuf support");
    let drawable = gpu.modifiers();
    let offered = formats.iter().filter(|f| f.drawable);
    assert!(offered.clone().count() > 0, "{formats:?}");
    for format in offered {
        assert_eq!(format.fourcc, XRGB);
        assert!(drawable.contains(&format.modifier), "{format:?}");
    }
}

#[test]
fn a_capture_read_back_shows_the_scene_and_leaves_the_frames_alone() {
    let _validated = Validated::ask();
    let (mut ours, mut client) = (renderer(), Client::new(1));
    ours.draw(&window(30, 0), &mut client).unwrap();
    let captured = read(&mut ours, &window(100, 0), &mut client);
    assert_eq!(differing(&captured, &reference(100, 0)), 0, "the capture");
    let mut frame = Vec::new();
    ours.read_back(&mut frame).unwrap();
    assert_eq!(differing(&frame, &reference(30, 0)), 0, "the frame");
    // And again, from the image kept.
    let captured = read(&mut ours, &window(7, 0), &mut client);
    assert_eq!(differing(&captured, &reference(7, 0)), 0, "again");
}

#[test]
fn a_capture_into_a_dmabuf_is_all_there_when_the_call_returns() {
    let _validated = Validated::ask();
    let (mut ours, mut target) = (renderer(), Client::new(2));
    // Drawn into twice, so that the kept image is drawn into again.
    for (round, shade) in [(0, 0x80), (1, 0x30), (0, 0x50)] {
        let into = duplicate(&target.buffers[round], 10 + round as u64);
        let scene = picture(shade);
        take(&mut ours, &scene, Some(&into), &mut NoPixels);
        target.shown = round;
        let shown = read(&mut renderer(), &window(30, 0), &mut target);
        assert_eq!(differing(&shown, &reference(30, shade)), 0, "round {round}");
    }
}

/// The client's buffer over all of the picture, imported as it was made.
fn filling(ours: &Renderer, client: &mut Client) -> Scene {
    let importer = ours.importer();
    for buffer in &mut client.buffers {
        let import = importer.order(buffer);
        importer.send();
        if let Some(made) = import.unfinished() {
            let mut polled = PollSet::default();
            polled.watch(std::os::fd::AsFd::as_fd(&made), false);
            assert_eq!(polled.wait(Some(Duration::from_secs(2))).unwrap(), 1);
        }
        buffer.early = Some(Early {
            import,
            counted: Default::default(),
        });
    }
    let mut scene = window(0, 0);
    scene.elements.remove(0);
    scene.elements[0].rect = Rect::new(0, 0, INSIDE.w, INSIDE.h);
    scene.size = INSIDE;
    scene
}

/// Where the GPU has an engine that only copies.
fn copies() -> bool {
    let wanted = gpu_choice::from_environment().expect("asking which GPU");
    let all = xic::render::vulkan::gpus().unwrap();
    let ours = wanted.map_or(0, |node| {
        let is = |g: &xic::render::vulkan::select::Gpu| [g.primary, g.render].contains(&Some(node));
        all.iter().position(is).unwrap()
    });
    all[ours].copies.is_some()
}

/// As a fullscreen game's is: nothing is drawn for it.
#[test]
fn accepts_a_buffer_that_is_the_whole_picture_to_be_copied_as_it_is() {
    let _validated = Validated::ask();
    let (mut ours, mut client, mut target) = (renderer(), Client::new(3), Client::new(2));
    let scene = filling(&ours, &mut client);
    // Each into one that holds another picture, and once more into the first.
    for (round, from) in [(0, 2), (1, 1), (0, 1)] {
        client.shown = from;
        let into = duplicate(&target.buffers[round], 10 + round as u64);
        take(&mut ours, &scene, Some(&into), &mut client);
        target.shown = round;
        let shown = read(&mut renderer(), &window(30, 0), &mut target);
        let wanted = reference(30, from as u32 * 0x40);
        assert_eq!(differing(&shown, &wanted), 0, "round {round}");
    }
    assert_eq!(ours.moved(), if copies() { 3 } else { 0 });
}

/// Something over it, or a buffer that holds its colours another way round.
#[test]
fn rejects_copying_what_is_not_the_picture_as_it_is() {
    let _validated = Validated::ask();
    let (mut ours, mut client, mut target) = (renderer(), Client::new(2), Client::new(1));
    client.buffers[1].fourcc = XBGR;
    let mut scene = filling(&ours, &mut client);
    let into = duplicate(&target.buffers[0], 10);
    let over = Rect::new(0, 0, 9, 9);
    let pointer = Element::new(Content::Fill, over, 0xff_ffff);
    scene.elements.push(pointer);
    take(&mut ours, &scene, Some(&into), &mut client);
    scene.elements.pop();
    let scene_of = |target: &mut Client| read(&mut renderer(), &window(0, 0), target);
    let got = scene_of(&mut target);
    let first = (40 * SIZE.w) as usize;
    assert_eq!(got[first] & 0xff_ffff, 0xff_ffff, "what lies over it");
    client.shown = 1;
    take(&mut ours, &scene, Some(&into), &mut client);
    let got = scene_of(&mut target);
    assert_eq!(got[first] & 0xff_ffff, 0x70_2010, "red for blue");
    assert_eq!(ours.moved(), 0);
}

/// The client lets go of its buffer while that is copied.
#[test]
fn a_buffer_let_go_while_it_is_copied_goes_once_that_is_done() {
    let _validated = Validated::ask();
    let (mut ours, mut client, mut target) = (renderer(), Client::new(1), Client::new(1));
    let scene = filling(&ours, &mut client);
    let into = duplicate(&target.buffers[0], 10);
    ours.capture_start(&scene, Some(&into), &mut client)
        .unwrap();
    client.buffers[0].early = None;
    ours.importer().send();
    ours.finish().unwrap();
    ours.importer().send();
    let shown = read(&mut renderer(), &window(30, 0), &mut target);
    assert_eq!(differing(&shown, &reference(30, 0)), 0);
}

#[test]
fn a_dmabuf_of_another_size_is_not_drawn_into() {
    let _validated = Validated::ask();
    let (mut ours, target) = (renderer(), Client::new(1));
    let scene = window(0, 0);
    let into = Some(&target.buffers[0]);
    assert!(ours.capture_start(&scene, into, &mut NoPixels).is_err());
}

/// The call that starts a capture comes back with the GPU still at it, and
/// something to watch for its end.
#[test]
fn starting_a_capture_waits_for_nothing_and_its_end_is_watched() {
    let _validated = Validated::ask();
    let (mut ours, mut client) = (renderer(), Client::new(1));
    ours.capture_start(&window(30, 0), None, &mut client)
        .unwrap();
    if ours.capturing() {
        let watched = ours.capture_wait().expect("something to watch");
        let mut polled = PollSet::default();
        polled.watch(watched, false);
        assert_eq!(polled.wait(Some(Duration::from_secs(2))).unwrap(), 1);
        // The one thing that asks the GPU.
        assert!(!ours.busy().unwrap());
    }
    let Progress::Done(Some(words)) = ours.captured() else {
        panic!("not done");
    };
    assert_eq!(differing(words, &reference(30, 0)), 0);
    assert!(matches!(ours.captured(), Progress::Lost), "told once");
}

/// A picture kept is shown as a surface, all of it or a part at another
/// place, with nothing read back or copied into a texture between.
#[test]
fn a_kept_picture_is_shown_and_cut_until_it_is_let_go() {
    let _validated = Validated::ask();
    let (mut ours, mut client) = (renderer(), Client::new(1));
    let key = SurfaceKey {
        client: Handle::made(9),
        surface: Handle::made(4),
    };
    let kept = Picture::Kept { key, opaque: true };
    ours.picture_start(&window(100, 0), &kept, &mut client)
        .unwrap();
    ours.finish().unwrap();
    assert!(matches!(ours.captured(), Progress::Done(None)));
    assert!(ours.keeps(key));
    let mut shown = window(0, 0);
    let Content::Surface(of) = &mut shown.elements[1].content else {
        unreachable!();
    };
    (of.key, of.source) = (key, [0, 0, SIZE.w * 256, SIZE.h * 256]);
    shown.elements[1].rect = Rect::new(0, 0, SIZE.w, SIZE.h);
    let wanted = reference(100, 0);
    let got = read(&mut ours, &shown, &mut NoPixels);
    assert_eq!(differing(&got, &wanted), 0, "all of it");
    // A part, as what is picked is read.
    let part = Rect::new(90, 30, 200, 150);
    shown.size = part.size;
    shown.elements.remove(0);
    shown.elements[0].rect.loc = layout::Point { x: -90, y: -30 };
    let got = read(&mut ours, &shown, &mut NoPixels);
    let rows = (part.loc.y..part.bottom()).map(|y| (y * SIZE.w + part.loc.x) as usize);
    let cut: Vec<u32> = rows
        .flat_map(|at| wanted[at..at + part.size.w as usize].to_vec())
        .collect();
    assert_eq!(differing(&got, &cut), 0, "a part of it");
    // Let go while a frame shows it: gone once that is done.
    ours.draw(&shown, &mut NoPixels).unwrap();
    ours.forget_kept();
    ours.finish().unwrap();
    assert!(!ours.keeps(key));
}

/// A window alone, its corners rounded, is clear outside them: as captured,
/// and as cut from a picture that was kept.
#[test]
fn what_a_rounded_window_leaves_free_is_clear() {
    let _validated = Validated::ask();
    let (mut ours, mut client) = (renderer(), Client::new(1));
    let whole = Rect::new(0, 0, INSIDE.w, INSIDE.h);
    let mut alone = window(0, 0);
    alone.size = INSIDE;
    alone.elements.remove(0);
    (alone.elements[0].rect, alone.elements[0].corner_radius) = (whole, 20);
    let alphas = |words: &[u32]| {
        let middle = words.len() / 2 + INSIDE.w as usize / 2;
        [words[0], words[middle], words[words.len() - 1]].map(|w| w >> 24)
    };
    let got = read(&mut ours, &alone, &mut client);
    assert_eq!(alphas(&got), [0, 255, 0], "captured");
    let key = SurfaceKey {
        client: Handle::made(9),
        surface: Handle::made(5),
    };
    let kept = Picture::Kept { key, opaque: false };
    ours.picture_start(&alone, &kept, &mut client).unwrap();
    ours.finish().unwrap();
    let Content::Surface(of) = &mut alone.elements[0].content else {
        unreachable!();
    };
    of.key = key;
    alone.elements[0].corner_radius = 0;
    let cut = read(&mut ours, &alone, &mut NoPixels);
    assert!(cut == got, "cut from the one kept");
}

/// While a window is marked, its own picture lies over the monitor's.
#[test]
fn two_kept_pictures_are_shown_at_once() {
    let _validated = Validated::ask();
    let (mut ours, mut client) = (renderer(), Client::new(1));
    let key = |n| SurfaceKey {
        client: Handle::made(9),
        surface: Handle::made(n),
    };
    let mut both = window(0, 0);
    both.elements.remove(0);
    let shown = both.elements[0];
    for (n, left) in [(6, 100), (7, 0)] {
        let kept = Picture::Kept {
            key: key(n),
            opaque: true,
        };
        ours.picture_start(&window(left, 0), &kept, &mut client)
            .unwrap();
        ours.finish().unwrap();
    }
    let whole = Rect::new(0, 0, SIZE.w, SIZE.h);
    both.elements = [6, 7]
        .map(|n| {
            let mut element = shown;
            let Content::Surface(of) = &mut element.content else {
                unreachable!();
            };
            (of.key, of.source) = (key(n), [0, 0, SIZE.w * 256, SIZE.h * 256]);
            element.rect = whole;
            element
        })
        .into();
    // The upper one over the left half only.
    let half = SIZE.w / 2;
    both.elements[1].clip = Some(Rect::new(0, 0, half, SIZE.h));
    let got = read(&mut ours, &both, &mut NoPixels);
    let (under, over) = (reference(100, 0), reference(0, 0));
    let wanted: Vec<u32> = (0..got.len())
        .map(|at| match (at as i32 % SIZE.w) < half {
            true => over[at],
            false => under[at],
        })
        .collect();
    assert_eq!(differing(&got, &wanted), 0);
}
