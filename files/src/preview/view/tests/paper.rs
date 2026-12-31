use qxtui::core::theme::Theme;
use qxtui::terminal::HeadlessTerminal;

use super::*;
use crate::preview::Edge;
use crate::preview::tones::Tones;
use crate::testing::pdf;

pub(super) const BOOK: &[&[&str]] =
    &[&["The first page"], &["Bees and", "beans here"], &["A bee"], &["Nothing"], &["The end"]];
pub(super) const CHAPTERS: &[(&str, usize)] = &[("Start", 0), ("On bees", 1), ("Last words", 4)];

impl Rig {
    pub(super) fn book(&self, name: &str) -> PathBuf {
        self.file(name, &pdf(BOOK, CHAPTERS, ""))
    }

    /// One in a terminal that keeps pictures.
    pub(super) fn with_pictures(name: &str) -> Self {
        let mut rig = Self::new(name);
        rig.keep_pictures();
        rig
    }

    pub(super) fn keep_pictures(&mut self) {
        let terminal = HeadlessTerminal::new(self.ui.size()).unwrap();
        self.keeper = Some(Keeper::new(terminal.handle()));
        self.ui.connect(terminal).unwrap();
        let begun = Instant::now();
        while self.ui.pictures_can().colors != Colors::Full || self.ui.cell_pixels().w != 10 {
            assert!(begun.elapsed() < Duration::from_secs(20), "it never said what it can");
            thread::sleep(Duration::from_millis(2));
            self.frame();
        }
    }

    pub(super) fn pages(&self) -> &Pages {
        match &self.widget().content {
            Content::Pages(pages) => pages,
            _ => panic!("no pages:\n{}", self.all()),
        }
    }

    pub(super) fn foot(&self) -> String {
        self.row(self.ui.size().h - 1)
    }
}

#[test]
fn a_paper_shows_its_pages_and_goes_to_the_one_that_is_typed() {
    let mut rig = Rig::with_pictures("paper-pages");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    assert!(
        rig.row(0).starts_with("¶  book.pdf") && rig.row(0).contains("5 pages"),
        "{}",
        rig.all()
    );
    let foot = rig.foot();
    assert!(foot.contains("1 / 5") && foot.contains("page width"), "{foot}");
    assert!(rig.pages().has(0) && rig.pages().has(1) && !rig.pages().has(3));

    rig.write("4");
    assert!(rig.foot().contains("4_ / 5"), "{}", rig.foot());
    rig.settle();
    assert!(rig.pages().page() == 3 && rig.pages().has(3) && !rig.pages().has(0));
    assert!(rig.press(KeyEvent::of(Key::Enter)) && rig.foot().contains("4 / 5"));
    // there is no page 42, so it is page 2
    rig.write("42");
    assert_eq!(rig.pages().page(), 1);
    rig.press(KeyEvent::of(Key::Escape));
    assert!(!rig.shell.said.contains(&PreviewEvent::Close));

    rig.write("]");
    assert_eq!(rig.pages().page(), 4);
    rig.write("p");
    assert_eq!(rig.pages().page(), 1);
    rig.write("w");
    assert!(rig.foot().contains("whole page"), "{}", rig.foot());
    // the next one is shown the same way
    let other = rig.book("other.pdf");
    rig.show(&other);
    rig.settle();
    assert!(rig.foot().contains("1 / 5") && rig.foot().contains("whole page"), "{}", rig.all());
}

#[test]
fn the_row_under_the_pages_and_the_chapters_beside_them_take_clicks() {
    let mut rig = Rig::with_pictures("paper-clicks");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    let y = rig.ui.size().h - 1;
    let click = |rig: &mut Rig, sign: char| {
        let row = rig.ui.screen().row_text(y);
        let x = row.chars().position(|ch| ch == sign).expect("a sign") as i32;
        rig.mouse(MouseKind::Press, x, y);
        rig.mouse(MouseKind::Release, x, y);
    };
    click(&mut rig, '›');
    assert_eq!(rig.pages().page(), 1);
    click(&mut rig, '‹');
    assert_eq!(rig.pages().page(), 0);
    let before = rig.pages().zoom();
    click(&mut rig, '+');
    assert_ne!(rig.pages().zoom(), before);
    click(&mut rig, '%');
    assert_eq!(rig.pages().zoom(), Zoom::Whole);

    assert!(!rig.all().contains("On bees"));
    click(&mut rig, '◧');
    assert!(rig.all().contains("On bees") && rig.all().contains("Last words"), "{}", rig.all());
    let at = (0..y).find(|&y| rig.row(y).contains("Last words")).unwrap();
    rig.mouse(MouseKind::Press, 4, at);
    rig.mouse(MouseKind::Release, 4, at);
    assert_eq!(rig.pages().page(), 4);
    rig.write("t");
    assert!(!rig.all().contains("On bees"));
}

#[test]
fn two_clicks_select_a_word_of_a_paper_once_its_words_are_read() {
    let mut rig = Rig::with_pictures("paper-word");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    rig.click(20, 4);
    assert!(rig.pages().words().is_none());
    rig.click(20, 4);
    assert!(rig.pages().words().is_none() && rig.pages().selected_text().is_none());
    rig.settle();
    let words = rig.pages().selected_text();
    assert!(words.as_deref().is_some_and(|word| "The first page".contains(word)), "{words:?}");
}

#[test]
fn words_are_found_in_a_paper_and_copied_from_it() {
    let mut rig = Rig::with_pictures("paper-find");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    // its words are not read yet
    rig.write("/bee");
    rig.settle();
    assert!(rig.foot().ends_with("1 of 2"), "{}", rig.foot());
    assert_eq!(rig.pages().page(), 1);
    rig.press(KeyEvent::of(Key::Enter));
    assert!(rig.foot().ends_with("2 of 2") && rig.pages().page() == 2);
    rig.press(KeyEvent::of(Key::Escape));
    assert!(rig.foot().contains("3 / 5"), "{}", rig.foot());
    rig.write("2");
    rig.with(Widget::<Shell>::select_all);
    let copied = rig.with(|preview, _| match &preview.content {
        Content::Pages(pages) => pages.selected_text(),
        _ => None,
    });
    assert_eq!(copied.as_deref(), Some("Bees and\nbeans here"));
}

#[test]
fn a_drag_over_a_page_copies_its_words() {
    let mut rig = Rig::with_pictures("paper-drag");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    rig.mouse(MouseKind::Press, 2, 2);
    // its words are read once somebody begins to select
    rig.settle();
    rig.mouse(MouseKind::Motion, 56, 9);
    rig.settle();
    rig.mouse(MouseKind::Release, 56, 9);
    assert_eq!(rig.copied().as_deref(), Some("The first page"));
    rig.press(KeyEvent::of(Key::Escape));
    assert_eq!(rig.copied(), None);
}

#[test]
fn a_terminal_without_pictures_shows_the_words() {
    let mut rig = Rig::new("paper-text");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    assert!(rig.all().contains("── 1 ──") && rig.all().contains("The first page"), "{}", rig.all());
    assert!(rig.foot().contains("1 / 5"), "{}", rig.foot());
    let ink = |rig: &Rig, words: &str| {
        let row = (0..14).find(|&y| rig.row(y).contains(words)).unwrap();
        let screen = rig.ui.screen();
        let first = (0..60).filter_map(|x| screen.get(x, row)).find(|cell| cell.ch() != ' ');
        first.unwrap().fg
    };
    assert_ne!(ink(&rig, "── 1 ──"), ink(&rig, "The first page"));
    rig.write("5");
    assert!(rig.all().contains("The end") && rig.foot().contains("5_ / 5"), "{}", rig.all());
    rig.write("/bee");
    rig.settle();
    assert!(rig.foot().ends_with("of 2"), "{}", rig.foot());
}

#[test]
fn the_paragraphs_of_a_paper_wrap_at_any_width_whatever_is_pressed() {
    let mut rig = Rig::new("paper-wraps");
    let lines =
        ["Of all the words that stand in here on the page,", "the very last one is a needle"];
    // in type small enough for a paragraph of whole lines
    let text = pdf(&[&lines, &["Next"]], CHAPTERS, "").replace("/F 24 Tf 30 TL", "/F 10 Tf 12 TL");
    let book = rig.file("long.pdf", &text);
    rig.show(&book);
    rig.settle();
    let is_whole = |rig: &Rig| {
        let (all, w) = (rig.all(), rig.ui.size().w as usize);
        assert!(all.contains("Of all the words") && all.contains("needle"), "{all}");
        assert!(all.lines().all(|line| line.chars().count() < w), "{all}");
    };
    is_whole(&rig);
    assert!(rig.all().contains("the page, the very"), "one paragraph: {}", rig.all());
    rig.ui.resize(32, 14);
    rig.frame();
    is_whole(&rig);
    // a page has its whole in view with it, and a text file its long lines
    rig.write("w");
    is_whole(&rig);
    rig.ui.resize(44, 14);
    rig.frame();
    is_whole(&rig);
}

#[test]
fn a_paper_that_cannot_be_read_says_why() {
    let mut rig = Rig::new("paper-broken");
    let broken = rig.file("broken.pdf", "%PDF-1.4\nand nothing more\n");
    rig.show(&broken);
    rig.settle();
    assert!(rig.all().contains("It is damaged, or no PDF"), "{}", rig.all());
    let key = "0".repeat(64);
    let lock = format!("/ID[<00><00>]/Encrypt<</Filter/Standard/V 1/R 2/P -4/O<{key}>/U<{key}>>>");
    let locked = rig.file("locked.pdf", &pdf(BOOK, CHAPTERS, &lock));
    rig.show(&locked);
    rig.settle();
    assert!(rig.all().contains("It is locked with a password"), "{}", rig.all());
}

#[test]
fn the_first_page_of_the_next_paper_is_there_at_once() {
    let mut rig = Rig::with_pictures("paper-ahead");
    let [one, two] = ["one.pdf", "two.pdf"].map(|name| rig.book(name));
    rig.show(&one);
    rig.with(|preview, cx| preview.ahead(cx, std::slice::from_ref(&two)));
    rig.settle();
    rig.pass(SETTLE);
    rig.settle();
    assert_eq!(rig.widget().near.len(), 1);
    rig.show(&two);
    rig.frame();
    assert!(rig.pages().has(0), "without a job being run");
    assert!(rig.row(0).starts_with("¶  two.pdf"));
    rig.settle();
    assert!(rig.pages().has(0) && rig.pages().has(1));
}

#[test]
fn a_small_picture_of_the_first_page_stands_for_it_until_it_is_drawn() {
    let mut rig = Rig::with_pictures("paper-small");
    let book = rig.book("book.pdf");
    let thumbs = Thumbs::new(&rig.folder.join("cache"));
    thumbs.get(&book, "application/pdf", Edge::Normal, &Cancel::default()).unwrap();
    rig.show(&book);
    rig.ui.run_held_jobs();
    rig.frame();
    assert!(rig.pages().has_small() && !rig.pages().has(0));
    rig.settle();
    assert!(!rig.pages().has_small() && rig.pages().has(0));
}

#[test]
fn a_room_that_still_changes_is_not_drawn_for() {
    let mut rig = Rig::with_pictures("paper-room");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    rig.ui.resize(40, 14);
    rig.frame();
    rig.settle();
    assert!(!rig.pages().is_sharp(0) && rig.pages().has(0), "the old one stands in");
    rig.pass(REFIT);
    rig.settle();
    assert!(rig.pages().is_sharp(0));
}

#[test]
fn chapters_that_take_longer_come_beside_the_pages_later() {
    let mut rig = Rig::with_pictures("paper-chapters");
    rig.ui.resize(130, 14);
    rig.frame();
    let path = rig.book("book.pdf");
    let looked = load::look(&path, &rig.widget().types, &rig.widget().thumbs, &Cancel::default());
    let mut looked = looked.unwrap();
    let Body::Paper { contents, unread, .. } = &mut looked.body else { panic!("a paper") };
    (*contents, *unread) = (None, true);
    rig.with(|preview, cx| preview.place(cx, looked));
    rig.frame();
    assert!(rig.foot().contains("1 / 5") && !rig.all().contains("On bees"), "{}", rig.all());
    rig.settle();
    assert!(rig.all().contains("On bees") && rig.pages().is_sharp(0), "{}", rig.all());
}

#[test]
fn a_page_that_cannot_be_drawn_says_so() {
    let mut rig = Rig::with_pictures("paper-undrawn");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    assert!(!rig.all().contains("can't be drawn"));
    fs::write(&book, "gone").unwrap();
    rig.write("4");
    rig.frame();
    assert!(!rig.all().contains("can't be drawn"), "it is still being drawn");
    rig.settle();
    assert!(rig.all().contains("This page can't be drawn"), "{}", rig.all());
}

/// The same book with another page after the first one, one more chapter and a bee less.
fn anew(rig: &Rig, name: &str) {
    let mut pages = BOOK.to_vec();
    pages.insert(1, &["A new page"]);
    pages[3] = &["A wasp"];
    let chapters = [("Start", 0), ("News", 1), ("On bees", 2), ("Last words", 5)];
    rig.file(name, &pdf(&pages, &chapters, ""));
}

#[test]
fn a_paper_written_anew_stays_where_it_was_read() {
    let mut rig = Rig::with_pictures("paper-anew");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    rig.write("/bee");
    rig.settle();
    assert!(rig.foot().ends_with("1 of 2"), "{}", rig.foot());
    rig.press(KeyEvent::of(Key::Escape));
    rig.write("t+3");
    rig.settle();
    let zoom = rig.pages().zoom();
    assert!(rig.all().contains("On bees") && matches!(zoom, Zoom::By(_)), "{}", rig.all());
    rig.write("/bee");
    rig.settle();

    let at = rig.pages().page();
    anew(&rig, "book.pdf");
    rig.with(|preview, cx| preview.look_again(cx));
    rig.ui.run_held_jobs();
    rig.frame();
    assert!(rig.row(0).contains("6 pages") && rig.all().contains("News"), "{}", rig.all());
    assert_eq!((rig.pages().page(), rig.pages().zoom()), (at, zoom));
    assert!(rig.pages().has(at) && !rig.pages().is_sharp(at), "the old one stands in");
    rig.settle();
    assert!(rig.pages().is_sharp(at));
    // the words are those of the new one
    assert!(rig.foot().ends_with("1 of 1"), "{}", rig.foot());

    // one that has less pages by now
    rig.press(KeyEvent::of(Key::Escape));
    rig.write("6");
    rig.settle();
    rig.file("book.pdf", &pdf(&BOOK[..2], &CHAPTERS[..2], ""));
    rig.with(|preview, cx| preview.look_again(cx));
    rig.settle();
    assert!(rig.foot().contains("2 / 2") && rig.pages().is_sharp(1), "{}", rig.foot());
}

#[test]
fn the_text_of_a_paper_written_anew_stays_where_it_was_read() {
    let mut rig = Rig::new("paper-text-anew");
    let book = rig.book("book.pdf");
    rig.show(&book);
    // the number of a page may be typed before its text is there
    rig.ui.run_held_jobs();
    rig.frame();
    rig.write("3");
    rig.settle();
    assert!(rig.words(2).contains("── 3 ──"), "{}", rig.all());
    anew(&rig, "book.pdf");
    rig.with(|preview, cx| preview.look_again(cx));
    rig.ui.run_held_jobs();
    rig.frame();
    assert!(rig.words(2).contains("── 3 ──") && rig.all().contains("A bee"), "{}", rig.all());
    rig.settle();
    assert!(rig.words(2).contains("── 3 ──") && rig.foot().contains("3 / 6"), "{}", rig.all());
    assert!(rig.all().contains("beans here") && rig.all().contains("A wasp"), "{}", rig.all());
}

#[test]
fn a_paper_of_pictures_only_says_so_where_there_are_none() {
    let mut rig = Rig::new("paper-scan");
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    assert!(rig.all().contains("The first page"), "{}", rig.all());
    rig.file("book.pdf", &pdf(&[&[], &[]], &[], ""));
    rig.with(|preview, cx| preview.look_again(cx));
    rig.settle();
    assert!(rig.all().contains("Its pages have no text"), "{}", rig.all());
    // and shows its text again once it has some
    rig.book("book.pdf");
    rig.with(|preview, cx| preview.look_again(cx));
    rig.settle();
    assert!(rig.all().contains("The first page"), "{}", rig.all());
}

#[test]
fn in_the_viewer_the_bar_and_the_chapters_stand_on_its_ground() {
    let mut rig = Rig::with_pictures("paper-look");
    rig.with(|preview, _| preview.viewer = true);
    let book = rig.book("book.pdf");
    rig.show(&book);
    rig.settle();
    rig.write("t");
    let tones = Tones::of(&Theme::default());
    let (wide, y) = (rig.ui.size().w, rig.ui.size().h - 1);
    let ground = |rig: &Rig, x: i32, y: i32| rig.ui.screen().get(x, y).unwrap().bg;
    let column = |rig: &Rig, y: i32, sign: char| {
        rig.ui.screen().row_text(y).chars().position(|ch| ch == sign).expect("a sign") as i32
    };

    // one bar in the middle of its row, and nothing of another ground beside or on it
    let bar: Vec<i32> = (0..wide).filter(|&x| ground(&rig, x, y) == tones.body).collect();
    let (first, last) = (bar[0], bar[bar.len() - 1]);
    assert_eq!(bar.len() as i32, last - first + 1, "{}", rig.foot());
    assert!((first - (wide - 1 - last)).abs() <= 1, "{first} {last}");
    for x in (0..wide).filter(|x| !bar.contains(x)) {
        assert_eq!(ground(&rig, x, y), tones.stage, "column {x}");
    }

    // of the chapters only the one that is read lies on something
    let row = |rig: &Rig, words: &str| (0..y).find(|&at| rig.row(at).contains(words)).unwrap();
    assert_eq!(ground(&rig, 2, row(&rig, "Start")), tones.body);
    assert_eq!(ground(&rig, 2, row(&rig, "Last words")), tones.stage);

    // the line beside them stands on the same ground
    let line = column(&rig, row(&rig, "Start"), '│');
    assert_eq!(ground(&rig, line, row(&rig, "Start")), tones.stage);

    // a sign lights under the pointer and goes out with it
    let next = column(&rig, y, '›');
    let ink = |rig: &Rig| rig.ui.screen().get(next, y).unwrap().fg;
    rig.mouse(MouseKind::Motion, next, y);
    assert_eq!(ink(&rig), tones.accent);
    rig.mouse(MouseKind::Motion, next, 3);
    assert_eq!(ink(&rig), tones.text);
}
