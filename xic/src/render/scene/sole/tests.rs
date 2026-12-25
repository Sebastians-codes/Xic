use super::*;
use crate::handles::Handle;
use crate::render::scene::{Backdrop, Shown};
use crate::surface::{HISTORY, Transform};

const SIZE: Size = Size { w: 2560, h: 1600 };
const WHOLE: Rect = Rect::new(0, 0, 2560, 1600);

fn key() -> SurfaceKey {
    SurfaceKey {
        client: Handle::dangling(),
        surface: Handle::dangling(),
    }
}

fn surface(rect: Rect) -> Element {
    let shown = Shown {
        key: key(),
        source: [0, 0, SIZE.w * 256, SIZE.h * 256],
        transform: Transform::default(),
        version: 1,
        recent: [Rect::new(0, 0, 0, 0); HISTORY],
    };
    Element::new(Content::Surface(shown), rect, 0)
}

fn fill(rect: Rect, colour: u32) -> Element {
    Element::new(Content::Fill, rect, colour)
}

/// What a fullscreen window's monitor shows.
fn fullscreen() -> Scene {
    Scene {
        wallpaper: 0,
        size: SIZE,
        fullscreen: true,
        elements: vec![
            fill(WHOLE, config::BACKGROUND),
            fill(WHOLE, config::WINDOW_BACKGROUND),
            surface(WHOLE),
        ],
    }
}

fn buffer(opaque: bool) -> Image {
    Image {
        width: SIZE.w,
        height: SIZE.h,
        opaque,
        import: Some(7),
    }
}

fn found(scene: &Scene, image: Image) -> bool {
    sole(scene, |_| Some(image)) == Some(key())
}

/// The surface of a fullscreen scene, to change it.
fn changed(change: impl FnOnce(&mut Element)) -> Scene {
    let mut scene = fullscreen();
    change(&mut scene.elements[2]);
    scene
}

fn reshown(change: impl FnOnce(&mut Shown)) -> Scene {
    changed(|e| {
        if let Content::Surface(shown) = &mut e.content {
            change(shown);
        }
    })
}

#[test]
fn accepts_a_buffer_that_is_the_whole_picture() {
    assert!(found(&fullscreen(), buffer(true)));
    // With alpha, over the black behind a fullscreen window.
    assert!(found(&fullscreen(), buffer(false)));
    // What lies off the monitor does not count, wherever it is in the order.
    let mut scene = fullscreen();
    let beside = Rect::new(SIZE.w, 0, 800, SIZE.h);
    scene.elements.push(surface(beside));
    assert!(found(&scene, buffer(true)));
    // At a scale such as 1.5 the logical monitor reaches a little further.
    let over = changed(|e| e.rect = Rect::new(0, 0, SIZE.w + 1, SIZE.h + 2));
    assert!(found(&over, buffer(true)));
    // Blur asked for behind it is hidden, being of black.
    let mut blurred = fullscreen();
    let backdrop = Backdrop {
        key: key(),
        area: WHOLE,
        blur: Default::default(),
    };
    let behind = Element::new(Content::Backdrop(backdrop), WHOLE, 0);
    blurred.elements.insert(2, behind);
    assert!(found(&blurred, buffer(false)));
}

#[test]
fn rejects_anything_drawn_over_it() {
    let mut scene = fullscreen();
    // The pointer, a notification, the overlay's outline: all alike.
    scene
        .elements
        .push(fill(Rect::new(100, 100, 24, 24), 0xff_ffff));
    assert!(!found(&scene, buffer(true)));
}

#[test]
fn rejects_a_surface_changed_in_any_way_on_its_way_to_the_screen() {
    let cases = [
        changed(|e| e.opacity = 0.9),
        changed(|e| e.scale = 0.9),
        changed(|e| e.corner_radius = 8),
        changed(|e| e.clip = Some(Rect::new(0, 0, SIZE.w, SIZE.h - 1))),
        changed(|e| e.rect = Rect::new(1, 0, SIZE.w, SIZE.h)),
        changed(|e| e.rect = Rect::new(0, 0, SIZE.w - 1, SIZE.h)),
        changed(|e| e.rect = Rect::new(0, 0, SIZE.w + 4, SIZE.h)),
        reshown(|s| s.source = [0, 0, SIZE.w * 128, SIZE.h * 256]),
        reshown(|s| s.transform = Transform::from_wire(2)),
    ];
    for (at, scene) in cases.iter().enumerate() {
        assert!(!found(scene, buffer(true)), "case {at}");
    }
}

#[test]
fn rejects_a_buffer_of_another_size_or_not_a_dmabuf() {
    let small = Image {
        width: 1920,
        ..buffer(true)
    };
    let shared_memory = Image {
        import: None,
        ..buffer(true)
    };
    assert!(!found(&fullscreen(), small));
    assert!(!found(&fullscreen(), shared_memory));
    assert_eq!(sole(&fullscreen(), |_| None), None);
}

#[test]
fn rejects_a_buffer_with_alpha_over_anything_but_black() {
    let mut scene = fullscreen();
    scene.elements.remove(1);
    assert!(!found(&scene, buffer(false)));
    assert!(
        found(&scene, buffer(true)),
        "opaque, it hides what is under"
    );
    let mut over = fullscreen();
    over.elements.insert(2, surface(WHOLE));
    assert!(!found(&over, buffer(false)));
}

#[test]
fn rejects_a_picture_with_no_surface() {
    let mut scene = fullscreen();
    scene.elements.pop();
    assert_eq!(sole(&scene, |_| Some(buffer(true))), None);
    assert_eq!(sole(&Scene::default(), |_| Some(buffer(true))), None);
}

#[test]
fn says_why_a_picture_is_composed() {
    let why = |scene: &Scene, image: Option<Image>| why_not(scene, |_| image).err();
    let mut partial = fullscreen();
    if let Some(top) = partial.elements.last_mut() {
        top.rect = Rect::new(0, 0, 1441, 1441);
    }
    let small = Image {
        width: 1920,
        height: 1080,
        ..buffer(true)
    };
    let mut ours = fullscreen();
    ours.elements.push(fill(WHOLE, 0));
    let mut see_through = fullscreen();
    see_through.elements.remove(1);
    assert_eq!(why(&fullscreen(), Some(buffer(true))), None);
    assert_eq!(
        why(&partial, Some(buffer(true))),
        Some(Refused::Partial(1441, 1441))
    );
    assert_eq!(
        why(&fullscreen(), Some(small)),
        Some(Refused::Sized(1920, 1080))
    );
    assert_eq!(why(&fullscreen(), None), Some(Refused::NotDmabuf));
    assert_eq!(why(&ours, Some(buffer(true))), Some(Refused::Ours));
    assert_eq!(
        why(&see_through, Some(buffer(false))),
        Some(Refused::SeeThrough)
    );
    assert_eq!(
        why(&Scene::default(), Some(buffer(true))),
        Some(Refused::Empty)
    );
}

/// A notification over the window: a small surface, blurred behind.
fn notified() -> Scene {
    let mut scene = fullscreen();
    let place = Rect::new(2040, 20, 500, 144);
    let backdrop = Backdrop {
        key: key(),
        area: place,
        blur: Default::default(),
    };
    let behind = Element::new(Content::Backdrop(backdrop), place, 0);
    scene.elements.extend([behind, surface(place)]);
    scene
}

#[test]
fn accepts_clients_surfaces_over_the_whole_picture_as_shown_apart() {
    let image = |_| Some(buffer(true));
    assert_eq!(sole(&notified(), image), None);
    assert_eq!(beneath(&notified(), image), Some((3, key())));
}

#[test]
fn rejects_showing_apart_what_is_not_only_surfaces_over_a_whole_picture() {
    let image = |_| Some(buffer(true));
    assert_eq!(beneath(&fullscreen(), image), None, "nothing over it");
    let mut ours = notified();
    ours.elements.push(fill(Rect::new(5, 5, 9, 9), 0xff_ffff));
    assert_eq!(beneath(&ours, image), None, "xic drew some of it");
    let mut windowed = notified();
    windowed.fullscreen = false;
    assert_eq!(beneath(&windowed, image), None);
    let small = |_| {
        Some(Image {
            width: 1920,
            ..buffer(true)
        })
    };
    assert_eq!(beneath(&notified(), small), None, "stretched");
    assert_eq!(beneath(&notified(), |_| None), None);
    let mut faded = notified();
    faded.elements[2].opacity = 0.5;
    assert_eq!(beneath(&faded, image), None);
}
