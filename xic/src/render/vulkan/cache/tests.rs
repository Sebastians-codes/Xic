use layout::Size;

use super::*;
use crate::render::scene::Element;
use crate::server::Handle;

/// A surface's name; `n` tells surfaces apart.
pub(crate) fn key(n: u32) -> SurfaceKey {
    SurfaceKey {
        client: Handle::dangling(),
        surface: Handle::made(n),
    }
}

const IMAGE: Image = Image {
    width: 40,
    height: 20,
    opaque: true,
    import: None,
};

fn scene(shown: &[(u32, u64, Rect)]) -> Scene {
    let element = |&(n, version, damage): &(u32, u64, Rect)| {
        let mut recent = [Rect::default(); HISTORY];
        recent[0] = damage;
        let shown = Shown {
            key: key(n),
            source: [0, 0, 40 * 256, 20 * 256],
            transform: Default::default(),
            version,
            recent,
        };
        Element::new(Content::Surface(shown), Rect::new(0, 0, 20, 10), 0)
    };
    Scene {
        fullscreen: false,
        wallpaper: 0,
        size: Size { w: 100, h: 100 },
        elements: shown.iter().map(element).collect(),
    }
}

fn plan(cache: &mut Cache, scene: &Scene, image: Image) -> (Vec<Upload>, Vec<u32>) {
    let (mut uploads, mut dropped) = (Vec::new(), Vec::new());
    cache.plan(scene, 0, |_| Some(image), &mut uploads, &mut dropped);
    (uploads, dropped)
}

#[test]
fn a_new_surface_gets_a_texture_filled_whole() {
    let mut cache = Cache::default();
    let (uploads, dropped) = plan(&mut cache, &scene(&[(0, 1, Rect::default())]), IMAGE);
    assert!(dropped.is_empty() && uploads.len() == 1);
    assert!(uploads[0].create);
    assert_eq!(uploads[0].area, Rect::new(0, 0, 40, 20));
    assert_eq!(cache.texture(key(0)).map(|t| t.slot), Some(0));
}

#[test]
fn only_the_damage_is_copied_scaled_and_nothing_when_unchanged() {
    let mut cache = Cache::default();
    let same = scene(&[(0, 1, Rect::default())]);
    plan(&mut cache, &same, IMAGE);
    assert_eq!(plan(&mut cache, &same, IMAGE), (vec![], vec![]));
    let changed = scene(&[(0, 2, Rect::new(1, 2, 3, 4))]);
    let (uploads, _) = plan(&mut cache, &changed, IMAGE);
    assert_eq!(uploads.len(), 1);
    assert!(!uploads[0].create);
    assert_eq!(uploads[0].area, Rect::new(2, 4, 6, 8));
}

#[test]
fn too_far_behind_copies_everything() {
    let mut cache = Cache::default();
    plan(&mut cache, &scene(&[(0, 1, Rect::default())]), IMAGE);
    let later = scene(&[(0, 2 + HISTORY as u64, Rect::new(0, 0, 1, 1))]);
    let (uploads, _) = plan(&mut cache, &later, IMAGE);
    assert_eq!(uploads[0].area, Rect::new(0, 0, 40, 20));
}

fn limited(side: i32, texture: u64, total: u64) -> Cache {
    Cache::new(Limits {
        side,
        texture,
        total,
        ..Limits::default()
    })
}

/// With `bytes` and `places` for each client.
fn shared(bytes: u64, places: u32) -> Cache {
    Cache::new(Limits {
        client: Share { bytes, places },
        ..Limits::default()
    })
}

/// `shown`, each by the client its number says.
fn of_clients(shown: &[(u32, u32)]) -> Scene {
    let surfaces: Vec<_> = shown.iter().map(|s| (s.1, 1, Rect::default())).collect();
    let mut scene = scene(&surfaces);
    for (element, &(client, _)) in scene.elements.iter_mut().zip(shown) {
        if let Content::Surface(shown) = &mut element.content {
            shown.key.client = Handle::made(client);
        }
    }
    scene
}

/// Which of `shown` got a texture.
fn drawn(cache: &mut Cache, shown: &[(u32, u32)], image: Image) -> Vec<bool> {
    let scene = of_clients(shown);
    plan(cache, &scene, image);
    let textured = |element: &Element| match element.content {
        Content::Surface(shown) => cache.texture(shown.key).is_some(),
        _ => false,
    };
    scene.elements.iter().map(textured).collect()
}

#[test]
fn accepts_each_client_up_to_its_share_of_bytes_and_places() {
    // 3200 bytes a texture: two each.
    for mut cache in [shared(6400, 99), shared(u64::MAX, 2)] {
        let two_each = [(1, 0), (1, 1), (2, 2), (2, 3)];
        assert_eq!(drawn(&mut cache, &two_each, IMAGE), [true; 4]);
    }
}

#[test]
fn rejects_what_is_over_a_clients_share_and_leaves_the_next_client_its_own() {
    for mut cache in [shared(6399, 99), shared(u64::MAX, 1)] {
        let shown = [(1, 0), (1, 1), (2, 2)];
        assert_eq!(drawn(&mut cache, &shown, IMAGE), [true, false, true]);
    }
}

#[test]
fn imported_buffers_take_places_of_a_clients_share_but_no_bytes() {
    let imported = |n| Image {
        import: Some(n),
        ..IMAGE
    };
    let mut cache = shared(1, 2);
    let one = of_clients(&[(1, 0)]);
    for (buffer, made) in [(1, 1), (2, 1), (3, 0)] {
        assert_eq!(plan(&mut cache, &one, imported(buffer)).0.len(), made);
    }
}

#[test]
fn accepts_textures_up_to_the_limits() {
    let mut cache = limited(40, 3200, 6400);
    let two = scene(&[(0, 1, Rect::default()), (1, 1, Rect::default())]);
    assert_eq!(plan(&mut cache, &two, IMAGE).0.len(), 2);
}

#[test]
fn rejects_only_the_surface_over_a_limit() {
    for mut cache in [limited(39, 3200, 9999), limited(40, 3199, 9999)] {
        let (uploads, _) = plan(&mut cache, &scene(&[(0, 1, Rect::default())]), IMAGE);
        assert!(uploads.is_empty());
        assert_eq!(cache.texture(key(0)), None);
    }
    // Room for one of two.
    let mut cache = limited(40, 3200, 6399);
    let two = scene(&[(0, 1, Rect::default()), (1, 1, Rect::default())]);
    assert_eq!(plan(&mut cache, &two, IMAGE).0.len(), 1);
    assert!(cache.texture(key(0)).is_some() && cache.texture(key(1)).is_none());
}

#[test]
fn a_refused_texture_is_left_alone_until_its_size_changes() {
    let mut cache = Cache::default();
    plan(&mut cache, &scene(&[(0, 1, Rect::default())]), IMAGE);
    cache.refuse(0);
    assert_eq!(cache.texture(key(0)), None);
    let (uploads, _) = plan(&mut cache, &scene(&[(0, 2, Rect::default())]), IMAGE);
    assert!(uploads.is_empty());
    let smaller = Image { width: 20, ..IMAGE };
    let (uploads, _) = plan(&mut cache, &scene(&[(0, 3, Rect::default())]), smaller);
    assert!(uploads.len() == 1 && cache.texture(key(0)).is_some());
}

#[test]
fn an_upload_that_could_not_be_made_is_tried_again() {
    let mut cache = Cache::default();
    let first = scene(&[(0, 1, Rect::default())]);
    let (uploads, _) = plan(&mut cache, &first, IMAGE);
    // The new texture was never made: it is made next time.
    cache.retry(&uploads[0]);
    let (uploads, _) = plan(&mut cache, &first, IMAGE);
    assert!(uploads.len() == 1 && uploads[0].create);
    // A change that was not copied is copied whole next time.
    let (uploads, _) = plan(&mut cache, &scene(&[(0, 2, Rect::new(0, 0, 1, 1))]), IMAGE);
    cache.retry(&uploads[0]);
    let (uploads, _) = plan(&mut cache, &scene(&[(0, 2, Rect::default())]), IMAGE);
    assert_eq!(uploads[0].area, Rect::new(0, 0, 40, 20));
    assert!(!uploads[0].create && cache.texture(key(0)).is_some());
}

#[test]
fn imported_buffers_keep_their_textures_while_a_surface_rotates_them() {
    let mut cache = Cache::default();
    let buffer = |serial| Image {
        import: Some(serial),
        ..IMAGE
    };
    let shown = scene(&[(0, 1, Rect::default())]);
    let (uploads, _) = plan(&mut cache, &shown, buffer(1));
    let first = (uploads[0].slot, cache.texture(key(0)).map(|t| t.slot));
    assert_eq!(first, (0, Some(0)));
    let (uploads, dropped) = plan(&mut cache, &shown, buffer(2));
    assert!(uploads.len() == 1 && dropped.is_empty());
    assert_eq!(cache.texture(key(0)).map(|t| t.slot), Some(1));
    // Back to the first: nothing to do, and its content is the client's.
    let (uploads, dropped) = plan(&mut cache, &scene(&[(0, 5, Rect::default())]), buffer(1));
    assert!(uploads.is_empty() && dropped.is_empty());
    assert_eq!(cache.imported().collect::<Vec<_>>(), [0]);
    // One not shown for long is let go.
    let mut gone = Vec::new();
    for _ in 0..=KEPT_UNSEEN {
        gone.extend(plan(&mut cache, &shown, buffer(1)).1);
    }
    assert_eq!(gone, [1]);
}

#[test]
fn one_dmabuf_on_two_surfaces_is_one_texture_shown_on_both() {
    let mut cache = Cache::default();
    let imported = Image {
        import: Some(4),
        ..IMAGE
    };
    let two = scene(&[(0, 1, Rect::default()), (1, 1, Rect::default())]);
    let (uploads, _) = plan(&mut cache, &two, imported);
    assert_eq!(uploads.len(), 1);
    let slot = |n| cache.texture(key(n)).map(|t| t.slot);
    assert_eq!((slot(0), slot(1)), (Some(0), Some(0)));
    assert_eq!(cache.imported().count(), 1);
    // A surface no longer showing it has no texture.
    plan(&mut cache, &scene(&[(1, 1, Rect::default())]), imported);
    assert_eq!(cache.texture(key(0)), None);
}

#[test]
fn imports_are_not_counted_against_our_memory() {
    let mut cache = limited(40, 1, 1);
    let imported = Image {
        import: Some(9),
        ..IMAGE
    };
    let found = plan(&mut cache, &scene(&[(0, 1, Rect::default())]), imported);
    assert_eq!(found.0.len(), 1);
}

#[test]
fn a_new_size_and_a_surface_gone_give_their_textures_back() {
    let mut cache = Cache::default();
    let two = scene(&[(0, 1, Rect::default()), (1, 1, Rect::default())]);
    plan(&mut cache, &two, IMAGE);
    let bigger = Image { width: 80, ..IMAGE };
    let (uploads, dropped) = plan(&mut cache, &scene(&[(0, 2, Rect::default())]), bigger);
    assert_eq!(dropped, [0, 1]);
    assert!(uploads[0].create);
    assert_eq!(cache.texture(key(1)), None);
}

/// A frame of `scene` on monitor `on`: what was copied and let go.
fn plan_on(cache: &mut Cache, scene: &Scene, on: u32) -> (usize, usize) {
    let (mut uploads, mut dropped) = (Vec::new(), Vec::new());
    cache.plan(scene, on, |_| Some(IMAGE), &mut uploads, &mut dropped);
    (uploads.len(), dropped.len())
}

#[test]
fn a_monitor_keeps_its_textures_while_another_is_drawn() {
    let mut cache = Cache::default();
    let left = scene(&[(0, 1, Rect::default())]);
    let right = scene(&[(1, 1, Rect::default())]);
    assert_eq!(plan_on(&mut cache, &left, 0), (1, 0));
    assert_eq!(plan_on(&mut cache, &right, 1), (1, 0));
    // Nothing is copied again: a client may have its buffer back by now.
    assert_eq!(plan_on(&mut cache, &left, 0), (0, 0));
    assert_eq!(plan_on(&mut cache, &right, 1), (0, 0));
}

#[test]
fn a_texture_goes_once_no_monitor_shows_it() {
    let mut cache = Cache::default();
    let both = scene(&[(0, 1, Rect::default())]);
    plan_on(&mut cache, &both, 0);
    plan_on(&mut cache, &both, 1);
    assert_eq!(plan_on(&mut cache, &scene(&[]), 0), (0, 0));
    assert_eq!(plan_on(&mut cache, &scene(&[]), 1), (0, 1));
    // A monitor unplugged shows nothing either.
    plan_on(&mut cache, &both, 1);
    cache.leave(1);
    assert_eq!(plan_on(&mut cache, &scene(&[]), 0), (0, 1));
}

#[test]
fn accepts_the_proxys_larger_share_and_rejects_what_is_over_it() {
    let mut cache = shared(3200, 1);
    cache.limits.proxy = Share {
        bytes: 6400,
        places: 2,
    };
    cache.proxy = Some(Handle::made(1));
    let shown = [(1, 0), (1, 1), (1, 2), (2, 3), (2, 4)];
    assert_eq!(
        drawn(&mut cache, &shown, IMAGE),
        [true, true, false, true, false]
    );
}

#[test]
fn the_default_shares_leave_another_client_room_beside_the_proxy() {
    let limits = Limits::default();
    assert!(limits.proxy.bytes + limits.texture <= limits.total);
    assert!(limits.client.bytes < limits.proxy.bytes);
    assert!(limits.client.places < limits.proxy.places);
    assert!(limits.proxy.places < OWN);
}
