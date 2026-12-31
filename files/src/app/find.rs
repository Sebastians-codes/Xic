//! Searching below the open folder. While it lasts the tab's listing is that of the results, so
//! that every view and action works on them as on a folder's rows; the folder's own listing waits
//! behind it.

use std::path::{Path, PathBuf};

use qxtui::Size;
use qxtui::core::canvas::{Canvas, PartState};
use qxtui::core::{Cx, Flags, Id, Styled, Ui, View, Widget, WidgetId};
use qxtui::render::width;
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::widgets::{
    Container, Label, Segments, SegmentsEvent, Strip, TextEvent, TextField, button_width,
    paint_button,
};

use super::model::Listing;
use super::views::excerpt;
use super::{Files, Msg, Spot, Tab};
use crate::read::{Found, LIMIT, Look, Results, Search, Sort, Within};
use crate::settings::View as ViewKind;

pub struct Find {
    search: Search,
    /// Tells its news from that of an earlier search.
    pub(super) number: u64,
    pub within: Within,
    /// What is typed.
    pub text: String,
    results: Results,
    /// What the rows shown were found for.
    of: Option<(String, Within)>,
    /// The folder's listing, shown again when the search ends.
    pub behind: Listing,
    /// The disk was changed by this window: the next news replaces the rows only when whole.
    stale: bool,
    /// How many were found, and names or files looked through.
    pub total: usize,
    pub seen: usize,
    pub unreadable: usize,
}

impl Find {
    pub fn shown(&self, look: &Look) -> crate::read::Shown {
        self.results.shown(look)
    }

    /// Whether the rows shown are all there is for what is typed.
    pub fn done(&self, listing: &Listing) -> bool {
        self.asked_shown()
            && listing.shown.as_ref().is_some_and(|s| matches!(s.state, crate::read::State::Ready))
    }

    fn asked_shown(&self) -> bool {
        self.of.as_ref().is_some_and(|(text, within)| *text == self.text && *within == self.within)
    }

    fn ask(&self) {
        self.search.ask(crate::read::Query { text: self.text.clone(), within: self.within });
    }
}

/// The columns the search field keeps while the label beside it can give way.
const FIELD: i32 = 16;
/// And those it keeps where the words to click leave no more.
const LEAST: i32 = 8;

/// The row above the folder that a search is typed into.
#[derive(Clone, Copy)]
pub struct Bar {
    row: Id<Container>,
    label: Id<Label>,
    pub field: Id<TextField>,
    pub(super) within: Id<Segments>,
}

impl Bar {
    pub fn new(ui: &mut Ui<Files>, page: Id<Container>) -> Bar {
        // a blank row keeps the bar apart from what it found
        let under = ui.add(page, Container::column().height(2));
        let row = ui.add(under, Container::row().height(1));
        let label = ui.add(row, Label::new(""));
        let field =
            ui.add(row, TextField::new().placeholder("name, part of it or *.jpg").grow(1.0));
        if let Some(style) = ui.style_mut(field) {
            // it starts from its least width and takes what is over: only the label gives way
            (style.width, style.shrink) = (Some(FIELD), 0.0);
        }
        ui.on(field, |event| match event {
            TextEvent::Changed(text) => Some(Msg::FindText(text.clone())),
            TextEvent::Submitted(_) => Some(Msg::FindEnter),
        });
        let apart = ui.add(row, Label::new("").width(1));
        let within = ui.add(row, Segments::new(["Names", "Contents"]));
        ui.on(within, |event| match event {
            SegmentsEvent::Chosen { option, by_key } => {
                let within = if option == 0 { Within::Names } else { Within::Contents };
                Some(Msg::FindWithin(within, by_key))
            }
        });
        let best = ui.add(row, BestFirst { hover: false, field });
        // only the label is cut: a cell shared out among two would be lost in the rounding
        for id in [apart.raw(), within.raw(), best.raw()] {
            if let Some(style) = ui.style_mut(id) {
                style.shrink = 0.0;
            }
        }
        ui.set_collapsed(under, true);
        Bar { row: under, label, field, within }
    }
}

/// The way back to the best hits first, there once they are sorted by something else.
struct BestFirst {
    hover: bool,
    /// Gives way to the words where the window has no room for both.
    field: Id<TextField>,
}

const BEST: &str = "Best first";

impl Styled for BestFirst {}

impl BestFirst {
    /// Its columns: unsorted, no more than the one the row ends with.
    fn wide(app: &Files) -> i32 {
        match app.seen_in_use().listing.look.sort {
            Sort::Found => 1,
            _ => button_width(BEST) + 2,
        }
    }
}

impl Widget<Files> for BestFirst {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn measure(&mut self, cx: &View<'_, Files>, _: Size) -> Size {
        Size::new(Self::wide(cx.app), 1)
    }

    fn watch(&self, cx: &View<'_, Files>) -> u64 {
        Self::wide(cx.app) as u64
    }

    // what `measure` says is only asked again with a layout, and sorting brings none
    fn prepare(&mut self, cx: &mut Cx<'_, Files, ()>) {
        let wide = Some(Self::wide(cx.app));
        let me = cx.ui.me();
        if cx.ui.style(me).is_some_and(|s| s.width != wide)
            && let Some(style) = cx.ui.style_mut(me)
        {
            style.width = wide;
        }
        // the choice, the column before it and the row's own margins
        let words = Strip::width(&["Names", "Contents"]) + 1 + Self::wide(cx.app) + 2;
        let room = Some((cx.ui.size().w - words).clamp(LEAST, FIELD));
        if cx.ui.style(self.field).is_some_and(|s| s.width != room)
            && let Some(style) = cx.ui.style_mut(self.field)
        {
            style.width = room;
        }
    }

    fn paint(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let under = canvas.theme().panel_bg;
        canvas.fill(under);
        if cx.app.seen_in_use().listing.look.sort == Sort::Found {
            return;
        }
        let area = qxtui::Rect::new(1, 0, button_width(BEST), 1);
        let state = PartState { hover: self.hover, pressed: cx.pressed(), ..PartState::default() };
        paint_button(canvas, area, BEST, state, under);
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Files, ()>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion && !self.hover {
            self.hover = true;
            cx.ui.repaint();
        }
        false
    }

    fn pointer_shape(&self, cx: &View<'_, Files>, at: qxtui::Point) -> Option<PointerShape> {
        let button = 1..1 + button_width(BEST);
        let shown = cx.app.seen_in_use().listing.look.sort != Sort::Found;
        (shown && button.contains(&(at.x - cx.rect().x))).then_some(PointerShape::Hand)
    }

    fn click(&mut self, cx: &mut Cx<'_, Files, ()>, _: qxtui::Point) {
        cx.app.best_first();
        cx.app.changed(&mut cx.ui);
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Files, ()>, _: WidgetId) {
        self.hover = false;
        cx.ui.repaint();
    }
}

/// The widest a hint over a hit gets.
const HINT: i32 = 60;

/// `text` in `room` columns, losing its end.
fn start_of(text: &str, room: i32) -> String {
    if width::of_text(text) <= room {
        return text.to_owned();
    }
    let mut used = 1;
    let kept = text.chars().take_while(|&c| {
        used += width::of(c);
        used <= room
    });
    kept.chain(['…']).collect()
}

pub(super) fn end_of(text: &str, room: i32) -> String {
    if width::of_text(text) <= room {
        return text.to_owned();
    }
    let mut used = 1;
    let mut from = text.len();
    for (at, c) in text.char_indices().rev() {
        used += width::of(c);
        if used > room {
            break;
        }
        from = at;
    }
    format!("…{}", &text[from..])
}

impl Files {
    /// Searches below the open folder, or goes back to what is typed, looking in `within`.
    pub fn open_find(&mut self, ui: &mut Ui<Self>, within: Within) {
        if self.tab().shelf.is_some() {
            return ui.toast("Search in a folder");
        }
        // results are shown as rows, in the folder's place
        if self.tab().usage.is_some() {
            self.leave_usage(ui);
        }
        // it takes keys at once, so what was on its way doesn't hold it up
        self.go_over(ui);
        if self.tab().find.is_none() {
            let root = self.tab().folder.path().to_owned();
            let (search, number) = self.start_search(ui, &root);
            let look = Look {
                sort: Sort::Found,
                descending: false,
                filter: String::new(),
                ..self.listing().look.clone()
            };
            let tab = &mut self.tabs[self.current];
            let behind = std::mem::replace(&mut tab.listing, Listing::new(look));
            tab.find = Some(Find {
                search,
                number,
                within,
                text: String::new(),
                results: Results::new(&root),
                of: None,
                behind,
                stale: false,
                total: 0,
                seen: 0,
                unreadable: 0,
            });
            self.show_results();
        }
        let tab = &mut self.tabs[self.current];
        if let Some(find) = &mut tab.find {
            find.stale &= find.within == within;
            find.within = within;
            find.ask();
        }
        self.sync_bar(ui);
        ui.focus(self.bar.field);
    }

    fn start_search(&mut self, ui: &Ui<Self>, root: &Path) -> (Search, u64) {
        self.searches += 1;
        let number = self.searches;
        let sender = ui.sender();
        let send = move |found| sender.post(Msg::Found(number, found));
        (Search::open(root, self.hidden, send), number)
    }

    /// Ends the search of the current tab, which shows its folder again.
    pub fn close_find(&mut self, ui: &mut Ui<Self>) {
        if self.tab().find.is_none() {
            return;
        }
        self.leave();
        let tab = &mut self.tabs[self.current];
        if let Some(find) = tab.find.take() {
            tab.listing = find.behind;
            tab.listing.reveal = true;
        }
        self.sync_bar(ui);
        ui.focus(self.pane());
    }

    /// Words were typed: the search before them is over.
    pub fn find_text(&mut self, text: String) {
        if let Some(find) = &mut self.tabs[self.current].find {
            find.stale &= find.text == text;
            find.text = text;
            find.ask();
        }
    }

    pub fn found(&mut self, number: u64, found: Found) {
        let mut found = Some(found);
        self.each_half(|app, at| {
            let asked = app.tabs[at].find.as_ref().is_some_and(|find| find.number == number);
            if asked && let Some(found) = found.take() {
                app.tabs[at].take_found(found);
            }
        });
    }
}

impl Tab {
    fn take_found(&mut self, found: Found) {
        let tab = self;
        let Some(find) = &mut tab.find else { return };
        let of = (found.query.text.clone(), found.query.within);
        if of.0 != find.text || of.1 != find.within || (find.stale && !found.done) {
            return;
        }
        find.stale = false;
        if find.of.as_ref() != Some(&of) {
            // other words: the cursor is back on the first, and nothing is selected
            tab.listing = Listing::new(tab.listing.look.clone());
            find.of = Some(of);
        }
        (find.total, find.seen, find.unreadable) = (found.total, found.seen, found.unreadable);
        find.results.take(&found.hits, found.done);
        tab.listing.update(find.results.shown(&tab.listing.look));
    }
}

impl Files {
    /// Shows the results again, sorted and filtered as the listing now says.
    pub fn show_results(&mut self) {
        let tab = &mut self.tabs[self.current];
        if let Some(find) = &tab.find {
            tab.listing.update(find.results.shown(&tab.listing.look));
        }
    }

    pub fn best_first(&mut self) {
        let listing = self.listing_mut();
        (listing.look.sort, listing.look.descending, listing.reveal) = (Sort::Found, false, true);
        self.show_results();
    }

    /// The window changed files: what was renamed is followed at once, and the folder is read
    /// for the search anew.
    pub fn find_changed(&mut self, ui: &Ui<Self>, moved: &[(PathBuf, PathBuf)]) {
        self.each_half(|app, at| {
            let Some(root) = app.tabs[at].find.as_ref().map(|_| app.tabs[at].folder.path()) else {
                return;
            };
            let root = root.to_owned();
            let (search, number) = app.start_search(ui, &root);
            let tab = &mut app.tabs[at];
            if let Some(find) = &mut tab.find {
                for (from, to) in moved {
                    find.results.moved(from, to);
                }
                (find.search, find.number, find.stale) = (search, number, true);
                find.ask();
                tab.listing.update(find.results.shown(&tab.listing.look));
            }
        });
    }

    /// The bar says what the current tab searches, or is put away.
    pub fn sync_bar(&mut self, ui: &mut Ui<Self>) {
        // with the folder, when that shows
        if self.stays() {
            return;
        }
        let bar = self.bar;
        let Some(find) = &self.tabs[self.current].find else {
            ui.set_collapsed(bar.row, true);
            return;
        };
        let text = find.text.clone();
        Segments::set_current(ui, bar.within, usize::from(find.within == Within::Contents));
        let said = format!(" Search below {}: ", self.tabs[self.current].title(self.home()));
        ui.set_collapsed(bar.row, false);
        if let Some(label) = ui.get_mut(bar.label) {
            label.set_text(&said);
        }
        // new words are another width, which only a layout gives them
        let _ = ui.style_mut(bar.label);
        if let Some(field) = ui.get_mut(bar.field)
            && field.text() != text
        {
            field.set_text(&text);
        }
    }

    /// Where the hit on row `at` lives and, of a search in contents, its line: what only a
    /// row of the list shows by itself.
    pub fn hit_hint(&self, at: usize, width: i32) -> Option<String> {
        let tab = self.tab();
        if tab.view.view == ViewKind::Details || tab.find.is_none() {
            return None;
        }
        let shown = tab.listing.shown.as_ref()?;
        let hit = shown.hit(&tab.listing.entry(at)?)?;
        let room = width.clamp(16, HINT);
        let below = hit.folder_below(shown.path());
        let folder = if below.as_os_str().is_empty() {
            shown.path().file_name().map_or_else(|| "/".into(), |name| name.to_string_lossy())
        } else {
            below.to_string_lossy()
        };
        let mut said = end_of(&folder, room);
        if let Some(line) = hit.lines.first() {
            let (head, text, from) = excerpt(line, hit.line_count);
            said.push('\n');
            said += &start_of(&(head + &text[from..]), room);
        }
        Some(said)
    }

    /// Goes to the folder the file under the cursor is in, with the cursor on it.
    pub fn reveal_in_folder(&mut self, ui: &mut Ui<Self>) {
        let Some((path, _)) = self.here() else { return };
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return };
        let (folder, name) = (folder.to_owned(), name.to_owned());
        self.close_find(ui);
        // the list, though the folder may have been counted for disk use
        self.go_to(ui, Spot { path: folder, usage: false });
        self.listing_mut().await_name(name);
    }

    /// What the status line says of the search, ahead of the count of rows.
    pub fn find_said(&self) -> Option<String> {
        let tab = self.tab();
        let find = tab.find.as_ref()?;
        if find.text.is_empty() {
            return Some(" Type to search".to_owned());
        }
        let shown = tab.listing.len();
        let mut said = match find.total {
            total if find.within == Within::Contents && total >= LIMIT => {
                format!(" {shown} of the first {total} found")
            }
            total if total > LIMIT => format!(" {shown} of {total} found"),
            _ => format!(" {shown} found"),
        };
        if !find.done(&tab.listing) {
            said += " · searching…";
        }
        if find.unreadable > 0 {
            said += &format!(" · {} can't be read", find.unreadable);
        }
        // the folder of the file under the cursor, which a tile has no room for
        if let Some(shown) = &tab.listing.shown
            && let Some(entry) = tab.listing.cursor_row().and_then(|row| tab.listing.entry(row))
            && let Some(hit) = shown.hit(&entry)
        {
            let below = hit.folder_below(shown.path());
            if !below.as_os_str().is_empty() && tab.listing.picked_count() == 0 {
                said += &format!(" · {} is in {}", entry.name.to_string_lossy(), below.display());
            }
        }
        Some(said)
    }
}

#[cfg(test)]
mod tests;
