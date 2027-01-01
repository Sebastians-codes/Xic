//! The retained scene graph: a `Node` tree, a fluent builder DSL, and a
//! single-pass layout that emits a flat [`Item`] display list.
//!
//! Layout is flex-like: `Row`/`Column` distribute their cross-axis with an
//! `Align` and share leftover main-axis space among `Spacer`s (so a 3-region bar
//! is `left … Spacer … center … Spacer … right`). `Stack` overlays children in
//! the same area. Leaves (`Panel`, `Text`) carry the actual drawing.

use crate::model::Target;
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::config::Rgba;
use crate::ui::scene::style::{inset, Align, HAlign, Insets, Style};

/// A layout context: the only thing layout needs from the outside world is a
/// way to measure text.
pub struct Ctx<'a> {
    pub fonts: &'a FontSet,
}

/// An edge of the screen that a shape lies at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenEdge {
    Top,
    Bottom,
    Left,
    Right,
}

impl ScreenEdge {
    /// What lies along it runs down the screen.
    pub fn upright(self) -> bool {
        matches!(self, ScreenEdge::Left | ScreenEdge::Right)
    }
}

/// A positioned drawing primitive emitted by layout. Renderers consume a flat
/// list of these — the scene tree never reaches the pixel code directly.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// `tag` marks a hit target (e.g. a workspace id) for pointer input.
    Panel { rect: Rect, style: Style, tag: Option<Target> },
    /// The notch silhouette: a rounded bar smooth-unioned with a rounded bump
    /// (concave fillet at the junction). Rendered via the SDF rasterizer.
    /// `side` is the concave fillet where the bar's ends meet the screen top.
    Notch { bar: Rect, bump: Rect, radius: f32, fillet: f32, side: f32, color: Rgba },
    Text {
        rect: Rect,
        text: String,
        color: Rgba,
        size: f32,
        family: Family,
        tracking: f32,
        halign: HAlign,
        valign: Align,
        /// Clip glyphs to `rect` (QML `clip: true` on the parent).
        clip: bool,
        /// Hit target (e.g. the bar's date) for pointer input.
        tag: Option<Target>,
    },
    /// A droplet pill hanging from a top edge (Notch.qml `PillShape`), in
    /// float coordinates so its width/extension can animate smoothly: top
    /// edge at `y` flaring `fillet` past both sides, `ext` tall, bottom
    /// corners rounded by `radius`.
    Droplet { x: f32, y: f32, w: f32, ext: f32, fillet: f32, radius: f32, color: Rgba },
    /// A droplet coming off its edge (a panel detaching into a widget):
    /// `fillet` > 0 still flares into the edge at `y`; once it's 0 the top
    /// corners round by `top_radius`. Bottom corners: `radius`.
    Card { x: f32, y: f32, w: f32, h: f32, fillet: f32, top_radius: f32, radius: f32, color: Rgba },
    /// An area graph of `values` (0..=1, oldest first) inside `rect`: points
    /// `step` px apart, the newest at the right edge plus `shift` px (it
    /// scrolls in as `shift` eases to 0). A `line` stroke over a `fill`.
    Graph { rect: Rect, values: std::sync::Arc<Vec<f32>>, step: f32, shift: f32, line: Rgba, fill: Rgba },
    /// A curve of `values` across all of `rect`, up and down from its middle,
    /// which are `most` away from that at its edges: a stroke `width` thick,
    /// with `fill` between it and the middle.
    Contour { rect: Rect, values: std::sync::Arc<Vec<f32>>, most: f32, width: f32, line: Rgba, fill: Rgba },
    /// Pictures side by side along `rect`, which cuts them off at its ends.
    Film { rect: Rect, radius: f32, film: crate::ui::render::film::Film },
    /// And bars.
    Bars { rect: Rect, bars: crate::ui::render::film::Bars },
    /// Image `px` (`sw`×`sh`) cover-cropped into `rect` — centred, scaled
    /// to fill, the overflow cut (a slim slice of a wide picture).
    /// `dim` darkens it (0..1), `there` is how much of it shows (0..1);
    /// `fade` = (left, right, width): opacity
    /// ramps to 0 over `width` px towards x = left and x = right (cards
    /// drifting in and out at the edges of a row).
    Cover { rect: Rect, radius: f32, sw: u32, sh: u32, px: std::sync::Arc<Vec<u32>>, dim: f32, there: f32, fade: Option<(u32, u32, u32)> },
    /// The light of a picture `size` px large, over all of `rect`, so much of
    /// it at most; it comes up from the sides over `soft`.
    Glow { rect: Rect, px: std::sync::Arc<Vec<u32>>, size: (u32, u32), most: f32, soft: (f32, f32) },
    /// Square image `px` (`size`²) as a disc of radius `r` at (cx, cy),
    /// turned by `angle` radians (the spinning record), at `alpha` (0..1:
    /// the new art fading in over the old on a track change).
    Disc { cx: f32, cy: f32, r: f32, angle: f32, size: u32, px: std::sync::Arc<Vec<u32>>, alpha: f32 },
    /// Bars radiating from a circle: `lens.len()` rays evenly around
    /// (cx, cy), the first at 12 o'clock going clockwise, each starting at
    /// radius `r0` and `lens[i]` px long, `width` thick with round ends.
    Rays { cx: f32, cy: f32, r0: f32, width: f32, lens: std::sync::Arc<Vec<f32>>, color: Rgba },
    /// A colour wheel at (cx, cy), radius `r`: hue by angle (red at 12
    /// o'clock, clockwise), saturation by distance, at brightness `value`.
    Wheel { cx: f32, cy: f32, r: f32, value: f32 },
    /// A droplet attached to a *right* edge at `edge`, spanning `top ..
    /// top + h`, unrolled `ext` px leftward (a notification card): fillets
    /// bite into the edge above and below, the free end rounds by `radius`.
    /// `left`: attached to a left edge instead, growing rightward.
    SideDrop { edge: f32, top: f32, h: f32, ext: f32, fillet: f32, radius: f32, color: Rgba, left: bool },
    /// A bar along all of the screen's edge `at` whose ends run on along what
    /// is there, the screen's sides or another bar, curving away from it. Of
    /// each of the `ends` (the left or the top one, and the other): how much
    /// of it lies beyond that side, and how far it runs on.
    Curved { x: f32, y: f32, w: f32, h: f32, at: ScreenEdge, ends: [(f32, f32); 2], color: Rgba },
    /// A picture or a colour on a card turned or tilted in space, whose left
    /// top, right top, right bottom and left bottom corners are at `at`,
    /// rounded by `radius`, a rim so wide in that colour along its inside; what
    /// of it lies `within` shows, but for what a later one lies `over`.
    Quad { at: [(f32, f32); 4], radius: f32, paint: crate::ui::render::quad::Paint, rim: (f32, Rgba), within: crate::ui::render::quad::Within, over: Option<crate::ui::render::quad::Over> },
    /// A straight stroke with round ends (a clock hand).
    Line { x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Rgba },
    /// A ring segment centred at (cx, cy): radius `r` (to the stroke's
    /// middle), `width` thick, from `start` sweeping `sweep` radians
    /// clockwise (0 = 12 o'clock), with round ends.
    Arc { cx: f32, cy: f32, r: f32, width: f32, start: f32, sweep: f32, color: Rgba },
    /// Premultiplied pixels exactly `rect`-sized, drawn with rounded corners.
    Image { rect: Rect, radius: f32, px: std::sync::Arc<Vec<u32>> },
    /// The visible part of a pill (`w` × `pill_h`, bottom corners `radius`)
    /// hanging `h` px below the edge at `y = edge`, blended into it by
    /// tangent `fillet`s — a pill sliding behind/out of that edge.
    Hang { x: f32, edge: f32, w: f32, h: f32, pill_h: f32, radius: f32, fillet: f32, color: Rgba },
    /// A droplet attached to a bottom edge, growing upward (the launcher).
    Rise { x: f32, bottom: f32, w: f32, ext: f32, fillet: f32, radius: f32, color: Rgba },
    /// A stadium pill at float coordinates (sub-pixel motion), e.g. the
    /// sliding workspace indicator.
    Pill { x: f32, y: f32, w: f32, h: f32, color: Rgba },
    /// A vector icon fitted into the square `rect`.
    Icon { rect: Rect, icon: crate::ui::render::path::Icon, color: Rgba },
    /// One `size` large in the middle of `rect`, which has room for the largest it gets: it
    /// grows by less than a pixel at a time.
    Swelling { rect: Rect, icon: crate::ui::render::path::Icon, size: f32, color: Rgba },
}

#[derive(Clone)]
pub enum Node {
    Panel(Panel),
    Notch(Notch),
    Text(Text),
    Row(Row),
    Column(Column),
    Stack(Stack),
    Spacer,
    Pad(Pad),
}

impl Node {
    pub fn measure(&self, ctx: &Ctx) -> crate::ui::scene::style::Size {
        use crate::ui::scene::style::Size;
        match self {
            Node::Spacer => Size::new(0, 0),
            Node::Panel(p) => p.size.unwrap_or(Size::new(0, 0)),
            Node::Notch(n) => Size::new(
                (n.bar_w + 2 * n.side.ceil() as u32).max(n.bump_w),
                n.bar_h + n.bump_h,
            ),
            Node::Text(t) => {
                let w = ctx.fonts.measure(t.family, &t.text, t.size, t.tracking);
                let (_, lh) = ctx.fonts.metrics(t.family, t.size);
                Size::new(w, lh)
            }
            Node::Row(r) => {
                let mut w = 0;
                let mut h = 0;
                let mut n: u32 = 0;
                for c in &r.children {
                    let s = c.measure(ctx);
                    w += s.w;
                    h = h.max(s.h);
                    n += 1;
                }
                w += r.gap * n.saturating_sub(1);
                Size { w, h }
            }
            Node::Column(c) => {
                let mut w = 0;
                let mut h = 0;
                let mut n: u32 = 0;
                for ch in &c.children {
                    let s = ch.measure(ctx);
                    h += s.h;
                    w = w.max(s.w);
                    n += 1;
                }
                h += c.gap * n.saturating_sub(1);
                Size { w, h }
            }
            Node::Stack(s) => {
                let mut w = 0;
                let mut h = 0;
                for c in &s.children {
                    let m = c.measure(ctx);
                    w = w.max(m.w);
                    h = h.max(m.h);
                }
                Size { w, h }
            }
            Node::Pad(p) => {
                let s = p.child.measure(ctx);
                Size::new(s.w + p.insets.l + p.insets.r, s.h + p.insets.t + p.insets.b)
            }
        }
    }

    /// Position this node inside `area`, appending drawables to `out`.
    pub fn layout(&self, area: Rect, ctx: &Ctx, out: &mut Vec<Item>) {
        match self {
            Node::Spacer => {}
            Node::Panel(p) => out.push(Item::Panel { rect: area, style: p.style, tag: p.tag }),
            Node::Notch(n) => {
                // Center both the bar and the bump on the area's horizontal
                // midline; the bump hangs directly below the bar.
                // `top_inset` trims the bar from the top (the part slid off
                // screen); the bump stays put below the bar's bottom edge.
                let inset = n.top_inset.min(n.bar_h);
                let bar = Rect::new(
                    area.x + (area.w.saturating_sub(n.bar_w)) / 2,
                    area.y + inset,
                    n.bar_w,
                    n.bar_h - inset,
                );
                let bump = Rect::new(
                    area.x + (area.w.saturating_sub(n.bump_w)) / 2,
                    area.y + n.bar_h,
                    n.bump_w,
                    n.bump_h,
                );
                out.push(Item::Notch {
                    bar,
                    bump,
                    radius: n.radius,
                    fillet: n.fillet,
                    side: n.side,
                    color: n.color,
                });
            }
            Node::Text(t) => out.push(Item::Text {
                rect: area,
                text: t.text.clone(),
                color: t.color,
                size: t.size,
                family: t.family,
                tracking: t.tracking,
                halign: t.halign,
                valign: t.valign,
                clip: t.clip,
                tag: t.tag,
            }),
            Node::Pad(p) => p.child.layout(inset(area, &p.insets), ctx, out),
            Node::Stack(s) => {
                for c in &s.children {
                    c.layout(area, ctx, out);
                }
            }
            Node::Row(r) => layout_line(r.children.as_slice(), r.gap, r.align, area, false, ctx, out),
            Node::Column(c) => layout_line(c.children.as_slice(), c.gap, c.align, area, true, ctx, out),
        }
    }
}

/// Shared layout for `Row` (horizontal) and `Column` (vertical): intrinsic
/// children get their measured size, `Spacer`s split the leftover main-axis.
fn layout_line(
    children: &[Node],
    gap: u32,
    align: Align,
    area: Rect,
    vertical: bool,
    ctx: &Ctx,
    out: &mut Vec<Item>,
) {
    let sizes: Vec<_> = children.iter().map(|c| c.measure(ctx)).collect();
    let fixed_main: u32 = children
        .iter()
        .zip(&sizes)
        .filter(|(c, _)| !matches!(c, Node::Spacer))
        .map(|(_, s)| if vertical { s.h } else { s.w })
        .sum();
    let gaps = gap * (children.len().saturating_sub(1) as u32);
    let spacers = children.iter().filter(|c| matches!(c, Node::Spacer)).count() as u32;
    let area_main = if vertical { area.h } else { area.w };
    let area_cross = if vertical { area.w } else { area.h };
    let leftover = area_main.saturating_sub(fixed_main + gaps);
    let per_spacer = if spacers > 0 { leftover / spacers } else { 0 };

    let mut cursor = if vertical { area.y } else { area.x };
    for (child, s) in children.iter().zip(&sizes) {
        let is_spacer = matches!(child, Node::Spacer);
        let child_main = if is_spacer {
            per_spacer
        } else if vertical {
            s.h
        } else {
            s.w
        };
        let child_cross = if vertical { s.w } else { s.h };
        let cross_off = match align {
            Align::Start => 0,
            Align::Center => area_cross.saturating_sub(child_cross) / 2,
        };
        if !is_spacer {
            let placed = if vertical {
                Rect::new(area.x + cross_off, cursor, child_cross, child_main)
            } else {
                Rect::new(cursor, area.y + cross_off, child_main, child_cross)
            };
            child.layout(placed, ctx, out);
        }
        cursor += child_main + gap;
    }
}

// ---------------------------------------------------------------- builders --

#[derive(Clone)]
pub struct Panel {
    pub size: Option<crate::ui::scene::style::Size>,
    pub style: Style,
    pub tag: Option<Target>,
}

impl Panel {
    pub fn new() -> Self {
        Self { size: None, style: Style::default(), tag: None }
    }
    pub fn size(mut self, w: u32, h: u32) -> Self {
        self.size = Some(crate::ui::scene::style::Size::new(w, h));
        self
    }
    pub fn bg(mut self, c: Rgba) -> Self {
        self.style = self.style.bg(c);
        self
    }
    pub fn radius(mut self, r: f32) -> Self {
        self.style = self.style.radius(r);
        self
    }
    /// Make this panel a hit target reported back with `tag`.
    pub fn tag(mut self, t: Target) -> Self {
        self.tag = Some(t);
        self
    }
}

/// The notch silhouette: a rounded bar smooth-unioned with a rounded bump.
#[derive(Clone)]
pub struct Notch {
    pub bar_w: u32,
    pub bump_w: u32,
    pub bar_h: u32,
    pub bump_h: u32,
    pub radius: f32,
    pub fillet: f32,
    /// Concave fillet flaring the bar's top corners into the screen edge.
    pub side: f32,
    /// Rows trimmed off the bar's top: only the part below them is drawn,
    /// with its top edge (and flares) there.
    pub top_inset: u32,
    pub color: Rgba,
}

impl Notch {
    pub fn new(bar_w: u32, bump_w: u32, bar_h: u32, bump_h: u32) -> Self {
        Self { bar_w, bump_w, bar_h, bump_h, radius: 18.0, fillet: 12.0, side: 0.0, top_inset: 0, color: [0, 0, 0, 255] }
    }
    pub fn radius(mut self, r: f32) -> Self {
        self.radius = r;
        self
    }
    pub fn fillet(mut self, f: f32) -> Self {
        self.fillet = f;
        self
    }
    pub fn side(mut self, f: f32) -> Self {
        self.side = f;
        self
    }
    pub fn top_inset(mut self, px: u32) -> Self {
        self.top_inset = px;
        self
    }
    pub fn color(mut self, c: Rgba) -> Self {
        self.color = c;
        self
    }
}

#[derive(Clone)]
pub struct Text {
    pub text: String,
    pub size: f32,
    pub color: Rgba,
    pub family: Family,
    pub tracking: f32,
    pub halign: HAlign,
    pub valign: Align,
    pub clip: bool,
    pub tag: Option<Target>,
}

impl Text {
    pub fn new(s: impl Into<String>) -> Self {
        Self {
            text: s.into(),
            size: 13.0,
            color: crate::config::fg(),
            family: Family::Sans,
            tracking: 0.0,
            halign: HAlign::Left,
            valign: Align::Center,
            clip: false,
            tag: None,
        }
    }
    /// Make this text a hit target reported back with `tag`.
    pub fn tag(mut self, t: Target) -> Self {
        self.tag = Some(t);
        self
    }
    pub fn size(mut self, s: f32) -> Self {
        self.size = s;
        self
    }
    pub fn color(mut self, c: Rgba) -> Self {
        self.color = c;
        self
    }
    pub fn family(mut self, f: Family) -> Self {
        self.family = f;
        self
    }
    pub fn tracking(mut self, t: f32) -> Self {
        self.tracking = t;
        self
    }
    pub fn halign(mut self, a: HAlign) -> Self {
        self.halign = a;
        self
    }
    pub fn valign(mut self, a: Align) -> Self {
        self.valign = a;
        self
    }
}

#[derive(Clone)]
pub struct Row {
    pub children: Vec<Node>,
    pub gap: u32,
    pub align: Align,
}

impl Row {
    pub fn new() -> Self {
        Self { children: Vec::new(), gap: 0, align: Align::Center }
    }
    pub fn gap(mut self, g: u32) -> Self {
        self.gap = g;
        self
    }
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }
    pub fn child<N: Into<Node>>(mut self, n: N) -> Self {
        self.children.push(n.into());
        self
    }
    pub fn spacer(self) -> Self {
        self.child(Node::Spacer)
    }
}

#[derive(Clone)]
pub struct Column {
    pub children: Vec<Node>,
    pub gap: u32,
    pub align: Align,
}

impl Column {
    pub fn new() -> Self {
        Self { children: Vec::new(), gap: 0, align: Align::Start }
    }
    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }
    pub fn child<N: Into<Node>>(mut self, n: N) -> Self {
        self.children.push(n.into());
        self
    }
}

#[derive(Clone)]
pub struct Stack {
    pub children: Vec<Node>,
}

impl Stack {
    pub fn new() -> Self {
        Self { children: Vec::new() }
    }
    pub fn child<N: Into<Node>>(mut self, n: N) -> Self {
        self.children.push(n.into());
        self
    }
}

#[derive(Clone)]
pub struct Pad {
    pub insets: Insets,
    pub child: Box<Node>,
}

impl Pad {
    pub fn new<N: Into<Node>>(child: N) -> Self {
        Self { insets: Insets::default(), child: Box::new(child.into()) }
    }
}

// Conversions: builders -> Node, so `.child(builder)` works and `.build()` is
// unnecessary.
impl From<Panel> for Node {
    fn from(v: Panel) -> Self {
        Node::Panel(v)
    }
}
impl From<Notch> for Node {
    fn from(v: Notch) -> Self {
        Node::Notch(v)
    }
}
impl From<Text> for Node {
    fn from(v: Text) -> Self {
        Node::Text(v)
    }
}
impl From<Row> for Node {
    fn from(v: Row) -> Self {
        Node::Row(v)
    }
}
impl From<Column> for Node {
    fn from(v: Column) -> Self {
        Node::Column(v)
    }
}
impl From<Stack> for Node {
    fn from(v: Stack) -> Self {
        Node::Stack(v)
    }
}
impl From<Pad> for Node {
    fn from(v: Pad) -> Self {
        Node::Pad(v)
    }
}
