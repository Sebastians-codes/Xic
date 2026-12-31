//! A PDF in the preview: its pages, or its text where the terminal can't show them, with the
//! list of its chapters and the row under both.

use super::super::contents::{Chapter, Contents, Hit};
use super::super::foot::{Button, Foot, Says};
use super::super::pages::{Pages, Zoom};
use super::super::pdf::{self, Paper, Words};
use super::super::shelf::Stand;
use super::super::thumbs::Thumb;
use super::super::tones::Surface;
use super::*;

/// Its words are read this long after its pages are shown, so that finding has them at once.
const READ: Duration = Duration::from_millis(500);

/// What is known of the paper on the screen, whichever way it is shown.
pub(super) struct Reading {
    paper: Arc<Paper>,
    contents: Option<Contents>,
    /// Whether its chapters are still to be read, and what reads them.
    unread: bool,
    chapters: Option<Cancel>,
    /// The size of the widget when it was painted last.
    size: Option<Size>,
    /// The first line of each page, where the text is shown.
    lines: Vec<usize>,
    /// Where one was when it was opened, or shown the other way.
    stand: Stand,
    /// How large its pages were to begin with.
    opened: Zoom,
    /// The number of a page as far as it was typed.
    typed: Option<usize>,
    /// Reads its text for a terminal without pictures.
    text: Option<Cancel>,
    /// Reads its words for finding and selecting.
    words: Option<Cancel>,
    waiting: Option<AnimId>,
    /// Whether the pointer went down on what is read, which has it until it is let go.
    held: bool,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.leave_off();
    }
}

impl Reading {
    /// Ends its jobs: what they answer belongs to what was on the screen.
    fn leave_off(&mut self) {
        let jobs = [self.chapters.take(), self.text.take(), self.words.take()];
        jobs.into_iter().flatten().for_each(|job| job.cancel());
    }

    /// Takes in the list of the chapters, which shows if the one before was made to.
    fn list(&mut self, contents: Option<Contents>) {
        let wanted = self.contents.take().and_then(|contents| contents.wanted);
        self.contents = contents;
        if let Some(contents) = &mut self.contents {
            contents.wanted = wanted;
        }
    }

    /// Its pages from where it stands, as large as `zoom` unless it has a size of its own.
    fn pages(&mut self, zoom: Zoom, viewer: bool) -> Pages {
        let Stand { page, share, zooms } = self.stand;
        self.opened = zooms[usize::from(viewer)].unwrap_or(zoom);
        Pages::new(Arc::clone(&self.paper), self.opened).begin_at(page, share)
    }

    /// The columns the list of chapters takes of `whole`.
    pub fn columns(&self, whole: i32) -> i32 {
        self.contents.as_ref().map_or(0, |contents| contents.columns(whole))
    }
}

/// An answer of the jobs of the paper that is on the screen.
pub(super) enum Read {
    Chapters(Vec<Chapter>),
    Page(usize, Print, Option<Vec<u8>>),
    /// The terminal has the picture of a page, with the pixels it was made of.
    Sheet(usize, Print, Arc<[u8]>, Picture),
    /// The same for the page with what is marked on it.
    Marked(usize, u64, Picture),
    Small(Picture),
    Text(Result<(Text, Vec<usize>), Failed>),
    Words(Words),
    /// The terminal has a picture of a book.
    Illustration(Arc<str>, Picture),
}

impl Preview {
    pub(super) fn place_paper<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        paper: Paper,
        contents: Option<Contents>,
        unread: bool,
        small: Option<Thumb>,
        stand: Stand,
    ) {
        self.set_content(cx, Content::None);
        let mut reading = Reading {
            stand: stand.within(paper.pages.len()),
            opened: self.zoom,
            paper: Arc::new(paper),
            contents,
            unread,
            chapters: None,
            size: None,
            lines: Vec::new(),
            typed: None,
            text: None,
            words: None,
            waiting: Some(cx.ui.after(READING, READ)),
            held: false,
        };
        self.content = Content::Pages(reading.pages(self.zoom, self.viewer));
        let is_first = reading.stand.page == 0;
        self.reading = Some(reading);
        if let Some(thumb) = small.filter(|_| is_first) {
            let rect = cx.ui.rect();
            let area = self.areas(Size::new(rect.w, rect.h)).content;
            let cells = match &self.content {
                Content::Pages(pages) if area.w >= 4 && area.h >= 1 => {
                    pages.will_cover(area, cx.ui.cell_pixels())
                }
                _ => Size::new(0, 0),
            };
            self.bring_read(cx, thumb.still(), cells, Read::Small);
        }
    }

    /// Takes in the paper on the screen as it was written anew: one stays on the page, with the
    /// size, the list and the search as they were.
    pub(super) fn renew_paper<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        paper: Paper,
        contents: Option<Contents>,
        unread: bool,
    ) where
        A::Msg: Send,
    {
        let Some(reading) = &mut self.reading else { return };
        reading.leave_off();
        self.part += 1;
        reading.paper = Arc::new(paper);
        (reading.typed, reading.unread) = (None, unread);
        if !unread {
            reading.list(contents);
        }
        if reading.waiting.is_none() {
            reading.waiting = Some(cx.ui.after(READING, READ));
        }
        if let Content::Pages(pages) = &mut self.content {
            pages.renew(Arc::clone(&reading.paper));
            if self.find.is_some() {
                self.look_for(cx);
            }
        }
    }

    /// Takes a picture of a page to the terminal: once it is there, `read` says what it is.
    pub(super) fn bring_read<A: App>(
        &self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        still: Still,
        cells: Size,
        read: impl FnOnce(Picture) -> Read + Send + 'static,
    ) {
        let part = self.part;
        self.take_there(cx, still, cells, move |picture| Said::Read(part, read(picture)));
    }

    pub(super) fn bring_page<A: App>(
        &self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        page: usize,
        print: Print,
        pixels: Vec<u8>,
    ) {
        let clean: Arc<[u8]> = pixels.into();
        let still = Still::pixels(print.size, Pixels::Rgba, Arc::clone(&clean));
        let cells = self.page_covers(page);
        self.bring_read(cx, still, cells, move |picture| Read::Sheet(page, print, clean, picture));
    }

    fn page_covers(&self, page: usize) -> Size {
        match &self.content {
            Content::Pages(pages) => pages.covers(page),
            _ => Size::new(0, 0),
        }
    }

    /// Takes the paper and what is known of it off the screen, for as long as it is still seen.
    pub(super) fn lay_aside<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
    ) -> Option<Reading> {
        let mut reading = self.reading.take()?;
        reading.leave_off();
        if let Some(timer) = reading.waiting.take() {
            cx.ui.cancel(timer);
        }
        Some(reading)
    }

    /// Runs `work` for the paper on the screen.
    fn read<A: App>(
        &self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        work: impl FnOnce(&Path, &Cancel) -> Read + Send + 'static,
    ) -> Cancel
    where
        A::Msg: Send,
    {
        let path = self.facts.as_ref().map_or_else(PathBuf::new, |facts| facts.path.clone());
        let part = self.part;
        cx.ui.spawn(move |cancel| Box::new(Said::Read(part, work(&path, cancel))))
    }

    /// Lays the pages out for the room there is, and has those drawn that are missing.
    pub(super) fn turn_pages<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        let Some(reading) = &self.reading else { return };
        let is_full = cx.ui.pictures_can().colors == Colors::Full;
        if is_full && !matches!(self.content, Content::Pages(_)) {
            self.turn_over(cx, true);
        } else if !is_full && reading.text.is_none() {
            // that of a paper written anew stays until its new words are there
            if !matches!(self.content, Content::Code(_)) {
                self.turn_over(cx, false);
            }
            let text = self.read(cx, |path, cancel| {
                let text = pdf::text(path, cancel);
                Read::Text(text.map(|(text, lines)| (Text::new(text), lines)))
            });
            if let Some(reading) = &mut self.reading {
                reading.text = Some(text);
            }
        }
        if self.reading.as_ref().is_some_and(|it| it.unread && it.chapters.is_none()) {
            let chapters = self.read(cx, move |path, cancel| {
                Read::Chapters(pdf::contents(path, pdf::TIME, cancel).unwrap_or_default())
            });
            if let Some(reading) = &mut self.reading {
                reading.chapters = Some(chapters);
            }
        }
        let rect = cx.ui.rect();
        let size = Size::new(rect.w, rect.h);
        let area = self.areas(size).content;
        if area.w < 4 || area.h < 1 {
            return;
        }
        let was = self.reading.as_mut().and_then(|reading| reading.size.replace(size));
        if self.refit.is_none() && was.is_some_and(|was| was != size) {
            // it hears of its new size only after this frame
            self.refit = Some(cx.ui.after(RESIZED, REFIT));
        }
        if let Content::Pages(pages) = &mut self.content {
            pages.fit(area, cx.ui.cell_pixels());
        }
        // a room that still changes is not drawn for
        while self.refit.is_none()
            && let Content::Pages(pages) = &mut self.content
            && let Some((page, print)) = pages.wants()
        {
            let Some(paper) = self.reading.as_ref().map(|it| Arc::clone(&it.paper)) else { return };
            let job = self.read(cx, move |path, cancel| {
                Read::Page(page, print, pdf::page(path, &paper, page, print, cancel).ok())
            });
            if let Content::Pages(pages) = &mut self.content {
                pages.begun(page, print, job);
            }
        }
        let marked = match &mut self.content {
            Content::Pages(pages) => pages.mark(cx.ui.theme().accent),
            _ => Vec::new(),
        };
        for (page, number, still) in marked {
            let cells = self.page_covers(page);
            self.bring_read(cx, still, cells, move |picture| Read::Marked(page, number, picture));
        }
    }

    /// Shows the same paper another way, at the same place: its pages, or nothing until its text
    /// is there.
    fn turn_over<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, to_pages: bool) {
        let Some(stand) = self.stand() else { return };
        self.zoom = self.next_zoom();
        let mut reading = self.reading.take();
        // the file before goes on standing in for it
        let (left, leaving) = (self.left.take(), self.leaving.take());
        self.set_content(cx, Content::None);
        if let Some(reading) = &mut reading {
            reading.leave_off();
            reading.stand = stand;
            if to_pages {
                self.content = Content::Pages(reading.pages(self.zoom, self.viewer));
            }
        }
        (self.reading, self.left, self.leaving) = (reading, left, leaving);
    }

    pub(super) fn was_read<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>, read: Read)
    where
        A::Msg: Send,
    {
        let read = match read {
            Read::Illustration(name, picture) => {
                if let Some(book) = self.book_mut() {
                    book.drawn(&name, Some(picture));
                    cx.ui.repaint();
                }
                return;
            }
            read => read,
        };
        match (read, &mut self.content) {
            (Read::Chapters(chapters), _) => {
                if let Some(reading) = &mut self.reading {
                    reading.unread = false;
                    reading.list(Contents::new(chapters));
                }
            }
            (Read::Page(page, print, Some(pixels)), _) => {
                self.bring_page(cx, page, print, pixels);
            }
            (Read::Page(page, print, None), Content::Pages(pages)) => {
                pages.drawn(page, print, None);
                self.pages_come(cx);
            }
            (Read::Sheet(page, print, clean, picture), Content::Pages(pages)) => {
                pages.drawn(page, print, Some((clean, picture)));
                self.pages_come(cx);
            }
            (Read::Marked(page, number, picture), Content::Pages(pages)) => {
                pages.marked(page, number, picture);
            }
            (Read::Small(picture), Content::Pages(pages)) => {
                pages.set_small(picture);
                self.pages_come(cx);
            }
            (Read::Words(words), Content::Pages(pages)) => {
                pages.set_words(words);
                if self.find.is_some() {
                    self.look_for(cx);
                }
            }
            (Read::Text(Ok((text, lines))), Content::None | Content::Code(_)) => {
                self.take_text(Arc::new(text), lines);
                self.go_over(cx);
                if self.find.is_some() {
                    self.look_for(cx);
                }
            }
            (Read::Text(Err(why @ Failed::Because(_))), Content::None | Content::Code(_)) => {
                self.fail(cx, &why);
            }
            (Read::Text(Err(failed)), Content::None) if failed != Failed::Cancelled => {
                self.fail(cx, &failed);
            }
            _ => {}
        }
        cx.ui.repaint();
    }

    /// The paper shows once the pages do that it begins with.
    fn pages_come<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>) {
        if matches!(&self.content, Content::Pages(pages) if pages.are_there()) {
            self.go_over(cx);
        }
    }

    /// Shows the text of the paper, each page of which begins with one of `lines`, from the page
    /// and the line of it that were there before.
    fn take_text(&mut self, text: Arc<Text>, lines: Vec<usize>) {
        let Some(reading) = &mut self.reading else { return };
        let old = std::mem::replace(&mut reading.lines, lines.clone());
        // the page of the line at the top: at its end a text says the last one
        let (page, down, mut code) = match std::mem::replace(&mut self.content, Content::None) {
            Content::Code(mut code) => {
                let top = code.top();
                let page = page_of(&old, top);
                code.grow(text);
                (page, top - old.get(page).map_or(0, |&first| first.min(top)), code)
            }
            _ => {
                let Stand { page, share, .. } = reading.stand;
                let down = share * lines_of(&lines, page, text.len()) as f64;
                (page, down.round() as usize, Code::new(text, None))
            }
        };
        code.numbers = false;
        code.set_wrap(true);
        let page = page.min(lines.len().max(1) - 1);
        let next = lines.get(page + 1).map_or(usize::MAX, |&next| next - 1);
        code.go_to_line((lines.get(page).copied().unwrap_or(0) + down).min(next));
        code.partings = lines;
        self.content = Content::Code(code);
    }

    /// Has the words of the pages read, unless that was done.
    pub(super) fn need_words<A: App>(&mut self, cx: &mut Cx<'_, A, PreviewEvent>)
    where
        A::Msg: Send,
    {
        let is_needed = matches!(self.content, Content::Pages(_))
            && self.reading.as_ref().is_some_and(|reading| reading.words.is_none());
        if !is_needed {
            return;
        }
        // one that can't be read is one without words
        let words =
            self.read(cx, |path, cancel| Read::Words(pdf::words(path, cancel).unwrap_or_default()));
        if let Some(reading) = &mut self.reading {
            reading.words = Some(words);
            if let Some(timer) = reading.waiting.take() {
                cx.ui.cancel(timer);
            }
        }
    }

    // ---- where one is ----------------------------------------------------------------------

    /// The page one reads, from 0.
    pub(super) fn page(&self) -> usize {
        match (&self.content, &self.reading) {
            (Content::Pages(pages), _) => pages.page(),
            (Content::Code(code), Some(reading)) => {
                let last = reading.lines.len().max(1) - 1;
                match code.rows().percent() {
                    Some(100) => last,
                    _ => page_of(&reading.lines, code.top()),
                }
            }
            (_, Some(reading)) => reading.stand.page,
            _ => 0,
        }
    }

    /// Where one is in the paper, for the next time it is opened.
    pub(super) fn stand(&self) -> Option<Stand> {
        let reading = self.reading.as_ref()?;
        let mut stand = reading.stand;
        match &self.content {
            Content::Pages(pages) => {
                (stand.page, stand.share) = pages.stands();
                if pages.zoom() != reading.opened {
                    stand.zooms[usize::from(self.viewer)] = Some(pages.zoom());
                }
            }
            Content::Code(code) => {
                let (lines, top) = (&reading.lines, code.top());
                stand.page = page_of(lines, top);
                let down = top - lines.get(stand.page).map_or(0, |&first| first.min(top));
                let all = lines_of(lines, stand.page, code.text().len());
                stand.share = (down as f64 / all as f64).min(1.0);
            }
            _ => {}
        }
        Some(stand)
    }

    pub(super) fn go_to_page(&mut self, page: usize) {
        match (&mut self.content, &mut self.reading) {
            (Content::Pages(pages), _) => pages.go_to_page(page),
            (Content::Code(code), Some(reading)) => {
                if let Some(&line) = reading.lines.get(page) {
                    code.go_to_line(line);
                }
            }
            (_, Some(reading)) => {
                let page = page.min(reading.paper.pages.len() - 1);
                reading.stand = Stand { page, share: 0.0, ..reading.stand };
            }
            _ => {}
        }
    }

    /// To the page after or before this one.
    fn step_page(&mut self, forward: bool) {
        if let Content::Pages(pages) = &mut self.content {
            pages.step(forward);
        } else {
            let page = self.page();
            self.go_to_page(if forward { page + 1 } else { page.saturating_sub(1) });
        }
    }

    fn step_chapter(&mut self, forward: bool) -> bool {
        let contents = self.reading.as_ref().and_then(|reading| reading.contents.as_ref());
        let Some(contents) = contents else { return false };
        if let Some(page) = contents.step(self.page(), forward) {
            self.go_to_page(page);
        }
        true
    }

    fn toggle_contents(&mut self, whole: i32) -> bool {
        let contents = self.reading.as_mut().and_then(|reading| reading.contents.as_mut());
        let Some(contents) = contents else { return false };
        contents.wanted = Some(contents.columns(whole) == 0);
        true
    }

    /// Where one is, as `3 / 12`; nothing where there is one page.
    pub(super) fn place_in_paper(&self) -> Option<String> {
        let reading = self.reading.as_ref().filter(|reading| reading.paper.pages.len() > 1)?;
        let page = match reading.typed {
            Some(typed) => format!("{typed}_"),
            None => (self.page() + 1).to_string(),
        };
        Some(format!("{page} / {}", reading.paper.pages.len()))
    }

    // ---- painting, keys and pointer --------------------------------------------------------

    /// Paints the list of chapters into `list`, and the row under the pages.
    pub(super) fn paint_reading(
        &mut self,
        canvas: &mut Canvas<'_>,
        list: Option<Rect>,
        foot: Option<i32>,
        surface: &Surface,
    ) {
        let page = self.page();
        let place = self.place_in_paper();
        let Some(reading) = &mut self.reading else { return };
        if let (Some(contents), Some(list)) = (&mut reading.contents, list) {
            contents.paint(canvas, list, page, surface);
        }
        if let Some(y) = foot {
            let zoom = match &self.content {
                Content::Pages(pages) => Some(pages.zoom().to_string()),
                _ => None,
            };
            let contents = reading.contents.is_some().then_some(list.is_some());
            let says = Says { contents, place: place.as_deref(), zoom: zoom.as_deref() };
            self.foot.paint(canvas, y, &says, surface);
        }
    }

    /// The keys of a paper that are the same whichever way it is shown.
    pub(super) fn reading_key<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        key: &KeyEvent,
    ) -> bool {
        let Some(reading) = &mut self.reading else { return false };
        if key.ctrl || key.alt {
            return false;
        }
        let typed = reading.typed.take();
        let last = reading.paper.pages.len();
        if key.key != Key::Char {
            return typed.is_some() && matches!(key.key, Key::Enter | Key::Escape);
        }
        match key.ch {
            // one digit after the other: 1, 12, 123
            '0'..='9' if typed.is_some() || key.ch != '0' => {
                let digit = key.ch as usize - '0' as usize;
                let number = typed.unwrap_or(0) * 10 + digit;
                let number = if number <= last { number } else { digit.clamp(1, last) };
                reading.typed = Some(number);
                self.go_to_page(number - 1);
                true
            }
            't' => self.toggle_contents(cx.ui.rect().w),
            'n' | ']' => self.step_chapter(true),
            'p' | '[' => self.step_chapter(false),
            // the text of a paper has whole paragraphs for lines: it is never shown unwrapped
            'w' => matches!(self.content, Content::Code(_)),
            _ => false,
        }
    }

    /// A mouse event that isn't for the pages themselves; `at` is its point in the widget.
    pub(super) fn reading_mouse<A: App>(
        &mut self,
        cx: &mut Cx<'_, A, PreviewEvent>,
        event: &MouseEvent,
        at: Point,
    ) -> bool {
        let rect = cx.ui.rect();
        let Areas { list, foot, .. } = self.areas(Size::new(rect.w, rect.h));
        let Some(reading) = &mut self.reading else { return false };
        if event.kind != MouseKind::Motion {
            reading.typed = None;
        }
        if self.foot.point((Some(at.y) == foot).then_some(at)) {
            cx.ui.repaint();
        }
        if reading.held {
            reading.held = event.kind != MouseKind::Release;
            return false;
        }
        if let (Some(contents), Some(_)) = (&mut reading.contents, list) {
            let origin = Point::new(rect.x, rect.y);
            match contents.mouse(event, origin, cx.ui.cell_pixels().h) {
                Hit::Go(page) => {
                    self.go_to_page(page);
                    return true;
                }
                Hit::Used => return true,
                Hit::Nothing => {}
            }
        }
        let is_press = event.kind == MouseKind::Press && event.button == 0;
        if Some(at.y) != foot {
            reading.held = is_press;
            return false;
        }
        match self.foot.at(at).filter(|_| is_press) {
            Some(Button::Contents) => _ = self.toggle_contents(rect.w),
            Some(Button::Back) => self.step_page(false),
            Some(Button::Next) => self.step_page(true),
            Some(button) => {
                if let Content::Pages(pages) = &mut self.content {
                    match button {
                        Button::Smaller => pages.zoom_by(false),
                        Button::Larger => pages.zoom_by(true),
                        _ => pages.toggle_whole(),
                    }
                }
            }
            None => return false,
        }
        true
    }

    /// How large the next paper is shown: as this one was made, unless by a step of its own. The
    /// size this one was opened with may be one of its own too.
    pub(super) fn next_zoom(&self) -> Zoom {
        match (&self.content, &self.reading) {
            (Content::Pages(pages), Some(reading))
                if pages.zoom() != reading.opened && !matches!(pages.zoom(), Zoom::By(_)) =>
            {
                pages.zoom()
            }
            _ => self.zoom,
        }
    }

    /// Takes the light from the list and the bar; whether that looks different.
    pub(super) fn pointer_left_reading(&mut self) -> bool {
        let contents = self.reading.as_mut().and_then(|reading| reading.contents.as_mut());
        contents.is_some_and(Contents::pointer_left) | self.foot.point(None)
    }

    /// Whether a button of the bar is at this point of the widget.
    pub(super) fn is_button(&self, at: Point) -> bool {
        self.reading.is_some() && self.foot.at(at).is_some()
    }

    pub(super) fn waited(&mut self) {
        if let Some(reading) = &mut self.reading {
            reading.waiting = None;
        }
    }

    /// Its timer, to be ended with it.
    pub(super) fn close_reading(&mut self) -> Option<AnimId> {
        self.foot = Foot::default();
        self.reading.take().and_then(|mut reading| reading.waiting.take())
    }
}

/// How many lines a page has in a text of `all`, one at least.
fn lines_of(lines: &[usize], page: usize, all: usize) -> usize {
    let next = lines.get(page + 1).copied().unwrap_or(all);
    next.saturating_sub(lines.get(page).copied().unwrap_or(0)).max(1)
}

/// The page a line is on, when each begins with one of `lines`.
fn page_of(lines: &[usize], line: usize) -> usize {
    lines.partition_point(|&first| first <= line).max(1) - 1
}
