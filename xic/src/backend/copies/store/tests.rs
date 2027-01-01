use super::*;

fn form(kind: &str, bytes: impl Into<Vec<u8>>) -> Form {
    Form {
        kind: kind.to_owned(),
        bytes: Arc::new(bytes.into()),
    }
}

fn names(kinds: &[&str]) -> Vec<String> {
    kinds.iter().map(|k| (*k).to_owned()).collect()
}

#[test]
fn asks_for_the_best_text_and_for_a_picture_only_where_there_is_none() {
    let asked = |kinds: &[&str]| {
        let kinds = names(kinds);
        wanted(&kinds)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let browser = ["text/plain", "text/html", "UTF8_STRING", "chromium/x"];
    assert_eq!(asked(&browser), ["UTF8_STRING", "text/html"]);
    // A picture in a browser has the page's piece of it beside it.
    let picture = ["text/html", "image/jpeg", "image/png"];
    assert_eq!(asked(&picture), ["image/png", "text/html"]);
    assert_eq!(asked(&["image/webp"]), ["image/webp"]);
    // A table's cells come with a picture of them.
    assert_eq!(asked(&["image/png", "text/plain"]), ["text/plain"]);
    let files = ["text/plain", FILES, GNOME_FILES];
    assert_eq!(asked(&files), [FILES, GNOME_FILES, "text/plain"]);
    assert!(asked(&["application/x-thing", "text/html"]).is_empty());
}

#[test]
fn a_password_is_never_asked_for_and_neither_is_what_was_put_there_from_here() {
    for not in [SECRET_KIND, OURS] {
        assert!(wanted(&names(&["text/plain;charset=utf-8", not])).is_empty());
    }
}

#[test]
fn the_same_copied_again_is_the_newest_and_no_second_one() {
    let mut store = Store::default();
    let text = |t: &str| vec![form("UTF8_STRING", t)];
    let one = store.add(text("one"), 10).unwrap().id;
    let two = store.add(text("two"), 20).unwrap().id;
    assert_eq!(
        store.add(text("one"), 30),
        Some(Added {
            id: one,
            gone: vec![]
        })
    );
    let list = |store: &Store| store.iter().map(|c| (c.id, c.when)).collect::<Vec<_>>();
    assert_eq!(list(&store), [(one, 30), (two, 20)]);
    assert_eq!(store.touch(two, 40).unwrap().id, two);
    assert_eq!(list(&store), [(two, 40), (one, 30)]);
    assert!(store.forget(one) && !store.forget(one) && store.touch(one, 50).is_none());
    assert_eq!(store.clear(), [two]);
    // A number is not given to another once its copy is gone.
    assert!(store.add(text("one"), 60).unwrap().id > two);
}

#[test]
fn nothing_but_blanks_is_no_copy() {
    let mut store = Store::default();
    assert_eq!(store.add(vec![form("UTF8_STRING", " \n")], 1), None);
    assert_eq!(store.add(vec![form(HTML, "<p>")], 1), None);
    assert_eq!(store.add(vec![], 1), None);
}

#[test]
fn the_oldest_go_when_there_are_too_many_or_they_are_too_large() {
    let mut store = Store::default();
    for n in 0..crate::config::COPIES_MOST {
        assert!(
            store
                .add(vec![form("TEXT", n.to_string())], 1)
                .unwrap()
                .gone
                .is_empty()
        );
    }
    assert_eq!(
        store.add(vec![form("TEXT", "more")], 1).unwrap().gone,
        [1_u64]
    );

    let mut store = Store::default();
    let large = |n: u8| vec![form(PNG, vec![n; COPIES_BYTES / 2])];
    let first = store.add(large(1), 1).unwrap().id;
    assert!(store.add(large(2), 1).unwrap().gone.is_empty());
    assert_eq!(
        store.add(vec![form("TEXT", "more")], 1).unwrap().gone,
        [first]
    );
}

#[test]
fn text_is_pasted_by_any_of_its_names_and_the_rest_by_its_own() {
    let forms = [form("UTF8_STRING", "words"), form(HTML, "<b>words</b>")];
    let names = offered(&forms);
    for name in ["text/plain", "text/plain;charset=utf-8", "STRING"] {
        assert!(names.contains(&name));
        assert_eq!(**pasted(&forms, name).unwrap(), b"words");
    }
    assert_eq!(**pasted(&forms, HTML).unwrap(), b"<b>words</b>");
    assert!(names.contains(&OURS) && pasted(&forms, OURS).is_none());
    assert!(pasted(&forms, PNG).is_none());
}

#[test]
fn files_are_told_from_links_and_are_never_cut_twice() {
    let list = "file:///home/me/a.txt\r\n";
    let gnome = form(GNOME_FILES, "cut\nfile:///home/me/a.txt");
    let (kind, forms) =
        sorted(vec![gnome, form("text/plain", "a.txt"), form(FILES, list)]).unwrap();
    assert_eq!((kind, &*forms[0].kind), (Kind::Files, FILES));
    let gnome = pasted(&forms, GNOME_FILES).unwrap();
    assert_eq!(**gnome, b"copy\nfile:///home/me/a.txt");

    let link = "https://example.org/";
    let (kind, forms) = sorted(vec![form(FILES, link), form("text/plain", link)]).unwrap();
    assert_eq!((kind, &*forms[0].kind), (Kind::Text, "text/plain"));
}

#[test]
fn a_picture_says_its_size() {
    let mut store = Store::default();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend([0, 0, 7, 128, 0, 0, 4, 56, 8, 6]);
    let id = store.add(vec![form(PNG, png)], 1).unwrap().id;
    assert_eq!(store.get(id).unwrap().pixels(), (1920, 1080));
    let cut = store
        .add(vec![form(PNG, *b"\x89PNG\r\n\x1a\n")], 1)
        .unwrap();
    assert_eq!(store.get(cut.id).unwrap().pixels(), (0, 0));
}

fn ids(store: &Store) -> Vec<u64> {
    store.iter().map(|c| c.id).collect()
}

#[test]
fn a_copy_goes_once_it_was_kept_long_enough() {
    let mut store = Store::default();
    let word = |word: &str| vec![form("TEXT", word)];
    for (n, when) in [("a", 100), ("b", 200), ("c", 300)] {
        store.add(word(n), when);
    }
    assert_eq!(store.outlived(u64::MAX), [], "the session goes on");
    assert_eq!(store.until_next(1000), None);
    let hour = Rules {
        most: 500,
        seconds: 3600,
    };
    assert_eq!(store.obey(hour, 3750), [1], "what is there already too");
    assert_eq!(store.until_next(3750), Some(50));
    // Used again it is as new.
    store.touch(2, 3760);
    assert_eq!(store.until_next(3760), Some(140));
    assert_eq!(store.outlived(3899), []);
    assert_eq!(store.outlived(3900), [3]);
    assert_eq!(store.outlived(10), [], "a clock that was set back");
    assert_eq!(store.outlived(9000), [2]);
    assert_eq!(store.until_next(9000), None);
}

#[test]
fn fewer_or_none_are_kept_as_the_user_wants() {
    let mut store = Store::default();
    for n in 0..5 {
        store.add(vec![form("TEXT", n.to_string())], n);
    }
    let most = |most| Rules { most, seconds: 0 };
    assert_eq!(store.obey(most(2), 9), [1, 2, 3]);
    let added = store.add(vec![form("TEXT", "more")], 9).unwrap();
    assert_eq!((added.gone, ids(&store)), (vec![4], vec![6, 5]));
    assert_eq!(store.obey(most(0), 9), [5, 6]);
    assert_eq!(store.add(vec![form("TEXT", "none")], 9), None);
}
