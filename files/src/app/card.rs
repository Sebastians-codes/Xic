//! The card beside a dot of the disk use graph that is rested on: its name, size, share and
//! date, and the preview of a file or what a folder holds. It takes no press and no key.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Id, Overlay, OverlayKind, Picture, Ui, View, Widget};
use qxtui::render::frame::BoxStyle;
use qxtui::render::text::ellipsize;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::pictures::{Format, Still};
use qxtui::{Rect, Size};

use super::folder_art::{self, Pose, Tones};
use super::image::Image;
use super::peek::{self, Look, Wish};
use super::{Files, format, views};
use crate::preview::Preview;
use crate::settings::FolderPictures;
use crate::usage::{Rested, UsageView};

/// Its size, frame and all, where the screen has it.
const WIDTH: i32 = 44;
const FILE_HEIGHT: i32 = 18;
/// The cells of a folder's picture.
const ART: Size = Size::new(13, 5);

pub struct Card {
    pub(super) rested: Rested,
    pub(super) path: PathBuf,
    date: Option<String>,
    /// What a folder's picture is made of.
    of: Option<Folder>,
    photos: Vec<Image>,
    picture: Option<Picture>,
}

struct Folder {
    wish: Wish,
    look: Look,
}

/// What its job finds on the disk.
struct Read {
    date: Option<String>,
    photos: Vec<Image>,
    drawn: Option<Image>,
}

/// Where a box of `want` cells goes by `dot` without lying on it: to its right, else to its
/// left, else under or over it, else wherever there is most room, made smaller.
fn beside(dot: Rect, clear: &[Rect], want: Size, screen: Rect) -> Rect {
    let [right, left] = [screen.right() - dot.right(), dot.x - screen.x];
    let [under, over] = [screen.bottom() - dot.bottom(), dot.y - screen.y];
    let level = |h: i32| (dot.y + (dot.h - h) / 2).min(screen.bottom() - h).max(screen.y);
    let centred = |w: i32| (dot.x + (dot.w - w) / 2).min(screen.right() - w).max(screen.x);
    let (w, h) = (want.w.min(screen.w), want.h.min(screen.h));
    // how much of the box each side has room for
    let sides = [right * h, left * h, under * w, over * w];
    let fits = [right >= w, left >= w, under >= h, over >= h];
    let side = fits.iter().position(|&fits| fits).unwrap_or_else(|| {
        let area = |at: &usize| sides[*at];
        (0..4).max_by_key(area).unwrap_or(0)
    });
    let (w, h) = match side {
        0 => (w.min(right), h),
        1 => (w.min(left), h),
        2 => (w, h.min(under)),
        _ => (w, h.min(over)),
    };
    let placed = |side: usize, w: i32, h: i32| match side {
        0 => Rect::new(dot.right(), level(h), w, h),
        1 => Rect::new(dot.x - w, level(h), w, h),
        2 => Rect::new(centred(w), dot.bottom(), w, h),
        _ => Rect::new(centred(w), dot.y - h, w, h),
    };
    let free = |at: &Rect| clear.iter().all(|seen| at.intersect(*seen).is_empty());
    let plain = placed(side, w, h);
    if free(&plain) {
        return plain;
    }
    // moved along or away from the dot as little as leaves them seen, on a side with room for
    // the whole box; a cell is about twice as tall as wide
    let (w, h) = (want.w.min(screen.w), want.h.min(screen.h));
    let mut best: Option<(i32, Rect)> = None;
    for side in (0..4).filter(|&side| fits[side]) {
        let base = placed(side, w, h);
        let xs = clear.iter().flat_map(|seen| [seen.right(), seen.x - w]).chain([base.x]);
        for x in xs {
            let ys = clear.iter().flat_map(|seen| [seen.bottom(), seen.y - h]).chain([base.y]);
            for y in ys {
                let at = Rect::new(x, y, w, h);
                let beside = [x >= dot.right(), x + w <= dot.x, y >= dot.bottom(), y + h <= dot.y];
                if !beside[side] || at.intersect(screen) != at || !free(&at) {
                    continue;
                }
                let cost = (x - base.x).abs() + 2 * (y - base.y).abs();
                if best.is_none_or(|(least, _)| cost < least) {
                    best = Some((cost, at));
                }
            }
        }
    }
    match (best, clear) {
        (Some((_, at)), _) => at,
        // the last of them is given up first
        (None, [first, _, ..]) => beside(dot, std::slice::from_ref(first), want, screen),
        // no room beside the two: the box is made smaller, clear of both
        (None, [frame]) if !frame.is_empty() => beside(around(dot, *frame), &[], want, screen),
        (None, _) => plain,
    }
}

fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// The line around the box, written as text: an overlay has its surface already where the
/// terminal draws one, and [`Canvas::frame`] would lay a second inside it.
fn edge(canvas: &mut Canvas<'_>, b: Rect) {
    if b.w < 2 || b.h < 2 {
        return;
    }
    let (line, fg) = (BoxStyle::ROUNDED, canvas.theme().border);
    let (right, bottom) = (b.right() - 1, b.bottom() - 1);
    for y in [b.y, bottom] {
        canvas.hline(b.x + 1, y, b.w - 2, fg, line.horizontal);
    }
    for x in [b.x, right] {
        canvas.vline(x, b.y + 1, b.h - 2, fg, line.vertical);
    }
    let style = TextStyle { fg, ..TextStyle::default() };
    let corners = [
        (b.x, b.y, line.top_left),
        (right, b.y, line.top_right),
        (b.x, bottom, line.bottom_left),
        (right, bottom, line.bottom_right),
    ];
    for (x, y, corner) in corners {
        canvas.text(x, y, corner.encode_utf8(&mut [0; 4]), style);
    }
}

impl Card {
    pub(super) fn new(app: &Files, ui: &Ui<Files>, rested: Rested, path: PathBuf) -> Self {
        let of = rested.folder.then(|| {
            let cell = ui.cell_pixels();
            let cell = if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) };
            let size = Size::new(ART.w * cell.w, ART.h * cell.h);
            let shown = if app.settings.thumbnails {
                app.settings.folder_pictures
            } else {
                FolderPictures::Never
            };
            let wish = Wish {
                size: folder_art::photo_size(size.w, size.h),
                hidden: app.hidden,
                limit: u64::from(app.settings.thumbnail_limit).saturating_mul(1_000_000),
                shown,
            };
            let known = app.known.get(&path).copied();
            let tones = Tones::of(app.folder_accent, ui.theme(), 0.0);
            let step = views::STEPS as u8;
            Folder { wish, look: Look { known, size, tones, step, open: 0, pale: false } }
        });
        Self { rested, path, date: None, of, photos: Vec::new(), picture: None }
    }

    #[cfg(test)]
    pub(super) fn dot(&self) -> Rect {
        self.rested.at
    }

    /// The cells of the frame of the dot's name, and those of the card on `screen`.
    #[cfg(test)]
    pub(super) fn frame_and_box(&self, screen: Rect) -> (Rect, Rect) {
        (self.rested.clear[0], self.rect(screen))
    }

    pub(super) fn is_file(&self) -> bool {
        !self.rested.folder
    }

    /// The rows inside the frame that are over the preview or the folder's picture.
    const HEAD: i32 = 3;

    fn want(&self) -> Size {
        let height = if self.rested.folder {
            let more = i32::from(self.rested.more > 0);
            Self::HEAD + ART.h + 1 + self.rested.inside.len() as i32 + more + 2
        } else {
            FILE_HEIGHT
        };
        let name = width::of_text(&self.rested.name) + 4;
        Size::new(name.clamp(WIDTH, WIDTH + 20), height)
    }

    fn rect(&self, screen: Rect) -> Rect {
        beside(self.rested.at, &self.rested.clear, self.want(), screen)
    }
}

impl Widget<Files> for Card {
    type Event = ();

    fn overlay(&self) -> Overlay {
        // one that unfolded from dot to dot would flicker
        Overlay { kind: OverlayKind::Hint, animates: false, ..Overlay::default() }
    }

    fn overlay_box(&self, _cx: &View<'_, Files>, screen: Rect) -> Option<Rect> {
        Some(self.rect(screen))
    }

    fn body_rect(&self, _cx: &View<'_, Files>, screen: Rect) -> Option<Rect> {
        let b = self.rect(screen);
        Some(Rect::new(
            b.x + 1,
            b.y + 1 + Self::HEAD,
            (b.w - 2).max(0),
            (b.h - 2 - Self::HEAD).max(0),
        ))
    }

    fn hit_test(&self, _cx: &View<'_, Files>, _x: i32, _y: i32) -> bool {
        false
    }

    fn mounted(&mut self, cx: &mut Cx<'_, Files, ()>) {
        let path = self.path.clone();
        let of = self.of.as_ref().map(|of| (of.wish, of.look));
        let (thumbs, types) = (cx.app.thumbs.clone(), cx.app.types.clone());
        let drawn = cx.ui.cell_pixels().w > 0;
        cx.ui.spawn(move |cancel| {
            let found = path.symlink_metadata().ok().and_then(|found| found.modified().ok());
            let date = found.map(|time| format::date(time, SystemTime::now()));
            let photos = of.map_or_else(Vec::new, |(wish, _)| {
                peek::photos(&path, wish, &thumbs, &types, cancel)
            });
            let drawn = of.filter(|_| drawn).map(|(_, look)| look.draw(&photos));
            Box::new(Read { date, photos, drawn })
        });
    }

    fn received(&mut self, cx: &mut Cx<'_, Files, ()>, what: Box<dyn Any + Send>) {
        match what.downcast::<Read>() {
            Ok(read) => {
                (self.date, self.photos) = (read.date, read.photos);
                if let (Some(image), Some(of)) = (read.drawn, &self.of) {
                    let still = Still::pixels(of.look.size, Format::Rgba, image.rgba);
                    let cells = views::folder_covers(of.look.size, cx.ui.cell_pixels());
                    cx.ui.picture_then(still, cells, |picture| Box::new(picture));
                }
            }
            Err(what) => self.picture = what.downcast::<Picture>().ok().map(|picture| *picture),
        }
        cx.ui.repaint();
    }

    fn paint(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, dim, panel) = (theme.text, theme.dim, theme.panel_bg);
        let b = self.rect(cx.rect());
        canvas.fill_rect(b, panel);
        edge(canvas, b);
        let style = |fg, bold| TextStyle { fg, bg: panel, bold };
        let (x, room) = (b.x + 2, (b.w - 4).max(0));
        let rested = &self.rested;
        canvas.text(x, b.y + 1, &ellipsize(&rested.name, room), style(text, true));
        let mut said = format!("{} · {}", rested.size, rested.share);
        if let Some(date) = &self.date {
            said.push_str(" · ");
            said.push_str(date);
        }
        canvas.text(x, b.y + 2, &ellipsize(&said, room), style(dim, false));
        let Some(of) = &self.of else { return };
        let art = Rect::new(b.x + (b.w - ART.w) / 2, b.y + 1 + Self::HEAD, ART.w, ART.h);
        let bottom = b.bottom() - 1;
        if art.bottom() <= bottom {
            match &self.picture {
                Some(picture) if canvas.has_shapes() => {
                    canvas.picture(art, picture.id(), canvas.bounds(), panel);
                }
                _ => {
                    let pose = (Pose::REST, false);
                    folder_art::blocks(canvas, art, of.look.known, &self.photos, pose, panel);
                }
            }
        }
        let mut y = art.bottom() + 1;
        for (name, size) in &rested.inside {
            if y >= bottom {
                return;
            }
            let after = width::of_text(size);
            canvas.text(x, y, &ellipsize(name, (room - after - 2).max(0)), style(text, false));
            canvas.text(x + room - after, y, size, style(dim, false));
            y += 1;
        }
        if rested.more > 0 && y < bottom {
            canvas.text(x, y, &format!("and {} more", rested.more), style(dim, false));
        }
    }
}

impl Files {
    /// Shows, moves or takes away the card of the graph in `view`. There is one card at a
    /// time; a graph whose card gave way to another's doesn't bring it back while it rests.
    pub(super) fn show_card(
        &mut self,
        ui: &mut Ui<Self>,
        view: Id<UsageView>,
        rested: Option<(PathBuf, Rested)>,
    ) {
        let Some(usage) = self.usage_of(view) else { return };
        let Some((path, rested)) = rested else {
            usage.close_card(ui);
            usage.carded = None;
            return;
        };
        if usage.carded.as_ref() == Some(&path) {
            if let Some(card) = usage.card.and_then(|card| ui.get_mut(card)) {
                card.rested = rested;
                ui.invalidate_all();
            }
            return;
        }
        self.usages().for_each(|usage| usage.close_card(ui));
        let card = Card::new(self, ui, rested, path.clone());
        let file = card.is_file();
        let card = ui.with(self, view, |_, cx| cx.ui.open(card));
        let Some(card) = card else { return };
        if file {
            self.fill_card(ui, card, &path);
        }
        if let Some(usage) = self.usage_of(view) {
            (usage.card, usage.carded) = (Some(card), Some(path));
        }
    }

    pub(super) fn let_go_cards(&mut self, ui: &mut Ui<Self>) {
        let views: Vec<_> = self.usages().map(|usage| usage.view).collect();
        for view in views {
            ui.with(self, view, |view, cx| view.let_go(cx));
        }
    }

    /// The preview the other views have of a file, silent and without a caption of its own.
    fn fill_card(&mut self, ui: &mut Ui<Self>, card: Id<Card>, path: &Path) {
        let mut preview = Preview::new(self.types.clone(), self.thumbs.clone());
        (preview.caption, preview.plays, preview.steps) = (false, false, false);
        let preview = ui.add(card, preview);
        ui.with(self, preview, |preview, cx| preview.show(cx, path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_lies_on_its_dot() {
        let screen = Rect::new(0, 0, 100, 30);
        let want = Size::new(44, 18);
        for (dot, at) in [
            (Rect::new(10, 10, 4, 2), Rect::new(14, 2, 44, 18)),
            (Rect::new(90, 0, 4, 2), Rect::new(46, 0, 44, 18)),
            (Rect::new(40, 2, 20, 2), Rect::new(28, 4, 44, 18)),
            (Rect::new(40, 26, 20, 4), Rect::new(28, 8, 44, 18)),
        ] {
            assert_eq!(beside(dot, &[], want, screen), at, "{dot:?}");
        }
        // the name above the dot and the line at the bottom stay seen where there is room
        let dot = Rect::new(42, 24, 5, 3);
        let clear = [Rect::new(40, 23, 8, 1), Rect::new(34, 29, 60, 1)];
        assert_eq!(beside(dot, &clear, want, screen), Rect::new(23, 5, 44, 18));
        // the frame of the name is never lain on, at the cost of the box's size
        let frame = Rect::new(30, 8, 30, 3);
        let dot = Rect::new(44, 13, 4, 2);
        for clear in [vec![frame], vec![frame, Rect::new(0, 29, 100, 1)]] {
            let at = beside(dot, &clear, Size::new(90, 28), screen);
            assert!(at.intersect(frame).is_empty() && at.intersect(dot).is_empty(), "{at:?}");
            assert!(!at.is_empty(), "{at:?}");
        }
        // and with no room anywhere else the box lies over them, not over the dot
        let narrow = Rect::new(0, 0, 44, 30);
        let low = beside(dot, &[Rect::default(), narrow], want, narrow);
        assert!(!low.is_empty() && low.intersect(dot).is_empty(), "{low:?}");
        let small = Rect::new(0, 0, 30, 12);
        for x in 0..26 {
            for y in 0..10 {
                let dot = Rect::new(x, y, 4, 2);
                let at = beside(dot, &[], want, small);
                assert!(!at.is_empty() && at.intersect(dot).is_empty(), "{dot:?} {at:?}");
                assert_eq!(at.intersect(small), at, "{dot:?}");
            }
        }
    }
}
