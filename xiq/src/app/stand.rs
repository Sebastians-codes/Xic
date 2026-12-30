//! Where the launcher, the wallpaper picker, xlip and the soundboard stand on the screen, as
//! chosen in Settings → Launcher & pickers: each comes out of an edge of the screen or
//! floats a little off it, is a card in the middle, or takes the whole screen.
//! A [`Stand`] is one of them for a body of a certain size: its surface, its
//! shape as it unrolls, and what of it takes the pointer.

use std::path::PathBuf;

use super::*;
use crate::config::Look;
use crate::services::arrival::Arrival;
use crate::ui::render::deco;
use crate::ui::scene::Item;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::ZwlrLayerSurfaceV1;

/// How they flare into the edge, and how round they are.
pub const FLARE: u32 = 12;
const ROUND: f32 = 18.0;
/// How far one that floats is off its edge.
const OFF: u32 = 14;
/// What one at a side leaves of the screen above and below it.
const ASIDE: u32 = 48;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Bottom,
    Top,
    Middle,
    Left,
    Right,
    Full,
}

impl Place {
    pub const ALL: [Place; 6] = [Place::Bottom, Place::Top, Place::Middle, Place::Left, Place::Right, Place::Full];

    fn key(self) -> &'static str {
        ["bottom", "top", "middle", "left", "right", "full"][self as usize]
    }

    pub fn aside(self) -> bool {
        matches!(self, Place::Left | Place::Right)
    }

    /// How high a panel there is that is as high as it can be.
    pub fn tall(self, screen_h: u32) -> u32 {
        if self == Place::Full { screen_h } else { screen_h.saturating_sub(2 * ASIDE) }
    }

    /// The edge it comes out of.
    pub fn edge(self) -> Option<dock::Edge> {
        match self {
            Place::Bottom => Some(dock::Edge::Bottom),
            Place::Top => Some(dock::Edge::Top),
            Place::Left => Some(dock::Edge::Left),
            Place::Right => Some(dock::Edge::Right),
            Place::Middle | Place::Full => None,
        }
    }
}

/// Where one of them is: its place, and whether it floats off the edge there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    pub place: Place,
    pub off: bool,
}

impl From<Place> for Spot {
    fn from(place: Place) -> Self {
        Self { place, off: false }
    }
}

/// A panel's body and the surface it is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub spot: Spot,
    /// The body's size, all of it out.
    pub w: u32,
    pub h: u32,
    /// Room around it for its shadow.
    margin: u32,
}

impl Stand {
    pub fn new(spot: impl Into<Spot>, w: u32, h: u32) -> Self {
        Self { spot: spot.into(), w, h, margin: if N::shadows() { deco::SHADOW_MARGIN } else { 0 } }
    }

    /// Between the body and the surface's end on its left, top, right and
    /// bottom.
    fn around(&self) -> [u32; 4] {
        // (Beside its edge it flares, and there is no shadow behind that.)
        let (beside, edge) = (FLARE + self.margin, if self.spot.off { OFF } else { 0 });
        match self.spot.place {
            Place::Bottom => [beside, self.margin, beside, edge],
            Place::Top => [beside, edge, beside, self.margin],
            Place::Left => [edge, beside, self.margin, beside],
            Place::Right => [self.margin, beside, edge, beside],
            Place::Middle => [beside, self.margin, beside, self.margin],
            Place::Full => [0; 4],
        }
    }

    /// The body on its surface.
    pub fn body(&self) -> Rect {
        let [x, y, ..] = self.around();
        Rect::new(x, y, self.w, self.h)
    }

    pub fn surface(&self) -> (u32, u32) {
        let [l, t, r, b] = self.around();
        (l + self.w + r, t + self.h + b)
    }

    /// What shows of the body while it is `h` high and so much of it is
    /// unrolled (0 to 1): from its edge on, and what has none from its top.
    pub fn seen(&self, h: u32, ext: f32) -> Rect {
        let (body, h, ext) = (self.body(), h.min(self.h), ext.clamp(0.0, 1.0));
        let part = |all: u32| (all as f32 * ext).round() as u32;
        let base = if self.spot.place == Place::Bottom { body.bottom() - h } else { body.y };
        match self.spot.place {
            Place::Left => Rect::new(body.x, base, part(body.w), h),
            Place::Right => Rect::new(body.right() - part(body.w), base, part(body.w), h),
            Place::Bottom => Rect::new(body.x, body.bottom() - part(h), body.w, part(h)),
            _ => Rect::new(body.x, base, body.w, part(h)),
        }
    }

    /// The background of that.
    pub fn shape(&self, h: u32, ext: f32) -> Item {
        let (r, color) = (self.seen(h, ext), N::bar_bg());
        let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        let (fillet, radius) = (FLARE as f32, ROUND);
        let card = |radius| Item::Card { x, y, w, h, fillet: 0.0, top_radius: radius, radius, color };
        match self.spot.place {
            Place::Full => Item::Card { x, y, w: w + deco::PAST, h: h + deco::PAST, fillet: 0.0, top_radius: 0.0, radius: 0.0, color },
            Place::Middle => card(radius),
            _ if self.spot.off => card(radius),
            Place::Bottom => Item::Rise { x, bottom: y + h + deco::PAST, w, ext: h + deco::PAST, fillet, radius, color },
            Place::Top => Item::Droplet { x, y, w, ext: h, fillet, radius, color },
            Place::Left => Item::SideDrop { edge: x, top: y, h, ext: w, fillet, radius, color, left: true },
            Place::Right => Item::SideDrop { edge: x + w + deco::PAST, top: y, h, ext: w + deco::PAST, fillet, radius, color, left: false },
        }
    }

    /// How much of it is unrolled, and how strongly all of it shows, when it is
    /// `out` so far. One that is as large as the screen fades in, if surfaces
    /// `can` be faded: it has no edge to come from, and to unroll it would be to
    /// draw the whole screen again for every frame.
    pub fn comes(&self, out: f32, can: bool) -> (f32, f32) {
        if can && self.spot.place == Place::Full { (if out > 0.0 { 1.0 } else { 0.0 }, out) } else { (out, 1.0) }
    }

    /// Where it takes the pointer.
    pub fn input(&self, h: u32, ext: f32) -> Vec<[i32; 4]> {
        let r = self.seen(h, ext);
        vec![[r.x as i32, r.y as i32, r.w as i32, r.h as i32]]
    }

    /// Which of its sides lie on the screen's edge, and have no outline.
    pub fn open(&self) -> deco::Open {
        let (place, joined) = (self.spot.place, !self.spot.off);
        let at = |edge| place == Place::Full || joined && place == edge;
        deco::Open { top: at(Place::Top), right: at(Place::Right), bottom: at(Place::Bottom), left: at(Place::Left), ..deco::Open::NONE }
    }

    /// Where on a screen of that size its surface begins.
    pub fn origin(&self, screen: (i32, i32)) -> (i32, i32) {
        let (w, h) = self.surface();
        let (right, bottom) = (screen.0 - w as i32, screen.1 - h as i32);
        match self.spot.place {
            Place::Bottom => (right / 2, bottom),
            Place::Top => (right / 2, 0),
            Place::Left => (0, bottom / 2),
            Place::Right => (right, bottom / 2),
            Place::Middle | Place::Full => (right / 2, bottom / 2),
        }
    }

    /// Tells the compositor all of it: an unmapped surface has forgotten.
    pub fn put(&self, layer: &ZwlrLayerSurfaceV1, scale: f32) {
        layer.set_layer(Layer::Overlay);
        layer.set_anchor(match self.spot.place {
            Place::Bottom => Anchor::Bottom,
            Place::Top => Anchor::Top,
            Place::Left => Anchor::Left,
            Place::Right => Anchor::Right,
            Place::Middle | Place::Full => Anchor::empty(),
        });
        layer.set_exclusive_zone(-1); // on the edge itself, whatever is reserved there
        let (w, h) = self.surface();
        layer.set_size(up(w, scale), up(h, scale));
    }
}

/// How the launcher shows the apps until something is typed: what is found then
/// is always a list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Apps {
    #[default]
    List,
    /// Their icons, with their names under them.
    Icons,
    /// Two rows or more side by side, each with a large icon.
    Tiles,
    /// Not at all: there is only the field to type in.
    Search,
}

impl Look for Apps {
    const ALL: &'static [Self] = &[Apps::List, Apps::Icons, Apps::Tiles, Apps::Search];

    fn name(self) -> &'static str {
        ["List", "Icons", "Tiles", "Search only"][self as usize]
    }
}

/// How the picker shows the wallpapers. At a side of the screen all but the
/// grid are on a drum that turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Walls {
    /// Slim slices, of which the chosen one opens up.
    #[default]
    Slices,
    Grid,
    /// A low strip of small ones.
    Film,
    /// Standing cards that turn to the chosen one.
    Flow,
    /// On a turntable.
    Ring,
    /// Held as a hand of cards.
    Fan,
    /// Round ones, larger where the chosen one is.
    Bubbles,
    /// A pile, of which the top one is dealt.
    Deck,
    /// On the wall of a tunnel you fly through.
    Tunnel,
    /// On the arms of a disc that turns.
    Galaxy,
    /// On a ball.
    Globe,
    /// On a high wall that bends around you.
    Wall,
    /// On stairs around an upright line.
    Spiral,
    /// One on slats that turn over, and a row of small ones.
    Billboard,
}

impl Look for Walls {
    const ALL: &'static [Self] = &[
        Walls::Tunnel,
        Walls::Galaxy,
        Walls::Globe,
        Walls::Wall,
        Walls::Spiral,
        Walls::Billboard,
        Walls::Slices,
        Walls::Flow,
        Walls::Ring,
        Walls::Fan,
        Walls::Deck,
        Walls::Bubbles,
        Walls::Film,
        Walls::Grid,
    ];

    fn name(self) -> &'static str {
        ["Slices", "Grid", "Filmstrip", "Cover flow", "Ring", "Fan", "Bubbles", "Deck", "Tunnel", "Galaxy", "Globe", "Video wall", "Spiral", "Billboard"][self as usize]
    }
}

/// How xlip shows the clips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clips {
    #[default]
    Pictures,
    Small,
    Large,
    /// A line for each.
    List,
}

impl Look for Clips {
    const ALL: &'static [Self] = &[Clips::Pictures, Clips::Small, Clips::Large, Clips::List];

    fn name(self) -> &'static str {
        ["Pictures", "Small pictures", "Large pictures", "List"][self as usize]
    }
}

/// The panels there are such choices for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Launcher,
    Picker,
    Xlip,
    Xsboard,
}

impl Which {
    pub const ALL: [Which; 4] = [Which::Launcher, Which::Picker, Which::Xlip, Which::Xsboard];

    fn key(self) -> &'static str {
        ["launcher", "picker", "xlip", "xsboard"][self as usize]
    }
}

/// What is chosen for these panels, for all monitors (`panels.json`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panels {
    /// Where each is, in the order of [`Which::ALL`].
    pub spots: [Spot; 4],
    pub apps: Apps,
    /// How many of its rows the launcher shows at most.
    pub rows: usize,
    /// It has the icons to lock and to end the session.
    pub power: bool,
    pub walls: Walls,
    /// How a wallpaper comes to the screen.
    pub arrival: Arrival,
    pub clips: Clips,
    /// What is on the left in xlip is on the right, and the other way round.
    pub mirrored: bool,
}

pub const ROWS: [usize; 4] = [6, 8, 10, 12];

impl Default for Panels {
    fn default() -> Self {
        // (The launcher in the middle, the others from below.)
        let mut spots = [Spot::default(); 4];
        spots[Which::Launcher as usize] = Place::Middle.into();
        Self { spots, apps: Apps::List, rows: crate::launcher::MAX_ROWS, power: false, walls: Walls::Slices, arrival: Arrival::Surprise, clips: Clips::Pictures, mirrored: false }
    }
}

impl Panels {
    pub fn spot(&self, which: Which) -> Spot {
        self.spots[which as usize]
    }

    pub fn place(&self, which: Which) -> Place {
        self.spot(which).place
    }

    fn read(v: &serde_json::Value) -> Self {
        let usual = Self::default();
        let spot = |which: Which| {
            let (at, usual) = (&v[which.key()], usual.spot(which));
            Spot { place: Place::ALL.into_iter().find(|p| at["place"] == p.key()).unwrap_or(usual.place), off: at["off"].as_bool().unwrap_or(usual.off) }
        };
        Self {
            spots: Which::ALL.map(spot),
            apps: Apps::read(&v["apps"]),
            rows: v["rows"].as_u64().map(|r| r as usize).filter(|r| ROWS.contains(r)).unwrap_or(usual.rows),
            power: v["power"].as_bool().unwrap_or(usual.power),
            walls: Walls::read(&v["walls"]),
            arrival: Arrival::read(&v["arrival"]),
            clips: Clips::read(&v["clips"]),
            mirrored: v["mirrored"].as_bool().unwrap_or(usual.mirrored),
        }
    }

    fn kept(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "apps": self.apps.name(),
            "rows": self.rows,
            "power": self.power,
            "walls": self.walls.name(),
            "arrival": self.arrival.name(),
            "clips": self.clips.name(),
            "mirrored": self.mirrored,
        });
        for which in Which::ALL {
            let spot = self.spot(which);
            v[which.key()] = serde_json::json!({"place": spot.place.key(), "off": spot.off});
        }
        v
    }

    fn file() -> Option<PathBuf> {
        crate::services::state::file("panels.json")
    }

    pub fn load() -> Self {
        let text = Self::file().and_then(|f| std::fs::read_to_string(f).ok());
        Self::read(&text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    pub fn save(&self) {
        let Some(path) = Self::file() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let new = path.with_extension("json.tmp");
        if std::fs::write(&new, self.kept().to_string()).is_ok() {
            let _ = std::fs::rename(new, path);
        }
    }
}

impl Place {
    /// What comes out of that edge.
    pub fn by(edge: dock::Edge) -> Place {
        match edge {
            dock::Edge::Bottom => Place::Bottom,
            dock::Edge::Top => Place::Top,
            dock::Edge::Left => Place::Left,
            dock::Edge::Right => Place::Right,
        }
    }
}

impl AppState {
    /// Whether one of these panels is out at that edge of monitor `i`, or on
    /// its way: the bar or the dock there makes room for it.
    pub(super) fn panel_at(&self, i: usize, place: Place) -> bool {
        let launcher = self.l_out == Some(i) && (self.launcher.open || self.l_ext.value() > 0.001);
        let at = |which| {
            let its = self.panels.place(which);
            its == place || its == Place::Full
        };
        launcher && at(Which::Launcher)
            || at(Which::Picker) && self.carousel.as_ref().is_some_and(|c| c.out == i)
            || at(Which::Xlip) && self.xlip.on(i)
            || at(Which::Xsboard) && self.xsboard.out() == Some(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spots() -> impl Iterator<Item = Spot> {
        Place::ALL.into_iter().flat_map(|place| [false, true].map(|off| Spot { place, off }))
    }

    #[test]
    fn a_panel_unrolls_from_where_it_stands() {
        for spot in spots() {
            let s = Stand::new(spot, 800, 500);
            let ((w, h), body) = (s.surface(), s.body());
            assert!(body.right() <= w && body.bottom() <= h, "{spot:?}");
            assert_eq!((s.seen(500, 1.0), s.seen(9000, 7.0)), (body, body), "{spot:?}");
            let half = s.seen(500, 0.5);
            assert_eq!(Rect::intersect(half, body), half);
            // On its edge from the first moment.
            match spot.place {
                Place::Bottom => assert_eq!((half.bottom(), half.h), (body.bottom(), 250)),
                Place::Left => assert_eq!((half.x, half.w, half.h), (body.x, 400, 500)),
                Place::Right => assert_eq!((half.right(), half.w, half.h), (body.right(), 400, 500)),
                _ => assert_eq!((half.y, half.h), (body.y, 250)),
            }
            let [x, y, w, h] = s.input(500, 0.5)[0];
            assert_eq!((x as u32, y as u32, w as u32, h as u32), (half.x, half.y, half.w, half.h));
        }
    }

    /// Whatever size it is drawn at, its last pixels at the screen's edge are
    /// as those further in: no line, and nothing thinner.
    #[test]
    fn a_panel_runs_into_its_edge_at_any_size() {
        use crate::app::up;
        use crate::config::border::Line;
        use crate::ui::render::deco::{Cache, Deco};
        use crate::ui::render::fb::Buf;
        let fonts = crate::widgets::tests::fonts();
        let deco = Deco { line: Some(Line { from: [255; 4], to: [255; 4], width: 2.0 }), ..Default::default() };
        for (place, scale, more) in [Place::Bottom, Place::Right, Place::Full].into_iter().flat_map(|p| [1.0f32, 1.1, 1.25, 1.5, 1.75].map(|s| (p, s))).flat_map(|(p, s)| (0..4).map(move |m| (p, s, m))) {
            let s = Stand::new(place, 200 + more, 160 + more);
            let (w, h) = (up(s.surface().0, scale), up(s.surface().1, scale));
            let mut px = vec![0u32; (w * h) as usize];
            let mut b = Buf::new(&mut px, w, h, w).with_scale(scale);
            let (shape, mut cache) = ([s.shape(s.h, 1.0)], Cache::default());
            cache.under(&mut b, &shape, deco, s.open(), &fonts);
            crate::ui::scene::CpuRenderer::new(&fonts).render(&shape, &mut b);
            cache.over(&mut b, deco);
            let at = |x: u32, y: u32| px[(y * w + x) as usize];
            let inside = at(w / 2, h / 2);
            assert!(inside != 0);
            if place != Place::Right {
                assert_eq!([1, 2, 3].map(|n| at(w / 2, h - n)), [inside; 3], "{place:?} at {scale}, {more} more: bottom");
            }
            if place != Place::Bottom {
                assert_eq!([1, 2, 3].map(|n| at(w - n, h / 2)), [inside; 3], "{place:?} at {scale}, {more} more: right");
            }
        }
    }

    /// The one over the whole screen is there at once, and all of it fades.
    #[test]
    fn a_panel_over_the_whole_screen_fades_and_the_others_unroll() {
        for spot in spots() {
            let s = Stand::new(spot, 800, 500);
            assert_eq!(s.comes(0.4, false), (0.4, 1.0), "{spot:?}: nothing can be faded");
            let faded = if spot.place == Place::Full { (1.0, 0.4) } else { (0.4, 1.0) };
            assert_eq!(s.comes(0.4, true), faded, "{spot:?}");
            assert_eq!((s.comes(0.0, true).0, s.comes(1.0, true)), (0.0, (1.0, 1.0)), "{spot:?}");
        }
    }

    /// As it has fewer results, what is there stays where it is.
    #[test]
    fn a_lower_one_keeps_to_its_edge() {
        let at = |place| Stand::new(place, 800, 500).seen(200, 1.0);
        assert_eq!(at(Place::Bottom).bottom(), Stand::new(Place::Bottom, 800, 500).body().bottom());
        for place in [Place::Top, Place::Middle] {
            assert_eq!(at(place).y, Stand::new(place, 800, 500).body().y);
        }
    }

    #[test]
    fn a_panel_is_in_the_middle_of_its_edge_or_a_little_off_it() {
        for spot in spots().filter(|s| s.place != Place::Full) {
            let s = Stand::new(spot, 800, 500);
            let (at, body) = (s.origin((1920, 1080)), s.body());
            let (x, y) = (at.0 + body.x as i32, at.1 + body.y as i32);
            let (left, top) = (x, y);
            let (right, bottom) = (1920 - x - 800, 1080 - y - 500);
            let gap = if spot.off { OFF as i32 } else { 0 };
            match spot.place {
                Place::Bottom => assert_eq!((bottom, left), (gap, right)),
                Place::Top => assert_eq!((top, left), (gap, right)),
                Place::Left => assert_eq!((left, top), (gap, bottom)),
                Place::Right => assert_eq!((right, top), (gap, bottom)),
                _ => assert_eq!((left, top), (right, bottom)),
            }
        }
        let whole = Stand::new(Place::Full, 1920, 1080);
        assert_eq!((whole.surface(), whole.origin((1920, 1080))), ((1920, 1080), (0, 0)));
    }

    #[test]
    fn what_is_chosen_is_kept_and_nonsense_is_as_usual() {
        let spot = |place, off| Spot { place, off };
        let p = Panels { spots: [spot(Place::Middle, true), spot(Place::Full, false), spot(Place::Left, true), spot(Place::Top, false)], apps: Apps::Search, rows: 8, power: true, walls: Walls::Ring, arrival: Arrival::Burn, clips: Clips::List, mirrored: true };
        assert_eq!(Panels::read(&p.kept()), p);
        assert_eq!(Panels::read(&serde_json::Value::Null), Panels::default());
        let odd = serde_json::json!({"launcher": "left", "picker": {"place": 3}, "rows": 4000, "apps": 3, "walls": "Tapestry"});
        assert_eq!(Panels::read(&odd), Panels::default());
        let places = Which::ALL.map(|w| Panels::default().place(w));
        assert_eq!(places, [Place::Middle, Place::Bottom, Place::Bottom, Place::Bottom]);
    }
}
