//! The folder as tiles with small pictures, in the sizes of [`GridSize`].

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use qxtui::core::canvas::{Canvas, Part, PartState};
use qxtui::core::theme::Theme;
use qxtui::core::{Graphics, Picture, Ui, View};
use qxtui::render::{Style, TextStyle, width};
use qxtui::terminal::pictures::{Colors, Format, Still};
use qxtui::{Color, Rect, Size};

use super::super::folder_art::{self, Pose, Tones};
use super::super::kind::Kind;
use super::super::paint::{calm_colors, ink, paler, row_colors, solid, target_colors};
use super::super::peek::{Look, Wish};
use super::{Files, Flow, Shape, Under, Wanted, pale};
use crate::app::Msg;
use crate::preview::Edge;
use crate::read::Entry;
use crate::settings::{Choice, FolderPictures, GridSize, Rows, Settings};

/// The steps a folder's pictures come up in.
pub const STEPS: f32 = 8.0;

/// Fewer tiles beside each other than this are no grid to speak of.
const FEWEST: i32 = 3;

/// The cells a tile's picture has; its name stands under it.
pub fn art(size: GridSize) -> Size {
    match size {
        GridSize::Tiny => Size::new(8, 3),
        GridSize::Small => Size::new(10, 4),
        GridSize::Medium => Size::new(13, 5),
        GridSize::Large => Size::new(20, 8),
        GridSize::Huge => Size::new(30, 12),
    }
}

/// The blank columns and rows after a tile.
pub fn gap(rows: Rows) -> Size {
    match rows {
        Rows::Tight => Size::new(0, 0),
        Rows::Normal => Size::new(1, 1),
        Rows::Roomy => Size::new(3, 2),
    }
}

/// From one tile to the next.
fn pitch(size: GridSize, rows: Rows) -> Size {
    let (art, gap) = (art(size), gap(rows));
    Size::new(art.w + 2 + gap.w, art.h + 1 + gap.h)
}

/// Tiles beside each other, the margin and the scrollbar's column left out.
fn across(size: GridSize, rows: Rows, width: i32) -> i32 {
    ((width - 2) / pitch(size, rows).w).max(1)
}

/// `size`, or the largest below it that still puts a few beside each other.
pub fn fitting(mut size: GridSize, width: i32) -> GridSize {
    while across(size, Rows::Normal, width) < FEWEST && stepped(size, -1) != size {
        size = stepped(size, -1);
    }
    size
}

/// The size `by` steps up or down from `size`.
fn stepped(size: GridSize, by: isize) -> GridSize {
    let sizes = GridSize::ALL;
    let at = sizes.iter().position(|one| one.0 == size).unwrap_or(0);
    sizes[at.saturating_add_signed(by).min(sizes.len() - 1)].0
}

/// The size to keep after a step from the one that shows in this width. None where the step would
/// show nothing new: what is kept stays, for a wider window.
pub fn resized(kept: GridSize, by: isize, width: i32) -> Option<GridSize> {
    let shown = fitting(kept, width);
    let next = stepped(shown, by);
    (fitting(next, width) != shown).then_some(next)
}

/// `name` in `room` columns: cut in the middle, the longer half its end, where the names of a
/// series differ.
pub fn middle(name: &str, room: i32) -> String {
    if width::of_text(name) <= room {
        return name.to_owned();
    }
    let kept = (room - 1).max(0);
    let mut left = kept * 2 / 3;
    let mut start = name.len();
    for (at, c) in name.char_indices().rev() {
        left -= width::of(c);
        if left < 0 {
            break;
        }
        start = at;
    }
    let tail = &name[start..];
    let mut left = kept - width::of_text(tail);
    let head: String = name
        .chars()
        .take_while(|&c| {
            left -= width::of(c);
            left >= 0
        })
        .collect();
    format!("{head}\u{2026}{tail}")
}

/// All of `name`, in lines of `room` columns.
fn wrapped(name: &str, room: i32) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut taken = 0;
    for c in name.chars() {
        let wide = width::of(c);
        if taken + wide > room && taken > 0 {
            lines.push(String::new());
            taken = 0;
        }
        if let Some(line) = lines.last_mut() {
            line.push(c);
        }
        taken += wide;
    }
    lines
}

pub fn flow(size: GridSize, rows: Rows, width: i32) -> Shape {
    let across = across(size, rows, width) as usize;
    Shape {
        head: 0,
        left: 1,
        pitch: pitch(size, rows),
        gap: gap(rows),
        across,
        heading: 1,
        sideways: None,
    }
}

/// Whether `entry` has a small picture made of it: the settings leave out large files, or all.
pub fn is_pictured(settings: &Settings, entry: &Entry<'_>) -> bool {
    let limit = u64::from(settings.thumbnail_limit).saturating_mul(1_000_000);
    settings.thumbnails
        && matches!(Kind::of(entry.kind, entry.name), Kind::Picture | Kind::Video | Kind::Pdf)
        && entry.facts.is_some_and(|facts| limit == 0 || facts.size <= limit)
}

/// Adds the pictures of the tiles that show to what is `wanted`.
pub fn want(app: &mut Files, size: GridSize, cell: Size, shown: Range<usize>, wanted: &mut Wanted) {
    let settings = &app.settings;
    if !settings.thumbnails {
        return;
    }
    let art = art(size);
    let edge = Edge::filling((art.w * cell.w).max(art.h * cell.h));
    let listing = app.listing();
    let pictures = shown.clone().filter_map(|at| {
        let entry = listing.entry(at).filter(|entry| is_pictured(settings, entry))?;
        let path = listing.shown.as_ref()?.path_of(&entry);
        Some((path, entry.facts?.modified.into()))
    });
    wanted.pictures.extend(pictures);
    wanted.edge = wanted.edge.max(Some(edge));
    want_peeks(app, size, cell, shown, wanted);
}

/// A tile's picture in pixels.
fn pixels(size: GridSize, cell: Size) -> Size {
    let cell = if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) };
    let art = art(size);
    Size::new(art.w * cell.w, art.h * cell.h)
}

/// How many cells a folder's picture of so many `pixels` covers.
pub fn folder_covers(pixels: Size, cell: Size) -> Size {
    let cell = if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) };
    Size::new(pixels.w / cell.w, pixels.h / cell.h)
}

/// How many cells a file's picture of so many `pixels` covers in a tile.
pub fn file_covers(pixels: Size, size: GridSize, cell: Size) -> Size {
    fitted(pixels, cell, art(size))
}

/// The folder at `at`, with where it is and when it last changed, once that is known.
fn folder_at(app: &Files, at: usize) -> Option<(PathBuf, Option<i64>)> {
    let listing = app.listing();
    let entry = listing.entry(at)?;
    if Kind::of(entry.kind, entry.name) != Kind::Folder {
        return None;
    }
    let path = listing.shown.as_ref()?.path_of(&entry);
    Some((path, entry.facts.map(|facts| facts.modified)))
}

/// Adds the folders that show, to be looked into.
fn want_peeks(
    app: &mut Files,
    size: GridSize,
    cell: Size,
    shown: Range<usize>,
    wanted: &mut Wanted,
) {
    let pixels = pixels(size, cell);
    let wish = Wish {
        size: folder_art::photo_size(pixels.w, pixels.h),
        hidden: app.hidden,
        limit: u64::from(app.settings.thumbnail_limit).saturating_mul(1_000_000),
        shown: app.settings.folder_pictures,
    };
    if wish.shown == FolderPictures::Never {
        app.peeks.forget();
        return;
    }
    let folders =
        shown.filter_map(|at| folder_at(app, at)).filter_map(|(path, time)| Some((path, time?)));
    wanted.folders.extend(folders);
    if wanted.wish.is_none_or(|other| other.size.w < wish.size.w) {
        wanted.wish = Some(wish);
    }
}

/// Has the pictures of the folders that show painted, those there are none of yet. A folder
/// with nothing inside is painted here, once for all of its kind. One among the `drawn` has been
/// seen to already, at another size.
pub fn draw_folders(
    app: &mut Files,
    ui: &mut Ui<Files>,
    size: GridSize,
    shown: Range<usize>,
    drawn: &mut HashSet<PathBuf>,
) {
    let pixels = pixels(size, ui.cell_pixels());
    for at in shown {
        let Some((path, _)) = folder_at(app, at) else { continue };
        let plain = look(app, ui.theme(), &path, pixels);
        let own = app.peeks.held.get(&path).is_some_and(|held| !held.photos.is_empty());
        // for a folder with something to show it stands in until that has been painted
        let plain = match own {
            true => Look {
                tones: Tones::of(app.folder_accent, ui.theme(), 0.0),
                open: 0,
                pale: false,
                ..plain
            },
            false => plain,
        };
        app.peeks.plain.entry(plain).or_insert_with(|| {
            let still = Still::pixels(plain.size, Format::Rgba, plain.draw(&[]).rgba);
            ui.picture_then(still, art(size), move |picture| Msg::Plain(plain, picture));
            None
        });
        if drawn.contains(&path) {
            continue;
        }
        let look = look(app, ui.theme(), &path, pixels);
        app.peeks.paint(&path, |rise| Look { step: (rise * STEPS).round() as u8, ..look });
        drawn.insert(path);
    }
}

/// How a folder with nothing inside would look now.
fn look(app: &Files, theme: &Theme, path: &Path, size: Size) -> Look {
    let open = (app.openness(path) * STEPS).round();
    let tones = Tones::of(app.folder_accent, theme, open / STEPS);
    let known = app.known.get(path).copied();
    Look { known, size, tones, step: 0, open: open as u8, pale: app.is_pale(path) }
}

/// Whether the entries `shown` have the pictures that only had to be fetched or painted.
pub fn has_pictures(app: &Files, shown: Range<usize>) -> bool {
    let drawn =
        |path: &PathBuf| match app.peeks.held.get(path) {
            Some(held) if !held.photos.is_empty() => held.is_painted(),
            _ => app.peeks.plain.iter().any(|(look, picture)| {
                picture.is_some() && look.known == app.known.get(path).copied()
            }),
        };
    !app.pictures.is_fetching()
        && !app.peeks.is_fetching()
        && shown.filter_map(|at| folder_at(app, at)).all(|(path, _)| drawn(&path))
}

/// The picture there is of a folder: its own, else that of all its kind.
fn sign<'a>(app: &'a Files, theme: &Theme, path: &Path, size: Size) -> Option<&'a Picture> {
    let own = app.peeks.held.get(path).filter(|held| !held.photos.is_empty());
    if let Some(picture) = own.and_then(|held| held.picture(size)) {
        return Some(picture);
    }
    let (look, plain) = (look(app, theme, path, size), &app.peeks.plain);
    // until the right one is there, the one most like it
    let like = || {
        let there =
            plain.iter().filter(|(one, picture)| one.known == look.known && picture.is_some());
        let nearest = there.min_by_key(|(one, _)| {
            (one.size != size, one.pale != look.pale, one.open.abs_diff(look.open))
        });
        nearest.and_then(|(_, picture)| picture.as_ref())
    };
    plain.get(&look).and_then(Option::as_ref).or_else(like)
}

/// The picture that each folder of the listing on the screen has for a sign.
#[cfg(test)]
pub fn signs<'a>(app: &'a Files, ui: &Ui<Files>) -> Vec<Option<&'a Picture>> {
    let seen = app.seen();
    let pane = ui.rect(app.panes.folder[usize::from(app.sides().right)]);
    let super::Mode::Grid(size) = super::mode(seen.view, Size::new(pane.w, pane.h), seen.depth)
    else {
        return Vec::new();
    };
    let size = pixels(size, ui.cell_pixels());
    let Some(shown) = &seen.listing.shown else { return Vec::new() };
    let entries = (0..seen.listing.len()).filter_map(|at| seen.listing.entry(at));
    let folders = entries.filter(|entry| Kind::of(entry.kind, entry.name) == Kind::Folder);
    folders.map(|entry| sign(app, ui.theme(), &shown.path_of(&entry), size)).collect()
}

/// A folder's tile: its own picture where shapes are drawn, else the same from blocks.
fn folder(
    (app, graphics): (&Files, Graphics),
    canvas: &mut Canvas<'_>,
    size: GridSize,
    area: Rect,
    path: &Path,
    ground: Color,
) {
    if canvas.has_shapes() && graphics.colors != Colors::None {
        let pixels = pixels(size, graphics.cell);
        if let Some(picture) = sign(app, canvas.theme(), path, pixels) {
            canvas.picture(area, picture.id(), canvas.bounds(), ground);
            return;
        }
    }
    let known = app.known.get(path).copied();
    let held = app.peeks.held.get(path).filter(|held| !held.photos.is_empty());
    let photos = held.map_or(&[][..], |held| &held.photos[..]);
    let rise = held.map_or(1.0, |held| held.rise);
    let pose = (Pose { rise, open: app.openness(path) }, app.is_pale(path));
    folder_art::blocks(canvas, area, known, photos, pose, ground);
}

pub fn paint(
    cx: &View<'_, Files>,
    canvas: &mut Canvas<'_>,
    size: GridSize,
    flow: &Flow,
    shown: Range<usize>,
    (under, whole_names): (Under, bool),
) {
    let theme = canvas.theme();
    let (listing, calm) = (cx.app.seen().listing, cx.app.seen().calm);
    let art = art(size);
    let mut whole = None;
    for at in shown.clone() {
        let Some(entry) = listing.entry(at) else { continue };
        let tile = flow.rect(at, listing.offset);
        let cursor = listing.cursor_row() == Some(at);
        let lit = listing.is_selected(at);
        let (into, hovered) = (under.into == Some(at), under.hover == Some(at));
        let pale = pale(cx.app, &entry);
        let (fg, mut bg) = row_colors(canvas, lit);
        // with shapes a row is marked by its frame and bar, which would cut into the picture
        if canvas.has_shapes() {
            bg = solid(theme).mix(theme.accent, if lit { 0.22 } else { 0.1 });
        }
        if calm && lit {
            bg = calm_colors(canvas).1;
        }
        if pale {
            bg = paler(theme, theme.panel_bg, bg);
        }
        if into {
            bg = target_colors(theme).1;
        }
        // the cursor alone is a line under the name: a ground would read as selected
        let marked = lit || hovered || into;
        if marked {
            // the ground says it: a row's bar at the left would cut into the picture
            let state = PartState { focus: !calm, hover: !lit, ..PartState::default() };
            canvas.part(Part::Row(bg), tile, state);
            canvas.fill_rect(tile, bg);
        }
        let ground = if marked { bg } else { theme.panel_bg };
        let area = Rect::new(tile.x + 1, tile.y, art.w, art.h);
        match listing.shown.as_ref().filter(|_| Kind::of(entry.kind, entry.name) == Kind::Folder) {
            Some(shown) => {
                folder((cx.app, cx.graphics()), canvas, size, area, &shown.path_of(&entry), ground)
            }
            None => picture(cx, canvas, area, &entry, (pale, ground)),
        }
        let text = match () {
            () if into => target_colors(theme).0,
            () if pale => theme.dim,
            () => fg,
        };
        let name = cx.app.name_of(&entry);
        let room = tile.w - 2;
        // the cursor's name is drawn whole, over its neighbours, so after all of them
        if cursor && !calm && whole_names {
            whole = Some((tile, wrapped(&name, room), text, ground, lit || into));
        } else {
            let y = tile.y + art.h;
            let (left, wide) = line(canvas, tile, y, &middle(&name, room), ink(text, ground));
            if into {
                canvas.style(left, y, wide, Style::BOLD);
            }
            if cursor && !calm {
                canvas.style(left, y, wide, Style::BOLD | Style::UNDERLINE);
            }
        }
    }
    if let Some((tile, lines, text, ground, lit)) = whole {
        let high = lines.len() as i32;
        // upwards where there is no room below
        let top = (tile.y + art.h).min(canvas.bounds().bottom() - high).max(tile.y);
        if high > 1 {
            canvas.fill_rect(Rect::new(tile.x, top, tile.w, high), ground);
        }
        for (y, said) in (top..).zip(&lines) {
            let (left, wide) = line(canvas, tile, y, said, ink(text, ground));
            let mark = if lit { Style::BOLD } else { Style::BOLD | Style::UNDERLINE };
            canvas.style(left, y, wide, mark);
        }
    }
}

/// Where a name of `wide` columns stands under a tile's picture, and how much of it.
fn centred(tile: Rect, wide: i32) -> (i32, i32) {
    let wide = wide.min(tile.w - 2);
    (tile.x + 1 + (tile.w - 2 - wide) / 2, wide)
}

/// The cells of a tile's row `y` that its picture has, or its name of `wide` columns.
pub fn held(size: GridSize, tile: Rect, wide: i32, y: i32) -> Range<i32> {
    let art = art(size);
    if y < tile.y + art.h {
        return tile.x + 1..tile.x + 1 + art.w;
    }
    let (left, wide) = centred(tile, wide);
    left..left + wide
}

/// Writes `said` centred under a tile's picture and says where it went.
fn line(canvas: &mut Canvas<'_>, tile: Rect, y: i32, said: &str, style: TextStyle) -> (i32, i32) {
    let (left, wide) = centred(tile, width::of_text(said));
    canvas.text_fit(left, y, tile.w - 2, said, style);
    (left, wide)
}

/// The largest tile picture that has room in so many cells.
pub fn sign_size(room: Size) -> Option<GridSize> {
    let fits = |size: &GridSize| art(*size).w <= room.w && art(*size).h <= room.h;
    [GridSize::Huge, GridSize::Large, GridSize::Medium, GridSize::Small].into_iter().find(fits)
}

/// The sign of one entry, as large as `room` takes it: where it went.
pub fn large_sign(
    on: (&Files, Graphics),
    canvas: &mut Canvas<'_>,
    (entry, path): (&Entry<'_>, &Path),
    room: Rect,
) -> Option<Rect> {
    let size = sign_size(Size::new(room.w, room.h))?;
    let art = art(size);
    let x = room.x + (room.w - art.w) / 2;
    let y = room.y + (room.h - art.h) / 2;
    let area = Rect::new(x, y, art.w, art.h);
    match Kind::of(entry.kind, entry.name) {
        Kind::Folder => folder(on, canvas, size, area, path, canvas.theme().panel_bg),
        kind => card(canvas, area, kind, entry.extension(), None),
    }
    Some(area)
}

fn picture(
    cx: &View<'_, Files>,
    canvas: &mut Canvas<'_>,
    area: Rect,
    entry: &Entry<'_>,
    (pale, ground): (bool, Color),
) {
    let theme = canvas.theme();
    let shown = cx.app.seen().listing.shown.as_ref();
    let path = shown.map(|shown| shown.path_of(entry));
    let graphics = cx.graphics();
    let made = path.and_then(|path| {
        let paler = cx.app.pales.of(&path).filter(|_| pale);
        paler.or_else(|| cx.app.pictures.of(&path))
    });
    if let Some((picture, size)) = made
        && graphics.colors != Colors::None
        && cx.app.settings.thumbnails
    {
        let cells = fitted(*size, graphics.cell, Size::new(area.w, area.h));
        let x = area.x + (area.w - cells.w) / 2;
        let y = area.y + (area.h - cells.h) / 2;
        let at = Rect::new(x, y, cells.w, cells.h);
        let under = if pale { ground } else { theme.panel_bg };
        canvas.picture(at, picture.id(), canvas.bounds(), under);
        return;
    }
    let kind = Kind::of(entry.kind, entry.name);
    card(canvas, area, kind, entry.extension(), pale.then_some(ground));
}

/// The page that stands where there is no picture, and says what the file is. It is pale on the
/// ground `on`.
fn card(canvas: &mut Canvas<'_>, area: Rect, kind: Kind, extension: &[u8], on: Option<Color>) {
    let theme = canvas.theme();
    let shown = |colour| on.map_or(colour, |ground| paler(theme, ground, colour));
    let (tint, page) = (shown(kind.colour(theme)), shown(theme.faint));
    let fill = |canvas: &mut Canvas<'_>, part: Rect, colour| {
        canvas.part(Part::Control(colour), part, PartState::default());
        canvas.fill_rect(part, colour);
    };
    let wide = (area.w * 7 / 13).max(5);
    let x = area.x + (area.w - wide) / 2;
    fill(canvas, Rect::new(x, area.y, wide, area.h), page);
    // an ending the card has no room for isn't said: the sign alone tells the kind
    let ending = String::from_utf8_lossy(extension).to_uppercase();
    let letters = width::of_text(&ending);
    let said = (1..wide).contains(&letters).then_some(ending);
    let middle = area.y + area.h / 2;
    // over the ending where the card has a row to spare, else in its place
    let sign = match &said {
        None => Some(middle),
        Some(_) => (area.h >= 3).then_some(middle - 1),
    };
    if let Some(y) = sign {
        let mark = Part::Mark { sign: kind.sign(), ink: tint, ground: page };
        // a sign is drawn in the middle of its cells, a character can only stand in one
        let room = 2 - wide % 2;
        let at = Rect::new(x + (wide - room) / 2, y, room, 1);
        canvas.part(mark, at, PartState::default());
        let under = said.as_ref().map_or(wide, |_| letters);
        canvas.text(x + (wide - under) / 2 + under / 2, y, kind.letter(), ink(tint, page));
    }
    if let Some(said) = said {
        let style = TextStyle { bold: true, ..ink(tint, page) };
        canvas.text_within(x, middle, wide, &said, style);
    }
}

/// The cells a picture of `size` pixels takes in a room of `most` cells, no larger than it is.
fn fitted(size: Size, cell: Size, most: Size) -> Size {
    let cell = if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) };
    let (width, height) = (f64::from(size.w.max(1)), f64::from(size.h.max(1)));
    let scale = (f64::from(most.w * cell.w) / width).min(f64::from(most.h * cell.h) / height);
    let scale = scale.min(1.0);
    let cells = |pixels: f64, cell: i32, most: i32| {
        ((pixels * scale / f64::from(cell)).round() as i32).clamp(1, most)
    };
    Size::new(cells(width, cell.w, most.w), cells(height, cell.h, most.h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_window_takes_smaller_tiles() {
        assert_eq!(fitting(GridSize::Huge, 200), GridSize::Huge);
        assert_eq!(fitting(GridSize::Huge, 80), GridSize::Large);
        assert_eq!(fitting(GridSize::Medium, 40), GridSize::Tiny);
        assert_eq!(fitting(GridSize::Medium, 10), GridSize::Tiny);
        assert_eq!(stepped(GridSize::Tiny, -1), GridSize::Tiny);
        assert_eq!(stepped(GridSize::Huge, 1), GridSize::Huge);
        assert_eq!(stepped(GridSize::Medium, 1), GridSize::Large);
    }

    #[test]
    fn a_step_that_shows_nothing_new_keeps_the_size() {
        // huge is kept, small shows: a step up must not make it medium for good
        assert_eq!(fitting(GridSize::Huge, 45), GridSize::Small);
        assert_eq!(resized(GridSize::Huge, 1, 45), None);
        assert_eq!(resized(GridSize::Huge, -1, 45), Some(GridSize::Tiny));
        assert_eq!(resized(GridSize::Small, 1, 200), Some(GridSize::Medium));
        assert_eq!(resized(GridSize::Huge, 1, 200), None);
    }

    #[test]
    fn a_long_name_keeps_its_end() {
        let name = "Screenshot_2026-12-30_at_13-01-00.jpg";
        assert_eq!(middle(name, 13), "Scre\u{2026}1-00.jpg");
        assert_eq!(middle("a.txt", 13), "a.txt");
        assert_eq!(wrapped(name, 13).concat(), name);
        assert!(wrapped(name, 13).iter().all(|line| width::of_text(line) <= 13));
        assert!(width::of_text(&middle("\u{6f22}\u{5b57}\u{6f22}\u{5b57}.png", 8)) <= 8);
    }

    #[test]
    fn a_click_between_tiles_is_on_none() {
        let flow = flow(GridSize::Medium, Rows::Normal, 50).lay([], 10);
        assert_eq!(flow.at(1, 0, 0,), Some(0));
        assert_eq!(flow.at(17, 0, 0,), Some(1));
        assert_eq!(flow.at(1, 7, 1,), Some(6));
        for (x, y) in [(0, 0), (16, 0), (1, 6), (49, 0), (1, -1)] {
            assert_eq!(flow.at(x, y, 0,), None, "{x} {y}");
        }
    }
}
