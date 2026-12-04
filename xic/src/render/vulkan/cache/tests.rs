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
};

fn scene(shown: &[(u32, u64, Rect)]) -> Scene {
    let element = |&(n, version, damage): &(u32, u64, Rect)| {
        let mut recent = [Rect::default(); HISTORY];
        recent[0] = damage;
        let shown = Shown {
            key: key(n),
            scale: 2,
            version,
            recent,
        };
        Element::new(Content::Surface(shown), Rect::new(0, 0, 20, 10), 0)
    };
    Scene {
        size: Size { w: 100, h: 100 },
        elements: shown.iter().map(element).collect(),
    }
}

fn plan(cache: &mut Cache, scene: &Scene, image: Image) -> (Vec<Upload>, Vec<u32>) {
    let (mut uploads, mut dropped) = (Vec::new(), Vec::new());
    cache.plan(scene, |_| Some(image), &mut uploads, &mut dropped);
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
