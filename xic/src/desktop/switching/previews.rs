//! Windows drawn small on the shell's own surfaces, where it asked for them:
//! the previews beside its dock. They lie right over the surface wherever that
//! is drawn, so the places can never disagree with what the shell drew around
//! them. Nothing is here, or done, while there are none.

use layout::{Rect, Size, WindowId};

use super::shown::Kept;
use crate::desktop::Desktop;
use crate::render::scene::{Content, Element, SurfaceKey};
use crate::server::{Picture, WindowRef};

#[derive(Debug, Clone, Copy)]
struct Preview {
    on: SurfaceKey,
    window: WindowId,
    /// From the surface's corner.
    at: Rect,
}

#[derive(Debug, Default)]
pub(in crate::desktop) struct Previews {
    /// Those of one surface after another.
    shown: Vec<Preview>,
    kept: Kept,
}

impl Previews {
    pub fn windows(&self) -> impl Iterator<Item = WindowId> {
        self.shown.iter().map(|p| p.window)
    }
}

/// Where in `place` a window of size `of` is to fit: all of it, but one that is
/// smaller is not made larger, and goes in the middle.
fn room(place: Rect, of: Size) -> Rect {
    let (spare_w, spare_h) = (place.size.w - of.w, place.size.h - of.h);
    if spare_w < 0 || spare_h < 0 {
        return place;
    }
    let (x, y) = (place.loc.x + spare_w / 2, place.loc.y + spare_h / 2);
    Rect::new(x, y, of.w, of.h)
}

impl Desktop {
    /// The shell's surfaces show these now, by the windows' numbers.
    pub(crate) fn show_previews<'a>(
        &mut self,
        pictures: impl Iterator<Item = (SurfaceKey, &'a [Picture])>,
    ) {
        let mut shown = std::mem::take(&mut self.shown.previews.shown);
        shown.clear();
        for (on, pictures) in pictures {
            shown.extend(pictures.iter().filter_map(|picture| {
                let window = self.numbered(picture.window)?;
                let at = picture.at;
                Some(Preview { on, window, at })
            }));
        }
        self.shown.previews.shown = shown;
        self.peek_at_cards();
        self.dirty = true;
    }

    /// Notes whether a window shown so is one `hidden` from shares. The shell
    /// has drawn its surfaces with them `changes` times.
    pub(crate) fn note_hidden_previews(
        &mut self,
        changes: u64,
        hidden: impl Fn(WindowRef) -> bool,
    ) {
        let clients = &self.clients;
        let hidden = |w: WindowId| clients.of(w).is_some_and(&hidden);
        let any = self.shown.previews.windows().any(hidden);
        self.shown.previews.kept.note(any, changes);
    }

    /// See [`Kept::outdated`].
    pub(crate) fn previews_outdated(&mut self, changes: u64) -> bool {
        self.shown.previews.kept.outdated(changes)
    }

    /// Whether the surfaces with windows on them are to be kept from shares:
    /// they may have the title of a hidden one.
    pub(crate) fn previews_kept(&self) -> bool {
        self.shown.previews.kept.any()
    }

    /// Adds the windows shown on the surfaces among `out`, over each.
    pub(in crate::desktop) fn draw_previews(
        &self,
        out: &mut Vec<Element>,
        contents: &mut impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
    ) {
        let shown = &self.shown.previews.shown;
        for pictures in shown.chunk_by(|a, b| a.on == b.on) {
            let on = pictures[0].on;
            let is = |e: &Element| matches!(e.content, Content::Surface(s) if s.key == on);
            let Some(at) = out.iter().position(is) else {
                continue;
            };
            let (corner, strength) = (out[at].rect.loc, out[at].opacity);
            let from = out.len();
            for picture in pictures {
                let mut place = picture.at;
                place.loc.x = place.loc.x.saturating_add(corner.x);
                place.loc.y = place.loc.y.saturating_add(corner.y);
                self.draw_preview(picture.window, place, out, contents);
            }
            for element in &mut out[from..] {
                element.opacity *= strength;
            }
            let added = out.len() - from;
            out[at + 1..].rotate_right(added);
        }
    }

    fn draw_preview(
        &self,
        window: WindowId,
        place: Rect,
        out: &mut Vec<Element>,
        contents: &mut impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
    ) {
        let placed = self.layout.placement(window).map(|p| p.rect.size);
        let size = placed.or_else(|| self.layout.minimized_size(window));
        if let Some(size) = size {
            self.draw_small(window, size, room(place, size), out, contents);
        }
    }
}

#[cfg(test)]
mod tests {
    use layout::Action;

    use super::*;
    use crate::desktop::Options;
    use crate::render::scene::Shown;
    use crate::server::ClientId;
    use crate::surface::SurfaceId;

    /// The surfaces numbered so, one after another and each alike.
    fn surfaces(numbers: &[u32]) -> Vec<Element> {
        let shown = |&n: &u32| Shown {
            key: key(n),
            source: Default::default(),
            transform: Default::default(),
            version: 1,
            recent: Default::default(),
        };
        let place = Rect::new(100, 200, 400, 300);
        let one = |n| Element {
            opacity: 0.5,
            ..Element::new(Content::Surface(shown(n)), place, 0)
        };
        numbers.iter().map(one).collect()
    }

    fn key(n: u32) -> SurfaceKey {
        SurfaceKey {
            client: ClientId::made(1),
            surface: SurfaceId::made(n),
        }
    }

    fn desktop() -> Desktop {
        let mut desktop = Desktop::new(Options {
            demo: 2,
            alt_is_mod: false,
        });
        let size = Size { w: 1600, h: 900 };
        desktop.handle(crate::backend::Event::Resized(size), Default::default());
        desktop
    }

    fn show(desktop: &mut Desktop, on: u32, window: u32) {
        let at = Rect::new(10, 20, 100, 60);
        let pictures = [Picture { window, at }];
        desktop.show_previews([(key(on), &pictures[..])].into_iter());
    }

    fn drawn(desktop: &Desktop, mut on: Vec<Element>) -> Vec<Element> {
        desktop.draw_previews(&mut on, &mut |_, _, _, _| {});
        on
    }

    #[test]
    fn a_window_lies_right_over_its_surface_and_as_faint_also_a_minimized_one() {
        let mut desktop = desktop();
        let window = desktop.layout.focus().unwrap();
        for minimized in [false, true] {
            if minimized {
                desktop.apply(Action::Minimize(window));
            }
            let number = desktop.number_of(window);
            show(&mut desktop, 7, number);
            let out = drawn(&desktop, surfaces(&[6, 7, 8]));
            assert_eq!(out.len(), 5, "its colour and its number");
            assert!(matches!(out[4].content, Content::Surface(s) if s.key == key(8)));
            let place = Rect::new(110, 220, 100, 60);
            for e in &out[2..4] {
                assert_eq!(e.opacity, 0.5);
                assert!(e.clip.is_some_and(|c| inside(c, place)), "{e:?}");
            }
        }
    }

    fn inside(r: Rect, of: Rect) -> bool {
        crate::render::scene::intersection(r, of) == r && r.size.w > 0
    }

    #[test]
    fn nothing_is_drawn_without_its_surface_or_its_window() {
        let mut desktop = desktop();
        show(&mut desktop, 7, 1);
        assert_eq!(drawn(&desktop, surfaces(&[6, 8])).len(), 2);
        show(&mut desktop, 7, 99);
        assert_eq!(drawn(&desktop, surfaces(&[7])).len(), 1);
    }

    #[test]
    fn accepts_all_of_its_place_for_a_window_larger_than_that_either_way() {
        let place = Rect::new(10, 20, 100, 60);
        for (w, h) in [(1000, 800), (101, 10), (10, 61)] {
            assert_eq!(room(place, Size { w, h }), place);
        }
    }

    #[test]
    fn rejects_making_a_small_window_larger() {
        let place = Rect::new(10, 20, 100, 60);
        let small = room(place, Size { w: 40, h: 20 });
        assert_eq!(small, Rect::new(40, 40, 40, 20));
    }
}
