//! Where a book or a paper was left, for each way there is to close it.

use super::book::{put, small};
use super::paper::{BOOK, CHAPTERS};
use super::*;
use crate::testing::pdf;

impl Rig {
    /// Another preview over the same folder: with these `thumbs` one of the same program, else as
    /// if files was started anew.
    fn again(&self, thumbs: Option<Thumbs>) -> Self {
        let thumbs = thumbs.unwrap_or_else(|| Thumbs::new(&self.folder.join("cache")));
        let mut rig = Self::over(self.folder.clone(), thumbs);
        rig.ui.set_clock(Clock::Virtual(Duration::ZERO));
        rig.ui.hold_jobs();
        if self.keeper.is_some() {
            rig.keep_pictures();
        }
        rig
    }

    fn read(&mut self, path: &Path) {
        self.show(path);
        self.settle();
        self.pass(SETTLE);
        self.settle();
    }

    /// With the arrow keys, which go to other files unless there are none.
    fn down(&mut self, rows: usize) {
        self.with(|preview, _| preview.steps = false);
        (0..rows).for_each(|_| _ = self.press(KeyEvent::of(Key::Down)));
    }

    /// What is under the caption.
    fn text(&self) -> String {
        let rows = (1..self.ui.size().h - 1).map(|y| self.words(y) + "\n");
        rows.collect::<String>().trim_start().to_owned()
    }

    fn clear(&mut self) {
        self.with(|preview, cx| preview.clear(cx));
    }

    /// As at the end of the program.
    fn finish(&self) {
        self.widget().thumbs.shelf().finish();
    }

    fn list(&self) -> String {
        fs::read_to_string(self.folder.join("cache/files/reading")).unwrap_or_default()
    }

    /// The page and the row of it at the upper edge, and the size.
    fn at(&self) -> (usize, i32, Zoom) {
        let (page, share) = self.pages().stands();
        (page, (share * 1000.0).round() as i32, self.pages().zoom())
    }
}

#[test]
fn a_paper_opens_where_it_was_left_after_another_file_and_the_next_time() {
    let mut rig = Rig::with_pictures("left-paper");
    let (book, other) = (rig.book("book.pdf"), rig.book("other.pdf"));
    rig.read(&book);
    assert_eq!(rig.list(), "");
    rig.write("+3");
    rig.down(2);
    let left = rig.at();
    assert!(left.0 == 2 && left.1 > 0 && matches!(left.2, Zoom::By(_)), "{left:?}");

    rig.read(&other);
    // its size was a step of its own, and a file only shown is not one that was read
    assert_eq!(rig.at(), (0, 0, Zoom::Fit));
    rig.read(&book);
    assert_eq!(rig.at(), left);
    assert!(rig.pages().is_sharp(2), "the page is drawn");

    rig.finish();
    assert_eq!(rig.list().lines().count(), 1, "{}", rig.list());
    let mut next = rig.again(None);
    next.read(&book);
    assert_eq!(next.at(), left);
    assert!(next.foot().contains("3 / 5"), "{}", next.foot());

    // the first page is a place too
    next.press(KeyEvent::of(Key::Home));
    next.finish();
    let mut last = next.again(None);
    last.read(&book);
    assert_eq!(last.at(), (0, 0, left.2));
}

#[test]
fn a_place_outlives_a_program_that_is_killed() {
    // a terminal without pictures: a paper is its text there
    let mut rig = Rig::new("left-killed");
    let lines: Vec<String> = (1..=40).map(|line| format!("Line {line}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let paper = rig.file("paper.pdf", &pdf(&[&["One"], &lines, &["Three"]], &[("One", 0)], ""));
    let book = put(&rig, "small.epub", &small());
    rig.read(&paper);
    rig.write("2");
    rig.down(7);
    let paper_left = rig.text();
    assert!(paper_left.starts_with("Line"), "{paper_left}");
    rig.read(&book);
    // a paragraph at the top, not the blank row before it, for which its place would be the same
    rig.down(41);
    let book_left = rig.text();
    assert!(book_left.contains("Paragraph"), "{book_left}");

    // nothing is closed, nothing told of an end: the list is there by itself
    rig.wait_for("the list", |rig| rig.list().lines().count() == 2);
    let mut next = rig.again(None);
    next.read(&paper);
    assert_eq!(next.text(), paper_left);
    next.read(&book);
    assert_eq!(next.text(), book_left);
}

#[test]
fn a_paper_that_got_shorter_opens_at_its_last_page() {
    let mut rig = Rig::with_pictures("left-shorter");
    let book = rig.book("book.pdf");
    rig.read(&book);
    rig.write("5");
    rig.finish();
    rig.file("book.pdf", &pdf(&BOOK[..2], &CHAPTERS[..2], ""));
    let mut next = rig.again(None);
    next.read(&book);
    assert!(next.foot().contains("2 / 2"), "{}", next.foot());
}

#[test]
fn only_going_somewhere_is_remembered() {
    let mut rig = Rig::with_pictures("left-idle");
    let book = rig.book("book.pdf");
    rig.read(&book);
    rig.write("3");
    rig.down(3);
    rig.finish();
    let mut idle = rig.again(None);
    idle.read(&book);
    let before = idle.at();
    rig.write("5");
    rig.finish();
    let list = rig.list();
    assert!(list.starts_with("p 4 0.0000 - -\t"), "{list}");

    // another window gets a new size and the file new pages: nobody went anywhere in it
    idle.ui.resize(44, 11);
    idle.frame();
    idle.pass(REFIT);
    idle.settle();
    assert_ne!(idle.at(), before, "what is at the upper edge is another line by now");
    idle.file("book.pdf", &pdf(&BOOK[..2], &CHAPTERS[..2], ""));
    idle.with(|preview, cx| preview.look_again(cx));
    idle.settle();
    assert!(idle.foot().contains("2 / 2"), "{}", idle.foot());
    idle.clear();
    idle.finish();
    assert_eq!(idle.list(), list);
}

#[test]
fn the_large_view_goes_on_from_the_pane_with_a_size_of_its_own() {
    let mut pane = Rig::with_pictures("left-large");
    let book = pane.book("book.pdf");
    pane.read(&book);
    pane.write("4");
    let thumbs = pane.widget().thumbs.clone();
    pane.clear();
    let mut large = pane.again(Some(thumbs));
    large.with(|preview, _| preview.viewer = true);
    large.read(&book);
    assert_eq!(large.at(), (3, 0, Zoom::Fit));
    large.write("++2");
    let zoom = large.pages().zoom();
    large.clear();
    pane.read(&book);
    assert_eq!(pane.at(), (1, 0, Zoom::Fit));
    large.read(&book);
    assert_eq!(large.at(), (1, 0, zoom));
}

#[test]
fn the_page_the_next_paper_was_left_at_is_there_at_once() {
    let mut rig = Rig::with_pictures("left-ahead");
    let [one, two] = ["one.pdf", "two.pdf"].map(|name| rig.book(name));
    rig.read(&two);
    rig.write("4");
    rig.read(&one);
    rig.with(|preview, cx| preview.ahead(cx, std::slice::from_ref(&two)));
    rig.settle();
    rig.show(&two);
    rig.frame();
    assert!(rig.pages().page() == 3 && rig.pages().has(3), "without a job being run");
}
