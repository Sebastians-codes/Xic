//! What of the screen changed from one scene to the next.

use layout::Rect;

use super::{MOST_RECTS, sides};
use crate::render::round;
use crate::render::scene::{Content, Element, intersection};
use crate::surface::HISTORY;

/// The same between two runs of elements of one monitor, `whole`.
pub fn damage_between(old: &[Element], new: &[Element], whole: Rect, out: &mut Vec<Rect>) {
    out.clear();
    // Elements are compared place by place: a changed, added or removed one
    // damages what it covered and covers. Rings and shadows come and go
    // among the others without moving them along, and damage only the frame
    // they draw on.
    let (mut at_old, mut at_new) = (0, 0);
    loop {
        let (before, after) = (old.get(at_old), new.get(at_new));
        match (before, after) {
            (None, None) => return,
            _ if before == after => {}
            (Some(a), Some(b)) if frames(a) && frames(b) && same_place(a, b) => {
                decor(out, b, whole);
            }
            // One that only went: without this, the next would be damaged
            // for it.
            (Some(a), Some(_)) if frames(a) && old.get(at_old + 1) == after => {
                decor(out, a, whole);
                at_old += 1;
                continue;
            }
            // One that moved: paired with where it was, what follows stays
            // in step. Not where one only came before the other.
            (Some(a), Some(b))
                if frames(a) && frames(b) && same_kind(a, b) && new.get(at_new + 1) != before =>
            {
                decor(out, b, whole);
                decor(out, a, whole);
            }
            (_, Some(b)) if frames(b) => {
                decor(out, b, whole);
                at_new += 1;
                continue;
            }
            (Some(a), _) if frames(a) => {
                decor(out, a, whole);
                at_old += 1;
                continue;
            }
            (before, after) => changed(out, before, after, whole),
        }
        (at_old, at_new) = (at_old + 1, at_new + 1);
    }
}

fn changed(out: &mut Vec<Rect>, before: Option<&Element>, after: Option<&Element>, whole: Rect) {
    if let (Some(before), Some(after)) = (before, after)
        && let Some(drawn) = redrawn_content(before, after)
    {
        let changed = drawn.map(|r| intersection(r, after.bounds()));
        changed.for_each(|r| add(out, intersection(r, whole)));
        return;
    }
    for element in [before, after].into_iter().flatten() {
        add(out, intersection(element.bounds(), whole));
    }
}

/// Whether an element draws only on a frame around its middle.
fn frames(element: &Element) -> bool {
    matches!(
        element.content,
        Content::Border(_) | Content::Gradient { .. } | Content::Shadow { .. }
    )
}

/// Whether two of them draw on the same frame.
fn same_place(a: &Element, b: &Element) -> bool {
    let like = Element {
        content: b.content,
        colour: b.colour,
        opacity: b.opacity,
        ..*a
    };
    like == *b
        && match (a.content, b.content) {
            (Content::Shadow { .. }, _) | (_, Content::Shadow { .. }) => a.content == b.content,
            (Content::Border(a) | Content::Gradient { width: a, .. }, content) => {
                matches!(content, Content::Border(b) | Content::Gradient { width: b, .. } if a == b)
            }
            _ => false,
        }
}

fn same_kind(a: &Element, b: &Element) -> bool {
    std::mem::discriminant(&a.content) == std::mem::discriminant(&b.content)
}

/// Damages the frame a ring or a shadow draws on, leaving out what other
/// damage covers already: joining the two would take the middle along.
fn decor(out: &mut Vec<Rect>, element: &Element, whole: Rect) {
    let (shape, radius) = (element.shape(), element.corner_radius);
    let strips = match element.content {
        Content::Shadow { .. } => round::around(element.bounds(), shape, radius),
        Content::Border(width) | Content::Gradient { width, .. } => {
            sides(shape, width.max(round::radius(shape, radius)))
        }
        _ => return,
    };
    for strip in strips {
        let seen = intersection(intersection(strip, element.bounds()), whole);
        add_apart(out, seen, 0);
    }
}

/// Adds what of `rect` the rectangles from `from` on do not cover.
fn add_apart(out: &mut Vec<Rect>, rect: Rect, from: usize) {
    if empty(rect) {
        return;
    }
    let Some(&have) = out.get(from) else {
        return add(out, rect);
    };
    let both = intersection(have, rect);
    if empty(both) {
        return add_apart(out, rect, from + 1);
    }
    let (x, w) = (rect.loc.x, rect.size.w);
    let rest = [
        Rect::new(x, rect.loc.y, w, both.loc.y - rect.loc.y),
        Rect::new(x, both.bottom(), w, rect.bottom() - both.bottom()),
        Rect::new(x, both.loc.y, both.loc.x - x, both.size.h),
        Rect::new(
            both.right(),
            both.loc.y,
            rect.right() - both.right(),
            both.size.h,
        ),
    ];
    for piece in rest {
        add_apart(out, piece, from + 1);
    }
}

/// When a surface only changed its content, the areas that did; `None` if
/// more differs or too many changes lie between.
fn redrawn_content(before: &Element, after: &Element) -> Option<impl Iterator<Item = Rect>> {
    let (Content::Surface(old), Content::Surface(new)) = (before.content, after.content) else {
        return None;
    };
    // What a surface drawn small damaged is not where it says.
    if after.smooth {
        return None;
    }
    let same = Element {
        content: after.content,
        ..*before
    } == *after;
    let behind = new.version.checked_sub(old.version)?;
    if !same || old.key != new.key || old.source != new.source || behind > HISTORY as u64 {
        return None;
    }
    let at = after.rect.loc;
    let changes = new.recent.into_iter().take(behind as usize);
    Some(changes.map(move |r| {
        let (x, y) = (at.x.saturating_add(r.loc.x), at.y.saturating_add(r.loc.y));
        Rect::new(x, y, r.size.w, r.size.h)
    }))
}

pub(super) fn empty(rect: Rect) -> bool {
    rect.size.w <= 0 || rect.size.h <= 0
}

pub(super) fn join(a: Rect, b: Rect) -> Rect {
    let x = a.loc.x.min(b.loc.x);
    let y = a.loc.y.min(b.loc.y);
    Rect::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

/// Adds damage so that no two rectangles overlap: nothing is drawn twice.
pub(crate) fn add(out: &mut Vec<Rect>, mut rect: Rect) {
    if empty(rect) {
        return;
    }
    while let Some(at) = out
        .iter()
        .position(|&have| !empty(intersection(have, rect)))
    {
        rect = join(rect, out.swap_remove(at));
    }
    if out.len() == MOST_RECTS {
        let all = out.iter().fold(rect, |all, &have| join(all, have));
        out.clear();
        out.push(all);
    } else {
        out.push(rect);
    }
}
