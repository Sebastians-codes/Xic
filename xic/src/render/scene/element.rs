//! What a scene is made of: rectangles to fill and pieces of clients'
//! surfaces to draw over them.

use layout::Rect;

use crate::render::blur::Blur;
use crate::server::ClientId;
use crate::surface::{HISTORY, SurfaceId, Transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Fill,
    /// A frame of this width inside the rectangle.
    Border(i32),
    /// The same in more colours: the element's, running to `end` along `angle`
    /// degrees, over `middle` if it has one.
    Gradient {
        width: i32,
        middle: Option<u32>,
        end: u32,
        angle: i32,
    },
    /// The soft shadow of the rectangle with its corners, `blur` wide on either
    /// side of its edge and `offset` below it, drawn only outside the rectangle.
    Shadow {
        blur: i32,
        offset: i32,
    },
    /// A number in blocks, centred in the rectangle.
    Number(u32),
    /// A client's surface, whose pixels are fetched while drawing.
    Surface(Shown),
    /// A piece of what a surface asked to have blurred behind it, over the
    /// element's rectangle. The CPU renderer draws no blur.
    Backdrop(Backdrop),
    /// The same, cut from the blurred picture of the wallpaper.
    Frosted(Frosted),
}

/// The blurred picture a piece is cut from: the surface's, of all of `area`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backdrop {
    pub key: SurfaceKey,
    pub area: Rect,
    /// How strong, as the look has it: another strength, another picture.
    pub blur: Blur,
}

/// A piece of the wallpaper's blurred picture, which is one for the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frosted {
    /// All of the monitor: what the picture is of.
    pub monitor: Rect,
    /// Where that lies as this piece is drawn: elsewhere, and smaller, for a
    /// window the overview shows.
    pub drawn: Rect,
    pub blur: Blur,
}

/// Names a client's surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceKey {
    pub client: ClientId,
    pub surface: SurfaceId,
}

/// A surface as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub key: SurfaceKey,
    /// The part of the buffer's upright picture shown over the element,
    /// `[x, y, width, height]` in 24.8 pixels of it.
    pub source: [i32; 4],
    /// How the buffer holds that picture.
    pub transform: Transform,
    /// Counts the changes of its content.
    pub version: u64,
    /// What the latest changes damaged, newest first, within the surface.
    pub recent: [Rect; HISTORY],
}

/// Where in its buffer's upright picture a surface's pixels come from, per
/// axis, in 16.16: both renderers sample by exactly this and then apply the
/// transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampling {
    /// Under the surface's first pixel.
    pub origin: [u32; 2],
    /// From one pixel to the next.
    pub step: [u32; 2],
}

impl Sampling {
    /// The position under pixel `at` of one axis.
    pub fn position(&self, axis: usize, at: i32) -> u64 {
        let at = u64::from(at.max(0).cast_unsigned());
        u64::from(self.origin[axis]) + at * u64::from(self.step[axis])
    }
}

impl Shown {
    /// For a surface shown `size` large.
    pub fn sampling(&self, size: (i32, i32)) -> Sampling {
        let [x, y, w, h] = self.source.map(|v| u64::from(v.max(0).cast_unsigned()));
        let narrow = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
        let step = |crop: u64, length: i32| narrow((crop << 8) / u64::from(length.max(1) as u32));
        Sampling {
            origin: [narrow(x << 8), narrow(y << 8)],
            step: [step(w, size.0), step(h, size.1)],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Element {
    pub content: Content,
    pub rect: Rect,
    /// `0xRRGGBB`.
    pub colour: u32,
    /// About the rectangle's centre; 1 is neutral.
    pub scale: f32,
    /// 1 is neutral.
    pub opacity: f32,
    /// Nothing is drawn outside it.
    pub clip: Option<Rect>,
    pub corner_radius: i32,
    /// Blur what is behind.
    pub blur: bool,
    /// A surface drawn small: average what each pixel covers of it.
    pub smooth: bool,
}

impl Element {
    pub fn new(content: Content, rect: Rect, colour: u32) -> Self {
        Element {
            content,
            rect,
            colour,
            scale: 1.0,
            opacity: 1.0,
            clip: None,
            corner_radius: 0,
            blur: false,
            smooth: false,
        }
    }

    /// The rectangle after scaling.
    pub fn scaled(&self) -> Rect {
        if self.scale == 1.0 {
            return self.rect;
        }
        let resize = |length: i32| (length as f32 * self.scale).round() as i32;
        let (w, h) = (resize(self.rect.size.w), resize(self.rect.size.h));
        let x = self.rect.loc.x + (self.rect.size.w - w) / 2;
        let y = self.rect.loc.y + (self.rect.size.h - h) / 2;
        Rect::new(x, y, w, h)
    }

    /// What its corners are rounded of: what it is clipped to, else itself.
    pub fn shape(&self) -> Rect {
        self.clip.unwrap_or_else(|| self.scaled())
    }

    /// The area it can draw on.
    pub fn bounds(&self) -> Rect {
        let mut area = self.scaled();
        if let Content::Shadow { blur, offset } = self.content {
            area = Rect::new(
                area.loc.x - blur,
                area.loc.y + offset - blur,
                area.size.w + 2 * blur,
                area.size.h + 2 * blur,
            );
        }
        match self.clip {
            Some(clip) => intersection(area, clip),
            None => area,
        }
    }
}

/// The common part of two rectangles; empty (zero size) when they miss.
pub fn intersection(a: Rect, b: Rect) -> Rect {
    let x = a.loc.x.max(b.loc.x);
    let y = a.loc.y.max(b.loc.y);
    let w = (a.right().min(b.right()) - x).max(0);
    let h = (a.bottom().min(b.bottom()) - y).max(0);
    Rect::new(x, y, w, h)
}
