//! A scene as the rectangles the GPU draws, back to front: only within the
//! areas to redraw, with clipping and scale applied, borders and numbers
//! broken into their rectangles and clients' surfaces pointing into their
//! textures; opacity goes in the colour's alpha and rounded corners in a
//! shape the fragment shader measures. A backdrop piece is cut from its
//! surface's blurred picture. Pure.

use layout::Rect;

use crate::render::blur::wallpaper;
use crate::render::cpu::{digits, sides};
use crate::render::round;
use crate::render::scene::{
    Backdrop, Content, Element, Frosted, Scene, Shown, SurfaceKey, intersection,
};

/// `Instance::texture` for a rectangle of one colour.
pub const NO_TEXTURE: u32 = u32::MAX;
/// Set in `Instance::mode` when a texture's alpha does not count; its lowest
/// bits are the buffer's transform (`Transform::bits`).
pub const OPAQUE: u32 = 1 << 31;
/// Of a rectangle of one colour: it is a shadow, `step` its blur and offset.
pub const SHADOW: u32 = 1 << 30;
/// It runs to a second colour, `source[0]`, along the direction `source[1]`.
pub const GRADIENT: u32 = 1 << 29;
/// Set when a texture drawn small is averaged.
pub const SMOOTH: u32 = 1 << 28;

/// One rectangle, laid out as the vertex shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Instance {
    /// x, y, width, height in pixels.
    pub rect: [i32; 4],
    /// Red, green, blue and alpha, one byte each, red first in memory.
    pub colour: [u8; 4],
    /// The texture position under the rectangle's first pixel, and from one
    /// pixel to the next, in 16.16.
    pub source: [u32; 2],
    pub step: [u32; 2],
    pub texture: u32,
    /// `OPAQUE` or nothing.
    pub mode: u32,
    /// What the corners are rounded of, x, y, width, height.
    pub shape: [i32; 4],
    /// The radius of those corners, and from bit 16 the width of the border
    /// around them, if it is one; 0 for square.
    pub round: u32,
}

/// Where a surface's texture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texture {
    pub slot: u32,
    pub opaque: bool,
}

fn alpha(element: &Element) -> u8 {
    (element.opacity.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn colour(element: &Element) -> [u8; 4] {
    let [_, r, g, b] = element.colour.to_be_bytes();
    [r, g, b, alpha(element)]
}

fn flat(rect: Rect, colour: [u8; 4]) -> Option<Instance> {
    (rect.size.w > 0 && rect.size.h > 0).then_some(Instance {
        rect: [rect.loc.x, rect.loc.y, rect.size.w, rect.size.h],
        colour,
        source: [0, 0],
        step: [0, 0],
        texture: NO_TEXTURE,
        mode: 0,
        shape: [0; 4],
        round: 0,
    })
}

/// `instance` with the corners of `element`, around a border of `width`.
fn rounded(mut instance: Instance, element: &Element, width: i32) -> Instance {
    // A gradient and a shadow are measured from their shape, square or not.
    let measured = matches!(
        element.content,
        Content::Gradient { .. } | Content::Shadow { .. }
    );
    if element.corner_radius > 0 || measured {
        let shape = element.shape();
        let radius = round::radius(shape, element.corner_radius);
        let low = |v: i32| u32::try_from(v.clamp(0, 0xffff)).unwrap_or(0);
        instance.shape = [shape.loc.x, shape.loc.y, shape.size.w, shape.size.h];
        instance.round = low(radius) | low(width) << 16;
    }
    instance
}

/// Calls `emit` with the rectangles that redraw `areas` of the scene, which
/// must not overlap. Where no element is, the areas are black.
pub fn each(
    scene: &Scene,
    areas: &[Rect],
    texture: impl Fn(SurfaceKey) -> Option<Texture>,
    emit: impl FnMut(Instance),
) {
    let all = scene.elements.len();
    each_below(scene, (all, true), areas, texture, |_| None, emit);
}

/// The same of the first `count` elements only, on `black` or on whatever is
/// there, with `blurred` saying which texture holds a surface's blurred
/// picture.
pub fn each_below(
    scene: &Scene,
    (count, black): (usize, bool),
    areas: &[Rect],
    texture: impl Fn(SurfaceKey) -> Option<Texture>,
    blurred: impl Fn(SurfaceKey) -> Option<u32>,
    mut emit: impl FnMut(Instance),
) {
    let screen = Rect::new(0, 0, scene.size.w, scene.size.h);
    for &area in areas {
        let area = intersection(area, screen);
        let elements = &scene.elements[..count.min(scene.elements.len())];
        // What lies under an element that hides the whole area would be
        // shaded for nothing, a full screen of it under a game.
        let covering = elements.iter().rposition(|e| hides(e, area, &texture));
        let under = flat(area, [0, 0, 0, 255]).filter(|_| black && covering.is_none());
        under.into_iter().for_each(&mut emit);
        for element in &elements[covering.unwrap_or(0)..] {
            let seen = intersection(element.bounds(), area);
            if seen.size.w <= 0 || seen.size.h <= 0 {
                continue;
            }
            match element.content {
                Content::Surface(shown) => texture(shown.key)
                    .and_then(|t| surface(element, shown, seen, t))
                    .into_iter()
                    .for_each(&mut emit),
                Content::Backdrop(of) => blurred(of.key)
                    .and_then(|slot| backdrop(element, of, intersection(seen, screen), slot))
                    .into_iter()
                    .for_each(&mut emit),
                Content::Frosted(of) => blurred(wallpaper())
                    .and_then(|slot| frosted(element, of, intersection(seen, screen), slot))
                    .into_iter()
                    .for_each(&mut emit),
                _ => solid(element, seen, &mut emit),
            }
        }
    }
}

/// Whether nothing under `element` shows anywhere in `area`.
fn hides(element: &Element, area: Rect, texture: impl Fn(SurfaceKey) -> Option<Texture>) -> bool {
    alpha(element) == 255
        && element.scale == 1.0
        && element.corner_radius <= 0
        && intersection(element.bounds(), area) == area
        && match element.content {
            Content::Fill => true,
            Content::Surface(shown) => texture(shown.key).is_some_and(|t| t.opaque),
            _ => false,
        }
}

/// The part `seen` of a backdrop piece, from the picture in `slot`, which
/// shows its area as far as that lies on the monitor.
fn backdrop(element: &Element, of: Backdrop, seen: Rect, slot: u32) -> Option<Instance> {
    let opacity = alpha(element);
    let mut instance = flat(seen, [0, 0, 0, opacity]).filter(|_| opacity > 0)?;
    // The picture starts at the area's corner, or the monitor's edge.
    let from = [
        seen.loc.x - of.area.loc.x.max(0),
        seen.loc.y - of.area.loc.y.max(0),
    ];
    instance.source = from.map(|v| u32::try_from(v).unwrap_or(0) << 16);
    instance.step = [1 << 16; 2];
    instance.texture = slot;
    instance.mode = OPAQUE;
    Some(rounded(instance, element, 0))
}

/// The part `seen` of a piece of the wallpaper's picture, which is drawn as
/// large as `of` has it there.
fn frosted(element: &Element, of: Frosted, seen: Rect, slot: u32) -> Option<Instance> {
    let opacity = alpha(element);
    let mut instance = flat(seen, [0, 0, 0, opacity]).filter(|_| opacity > 0)?;
    let axis = |seen: i32, (drawn, across): (i32, i32), (from, length): (i32, i32)| {
        let (length, across) = (i64::from(length.max(1)), i64::from(across.max(1)));
        let step = (length << 16) / across;
        // The picture starts at the monitor's corner, or the scene's edge.
        let left = i64::from(from.min(0)) << 16;
        let at = i64::from(seen - drawn) * step + left;
        let word = |v: i64| u32::try_from(v.max(0)).unwrap_or(u32::MAX);
        (word(at), word(step))
    };
    let (drawn, whole) = (of.drawn, of.monitor);
    let x = axis(
        seen.loc.x,
        (drawn.loc.x, drawn.size.w),
        (whole.loc.x, whole.size.w),
    );
    let y = axis(
        seen.loc.y,
        (drawn.loc.y, drawn.size.h),
        (whole.loc.y, whole.size.h),
    );
    (instance.source, instance.step) = ([x.0, y.0], [x.1, y.1]);
    instance.texture = slot;
    instance.mode = OPAQUE;
    Some(rounded(instance, element, 0))
}

fn solid(element: &Element, seen: Rect, emit: &mut impl FnMut(Instance)) {
    let colour = colour(element);
    if colour[3] == 0 {
        return;
    }
    let rect = element.scaled();
    let around = match element.content {
        Content::Border(width) | Content::Gradient { width, .. } => width,
        _ => 0,
    };
    let mut show = |rect: Rect| {
        flat(intersection(rect, seen), colour)
            .map(|i| painted(rounded(i, element, around), element))
            .into_iter()
            .for_each(&mut *emit);
    };
    match element.content {
        Content::Fill => show(rect),
        // Beyond these strips nothing of a rounded border lies.
        Content::Border(width) | Content::Gradient { width, .. } if element.corner_radius > 0 => {
            let shape = element.shape();
            let most = shape.size.w.min(shape.size.h) / 2;
            let wide = width.max(round::radius(shape, element.corner_radius));
            sides(shape, wide.min(most)).into_iter().for_each(show);
        }
        Content::Border(width) | Content::Gradient { width, .. } => {
            sides(rect, width).into_iter().for_each(show);
        }
        Content::Shadow { .. } => {
            let shape = element.shape();
            let strips = round::around(element.bounds(), shape, element.corner_radius);
            strips.into_iter().for_each(show);
        }
        // Digits are blocks, never rounded.
        Content::Number(value) => digits(rect, value, |block| {
            flat(intersection(block, seen), colour)
                .into_iter()
                .for_each(&mut *emit);
        }),
        // Both sample a texture.
        Content::Surface(_) | Content::Backdrop(_) | Content::Frosted(_) => {}
    }
}

/// What the shader needs beyond a colour and corners.
fn painted(mut instance: Instance, element: &Element) -> Instance {
    match element.content {
        Content::Gradient {
            middle, end, angle, ..
        } => {
            let packed = |colour: u32| {
                let [_, r, g, b] = colour.to_be_bytes();
                u32::from_le_bytes([r, g, b, 255])
            };
            let (cos, sin) = round::direction(angle);
            // As `packSnorm2x16` has them.
            let part = |v: f32| u32::from((v * 32767.0).round() as i16 as u16);
            instance.source = [packed(end), part(cos) | part(sin) << 16];
            // Nothing at all is none.
            instance.step = [middle.map_or(0, packed), 0];
            instance.mode = GRADIENT;
        }
        Content::Shadow { blur, offset } => {
            instance.step = [blur.max(0).cast_unsigned(), offset.cast_unsigned()];
            instance.mode = SHADOW;
        }
        _ => {}
    }
    instance
}

/// The part `seen` of a surface element.
fn surface(element: &Element, shown: Shown, seen: Rect, texture: Texture) -> Option<Instance> {
    let rect = element.rect;
    let sampling = shown.sampling((rect.size.w, rect.size.h));
    let within = [seen.loc.x - rect.loc.x, seen.loc.y - rect.loc.y];
    let opacity = alpha(element);
    let mut instance = flat(seen, [0, 0, 0, opacity]).filter(|_| opacity > 0)?;
    instance.source = [0, 1].map(|axis| {
        let position = sampling.position(axis, within[axis]);
        u32::try_from(position).unwrap_or(u32::MAX)
    });
    instance.step = sampling.step;
    instance.texture = texture.slot;
    let opaque = if texture.opaque { OPAQUE } else { 0 };
    let smooth = if element.smooth { SMOOTH } else { 0 };
    instance.mode = opaque | smooth | shown.transform.bits();
    Some(rounded(instance, element, 0))
}

#[cfg(test)]
mod tests;
