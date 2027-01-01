//! The folder as rows under sortable column heads.

use std::ops::Range;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use desk::shade;
use qxtui::core::View;
use qxtui::core::canvas::{Canvas, Part, PartState, Sign};
use qxtui::render::{Style, TextStyle, width};
use qxtui::{Color, Rect, Size};

use super::super::folder_art::holds;
use super::super::format;
use super::super::kind::Kind;
use super::super::model::Listing;
use super::super::paint::{self, calm_colors, ink, row_colors, target_colors};
use super::super::place_look;
use super::{Files, Flow, Shape, Spacing, Under, pale};
use crate::desktop::places::PlaceKind;
use crate::read::{Entry, Hit, Line, Sort};
use crate::settings::Rows;

pub fn flow(width: i32, spacing: Spacing) -> Shape {
    let Spacing { step, rows } = spacing;
    // the row of the column heads, and the rule under them where there is room to spare
    let head = if rows == Rows::Tight { 1 } else { 2 };
    let pitch = Size::new((width - 1).max(1), step);
    Shape { head, left: 0, pitch, gap: Size::new(0, 0), across: 1, heading: step, sideways: None }
}

/// The column whose head is on cell `x`.
pub fn column(setting: &str, width: i32, x: i32) -> Sort {
    let columns = columns(setting, width);
    let shown = columns.shown.iter().rev().find(|shown| x >= shown.x - 1);
    shown.map_or(Sort::Name, |shown| shown.column.sort())
}

/// A column after the name. In the settings it is `word`, or `word:width`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Size,
    Modified,
    Kind,
    Accessed,
    Created,
    Permissions,
}

impl Column {
    pub const ALL: [Column; 6] = [
        Column::Size,
        Column::Modified,
        Column::Kind,
        Column::Accessed,
        Column::Created,
        Column::Permissions,
    ];

    fn word(self) -> &'static str {
        match self {
            Column::Size => "size",
            Column::Modified => "modified",
            Column::Kind => "kind",
            Column::Accessed => "accessed",
            Column::Created => "created",
            Column::Permissions => "permissions",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Column::Size => "Size",
            Column::Modified => "Modified",
            Column::Kind => "Kind",
            Column::Accessed => "Accessed",
            Column::Created => "Created",
            Column::Permissions => "Permissions",
        }
    }

    fn wide(self) -> i32 {
        match self {
            Column::Modified | Column::Accessed | Column::Created => 14,
            Column::Size | Column::Kind => 10,
            Column::Permissions => 11,
        }
    }

    fn sort(self) -> Sort {
        match self {
            Column::Size => Sort::Size,
            Column::Modified => Sort::Modified,
            Column::Kind => Sort::Extension,
            Column::Accessed => Sort::Accessed,
            Column::Created => Sort::Created,
            Column::Permissions => Sort::Mode,
        }
    }

    /// The columns of `setting`, each with its width; what names none is passed over.
    fn listed(setting: &str) -> impl Iterator<Item = (Column, i32)> {
        setting.split(',').filter_map(|part| {
            let (word, wide) = part.split_once(':').unwrap_or((part, ""));
            let column = Column::ALL.into_iter().find(|c| c.word() == word.trim())?;
            Some((column, wide.trim().parse().unwrap_or(column.wide()).clamp(4, 40)))
        })
    }

    /// Whether a list this wide has room for it.
    pub fn is_shown(self, setting: &str, width: i32) -> bool {
        columns(setting, width).shown.iter().any(|shown| shown.column == self)
    }

    pub fn is_in(self, setting: &str) -> bool {
        Column::listed(setting).any(|(column, _)| column == self)
    }

    /// `setting` with this column taken out, or put in before the first that comes after it.
    pub fn toggled(self, setting: &str) -> String {
        let mut parts: Vec<&str> = setting.split(',').filter(|part| !part.is_empty()).collect();
        if self.is_in(setting) {
            parts.retain(|part| !self.is_in(part));
        } else {
            let after = |part: &&str| {
                Column::listed(part).any(|(column, _)| column as usize > self as usize)
            };
            let at = parts.iter().position(after).unwrap_or(parts.len());
            parts.insert(at, self.word());
        }
        parts.join(",")
    }
}

#[derive(Clone, Copy)]
struct Shown {
    column: Column,
    x: i32,
    wide: i32,
}

struct Columns {
    shown: Vec<Shown>,
    /// Where the name ends.
    name_end: i32,
}

/// Which of the chosen columns fit, and where each begins. The first leaves the name 18 cells,
/// the others 26.
fn columns(setting: &str, width: i32) -> Columns {
    let mut fitting: Vec<(Column, i32)> = Vec::new();
    let mut taken = 0;
    for (column, wide) in Column::listed(setting) {
        let name = if fitting.is_empty() { 18 } else { 26 };
        if taken + wide + 2 > width - 2 - name {
            break;
        }
        taken += wide + 2;
        fitting.push((column, wide));
    }
    let mut end = width - 2;
    let mut shown: Vec<Shown> = fitting
        .into_iter()
        .rev()
        .map(|(column, wide)| {
            end -= wide + 2;
            Shown { column, x: end + 2, wide }
        })
        .collect();
    shown.reverse();
    Columns { shown, name_end: end }
}

/// Where the sign of an entry stands in a list that is no tree, and its name after that.
const SIGN: i32 = 2;
const NAME: i32 = 3;

/// Where the sign of an entry stands that lies in `depth` unfolded folders. However deep, there
/// is room to read its name.
fn sign_x(name_end: i32, depth: usize) -> i32 {
    let indent = i32::try_from(depth).unwrap_or(i32::MAX).saturating_mul(2);
    4 + indent.min(name_end - 7 - 12).max(0)
}

/// The cells of a row's first line that its sign and its name, `wide` columns, have in a list
/// `width` wide; `depth`: how many unfolded folders it lies in, where they show as a tree.
pub fn held(setting: &str, width: i32, depth: Option<usize>, wide: i32) -> Range<i32> {
    let name_end = columns(setting, width).name_end;
    let x = depth.map_or(SIGN, |depth| sign_x(name_end, depth));
    x..(x + NAME + wide).min(name_end)
}

/// Where the mark stands that unfolds a folder in a list this wide.
pub fn mark_x(setting: &str, width: i32, depth: usize) -> i32 {
    sign_x(columns(setting, width).name_end, depth) - 2
}

fn head(cx: &View<'_, Files>, canvas: &mut Canvas<'_>, columns: &Columns) {
    let (listing, spacing) = (cx.app.seen().listing, cx.app.seen().spacing);
    let theme = canvas.theme();
    let after = columns.shown.iter().map(|s| (s.x, s.wide, s.column.sort(), s.column.title()));
    for (x, wide, column, title) in std::iter::once((3, 0, Sort::Name, "Name")).chain(after) {
        let sorted = listing.look.sort == column;
        let style = ink(if sorted { theme.text } else { theme.dim }, theme.panel_bg);
        let arrow = match listing.look.descending {
            false => (Sign::ChevronUp, "▴"),
            true => (Sign::ChevronDown, "▾"),
        };
        let wrote = width::of_text(title);
        // the sizes stand at the right of their column, and so does its head
        let x = match column {
            Sort::Size => x + wide - wrote - if sorted { 2 } else { 0 },
            _ => x,
        };
        canvas.text(x, 0, title, style);
        if sorted {
            paint::sign(canvas, Rect::new(x + wrote + 1, 0, 1, 1), arrow, style);
        }
    }
    if spacing.rows != Rows::Tight {
        canvas.hline(1, 1, canvas.width() - 2, theme.border, '─');
    }
}

/// One run of rows that lie together: the selection reads as one block.
fn band(canvas: &mut Canvas<'_>, top: i32, rows: i32, bg: Color, state: PartState) {
    let area = Rect::new(0, top, canvas.width() - 1, rows);
    canvas.part(Part::Row(bg), area, state);
    canvas.fill_rect(area, bg);
}

/// The rows the entry `at` covers: two where a line of its contents stands under its name.
fn lines(listing: &Listing, at: usize) -> i32 {
    let found = listing.entry(at).and_then(|entry| listing.shown.as_ref()?.hit(&entry));
    if found.is_some_and(|hit| !hit.lines.is_empty()) { 2 } else { 1 }
}

/// What a folder that is known for something is marked with.
fn known(cx: &View<'_, Files>, entry: &Entry<'_>) -> Option<PlaceKind> {
    let shown = cx.app.seen().listing.shown.as_ref();
    let shown = shown.filter(|_| Kind::of(entry.kind, entry.name) == Kind::Folder)?;
    cx.app.known.get(&shown.path_of(entry)).copied()
}

/// How a row is shown.
#[derive(Clone, Copy)]
struct Shows {
    /// It lies on the selection's band.
    lit: bool,
    /// It is the one keys act on.
    cursor: bool,
    hover: bool,
    /// What is dragged would go into it.
    into: bool,
    pale: bool,
    calm: bool,
}

impl Shows {
    fn colors(self, canvas: &Canvas<'_>) -> (Color, Color) {
        match self {
            Shows { into: true, .. } => target_colors(canvas.theme()),
            Shows { lit: true, calm: true, .. } => calm_colors(canvas),
            _ => row_colors(canvas, self.lit),
        }
    }
}

fn row(
    canvas: &mut Canvas<'_>,
    (x, y, unfolded): (i32, i32, Option<bool>),
    (entry, name): (&Entry<'_>, &str),
    shows: Shows,
    c: &Columns,
    known: Option<PlaceKind>,
    found: Option<(&Hit, &Path)>,
) {
    let theme = canvas.theme();
    let Shows { lit, cursor, hover, into, pale, calm } = shows;
    let (fg, bg) = shows.colors(canvas);
    let ground = match lit || hover || into {
        true => bg,
        false => theme.panel_bg,
    };
    let text = if pale { theme.dim } else { fg };
    let strong = ink(text, ground);
    let quiet = match lit && !pale {
        true => strong,
        false => ink(theme.dim, ground),
    };
    let kind = Kind::of(entry.kind, entry.name);
    let tint = match kind {
        _ if pale => theme.dim,
        Kind::Folder => holds(known).accent_of(shade::all(theme)),
        kind => kind.colour(theme),
    };
    let at = Rect::new(x, y, 2, 1);
    let (sign, letter) = match known.and_then(place_look) {
        Some((sign, letter, _)) => (sign, letter),
        None => (kind.sign(), kind.letter()),
    };
    canvas.part(Part::Mark { sign, ink: tint, ground }, at, PartState::default());
    canvas.text(x, y, letter, ink(tint, ground));
    if let Some(open) = unfolded {
        let part = Part::Folder { open, ink: if pale { theme.dim } else { fg }, ground };
        canvas.part(part, Rect::new(x - 2, y, 2, 1), PartState::default());
        canvas.text(x - 2, y, if open { "▾" } else { "▸" }, quiet);
    }
    let x = x + NAME;
    if lit && !calm && !canvas.has_shapes() {
        canvas.text(0, y, "▌", ink(theme.accent, ground));
    }
    let room = c.name_end - x - if entry.link { 2 } else { 0 };
    let wrote = canvas.text_fit(x, y, room, name, strong);
    if entry.link {
        let at = Rect::new(x + wrote + 1, y, 1, 1);
        paint::sign(canvas, at, (Sign::ArrowUpRight, "↗"), ink(theme.dim, ground));
    }
    if let Some((hit, root)) = found {
        let marked = ink(shade::mark(theme), ground);
        mark(canvas, (x, y), wrote, name, &hit.spots, marked);
        let after = x + wrote + 2 + if entry.link { 2 } else { 0 };
        // where a name alone does not tell which of several it is
        let below = hit.folder_below(root);
        let worded = hit.lines.first().is_some_and(|line| line.number == 0);
        if !worded && !below.as_os_str().is_empty() && c.name_end - after > 4 {
            let said = end_of(&below.to_string_lossy(), c.name_end - after);
            canvas.text(after, y, &said, quiet);
        }
        if let Some(line) = hit.lines.first() {
            content(canvas, y + 1, canvas.width() - 3, line, hit.line_count, (quiet, marked));
        }
    }
    // where the cursor's row is not selected, a line under its name and no ground
    if cursor && !calm {
        let mark = if lit { Style::BOLD } else { Style::BOLD | Style::UNDERLINE };
        canvas.style(x, y, wrote, mark);
    } else if into {
        canvas.style(x, y, wrote, Style::BOLD);
    }
    let Some(facts) = entry.facts else { return };
    let date = |nanos: i64| {
        let since = u64::try_from(nanos).unwrap_or(0);
        format::date(UNIX_EPOCH + Duration::from_nanos(since), SystemTime::now())
    };
    for &Shown { column, x, wide } in &c.shown {
        let said = match column {
            Column::Size if entry.is_folder() => continue,
            Column::Size => {
                let said = format::size(facts.size);
                canvas.text(x + wide - said.chars().count() as i32, y, &said, quiet);
                continue;
            }
            // nothing says when: an archive's folder that it has no entry for
            Column::Modified if facts.modified == 0 => continue,
            Column::Accessed if facts.accessed == 0 => continue,
            Column::Modified => date(facts.modified),
            Column::Accessed => date(facts.accessed),
            Column::Created => match facts.created {
                Some(created) => date(created),
                None => continue,
            },
            Column::Permissions => permissions(facts.mode),
            Column::Kind => {
                canvas.text_fit(x, y, wide, kind.word(), quiet);
                continue;
            }
        };
        canvas.text_fit(x, y, wide, &said, quiet);
    }
}

/// A path in `columns`: where it does not fit, its end, which says the most.
fn end_of(path: &str, columns: i32) -> String {
    if width::of_text(path) <= columns {
        return path.to_owned();
    }
    let mut from = path.len();
    for (at, _) in path.char_indices().rev() {
        if width::of_text(&path[at..]) >= columns {
            break;
        }
        from = at;
    }
    format!("…{}", &path[from..])
}

/// Draws again, lit, the parts of a name or line that were found, as far as `wrote` shows them.
fn mark(
    canvas: &mut Canvas<'_>,
    (x, y): (i32, i32),
    wrote: i32,
    said: &str,
    spots: &[Range<usize>],
    style: TextStyle,
) {
    for spot in spots {
        let (Some(before), Some(part)) = (said.get(..spot.start), said.get(spot.clone())) else {
            continue;
        };
        let from = width::of_text(before);
        if from + width::of_text(part) < wrote {
            canvas.text(x + from, y, part, style);
            canvas.style(x + from, y, width::of_text(part), Style::BOLD);
        }
    }
}

/// A matched line as it is shown: what stands before it, the line with no tabs, and where
/// in it to start so that the first match is in sight.
pub(crate) fn excerpt(line: &Line, count: usize) -> (String, String, usize) {
    // line 0 is said of the file, and is none of its lines
    let mut head = match line.number {
        0 => String::new(),
        number => format!("{number}: "),
    };
    if count > 1 {
        head = format!("{count} lines · {head}");
    }
    let first = line.spots.first().map_or(0, |spot| spot.start);
    let text = line.text.replace(['\t', '\r'], " ");
    // the blank before the words is of no use, and a far match would be cut off
    let from = text.char_indices().rev().filter(|&(at, _)| at < first).nth(20).map_or(0, |c| c.0);
    let from = from.max(text.len() - text.trim_start().len()).min(first);
    (head, text, from)
}

/// The first line with the text, under the name: its number, and the line from a little before
/// what was found.
fn content(
    canvas: &mut Canvas<'_>,
    y: i32,
    end: i32,
    line: &Line,
    count: usize,
    (quiet, marked): (TextStyle, TextStyle),
) {
    let (head, text, from) = excerpt(line, count);
    let cut = &text[from..];
    let x = 5 + canvas.text_fit(5, y, end - 5, &head, quiet);
    let wrote = canvas.text_fit(x, y, end - x, cut, quiet);
    let spots: Vec<Range<usize>> = line
        .spots
        .iter()
        .filter(|s| s.start >= from)
        .map(|s| s.start - from..s.end - from)
        .collect();
    mark(canvas, (x, y), wrote, cut, &spots, marked);
}

/// The permission bits as `ls` writes them.
pub fn permissions(mode: u16) -> String {
    let bit = |shift: u32, letter| if mode & (1 << shift) != 0 { letter } else { '-' };
    (0..9).rev().map(|at| bit(at, ['x', 'w', 'r'][at as usize % 3])).collect()
}

pub fn paint(
    cx: &View<'_, Files>,
    canvas: &mut Canvas<'_>,
    flow: &Flow,
    shown: Range<usize>,
    under: Under,
) {
    let columns = columns(&cx.app.settings.columns, canvas.width());
    head(cx, canvas, &columns);
    let listing = cx.app.seen().listing;
    let lit = |at: usize| listing.is_selected(at);
    let (step, calm) = (cx.app.seen().spacing.step, cx.app.seen().calm);
    let y = |at: usize| flow.rect(at, listing.offset).y;
    let shows = |at: usize| Shows {
        lit: lit(at),
        cursor: listing.cursor_row() == Some(at),
        hover: under.hover == Some(at),
        into: under.into == Some(at),
        pale: listing.entry(at).is_some_and(|entry| pale(cx.app, &entry)),
        calm,
    };
    let mut at = shown.start;
    while at < shown.end {
        let (_, ground) = shows(at).colors(canvas);
        // the folder a drop goes into stands out of the selection too
        let picked = |at: usize| lit(at) && under.into != Some(at);
        if picked(at) {
            // a heading in between ends the block
            let joined =
                |&next: &usize| picked(next) && y(next) == y(at) + (next - at) as i32 * step;
            let rows = (at..shown.end).take_while(joined).count();
            let state = PartState { current: true, focus: !calm, ..PartState::default() };
            // picked neighbours are one block, the air between them too
            let tall = (rows as i32 - 1) * step + lines(listing, at + rows - 1);
            band(canvas, y(at), tall, ground, state);
            at += rows;
            continue;
        }
        if [under.into, under.hover].contains(&Some(at)) {
            let state = PartState { hover: true, focus: true, ..PartState::default() };
            band(canvas, y(at), lines(listing, at), ground, state);
        }
        at += 1;
    }
    for at in shown.clone() {
        let Some(entry) = listing.entry(at) else { continue };
        let found = listing.shown.as_ref().and_then(|s| Some((s.hit(&entry)?, s.path())));
        let known = known(cx, &entry);
        let name = cx.app.name_of(&entry);
        let tree = listing.shown.as_ref().filter(|shown| shown.is_tree());
        let x = tree.map_or(SIGN, |shown| sign_x(columns.name_end, shown.depth_of(&entry)));
        let unfolded = tree.and_then(|shown| shown.unfolded(&entry));
        row(canvas, (x, y(at), unfolded), (&entry, &name), shows(at), &columns, known, found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_chosen_fit_the_width_and_answer_their_heads() {
        let titles = |setting: &str, width| {
            columns(setting, width).shown.iter().map(|s| s.column.title()).collect::<Vec<_>>()
        };
        assert_eq!(titles("size,modified,kind", 120), ["Size", "Modified", "Kind"]);
        assert_eq!(titles("size,modified,kind", 31), [""; 0]);
        assert_eq!(titles("kind, size:20,nothing", 120), ["Kind", "Size"]);
        assert_eq!(column("permissions", 80, 70), Sort::Mode);
        assert_eq!(column("permissions", 80, 3), Sort::Name);
        assert_eq!(Column::Kind.toggled("size,modified"), "size,modified,kind");
        assert_eq!(Column::Modified.toggled("size,kind"), "size,modified,kind");
        assert_eq!(Column::Size.toggled("size:8,kind"), "kind");
        assert_eq!(permissions(0o754), "rwxr-xr--");
    }
}
