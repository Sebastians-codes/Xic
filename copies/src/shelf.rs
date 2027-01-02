//! Every copy there is, the newest first, as the keeper tells of them. Pure.

use desk::copies::{Copy, Rules, Told};

use crate::item::Item;

#[derive(Default)]
pub struct Shelf {
    items: Vec<Item>,
    /// The words that are looked for, in lower case.
    words: Vec<String>,
    /// The one on the clipboard.
    pub now: Option<u64>,
    /// All that were there before are known.
    pub is_all: bool,
    pub rules: Option<Rules>,
}

impl Shelf {
    pub fn told(&mut self, told: &Told) {
        match told {
            Told::Copy(copy) => self.put(copy.clone()),
            Told::Gone(id) => self.items.retain(|item| item.copy.id != *id),
            Told::Now(now) => self.now = *now,
            Told::All => self.is_all = true,
            Told::Rules(rules) => self.rules = Some(*rules),
            Told::Whole(..) | Told::Taken(_) | Told::Lost(_) => {}
        }
    }

    /// One that was copied again is the newest again.
    fn put(&mut self, copy: Copy) {
        let before = self.items.iter().position(|item| item.copy.id == copy.id);
        let item = match before.map(|at| self.items.remove(at)) {
            // what is known of its whole stays
            Some(mut item) => {
                item.is_again(copy);
                item
            }
            None => {
                let mut item = Item::of(copy);
                item.seek(&self.words);
                item
            }
        };
        self.items.insert(0, item);
    }

    /// Looks for these from now on. Texts are long, so each is gone through once and not for every
    /// frame.
    pub fn seek(&mut self, words: Vec<String>) {
        self.words = words;
        self.items.iter_mut().for_each(|item| item.seek(&self.words));
    }

    pub fn words(&self) -> &[String] {
        &self.words
    }

    /// All of a text is known now.
    pub fn is_known(&mut self, id: u64, whole: &str) {
        if let Some(item) = self.items.iter_mut().find(|item| item.copy.id == id) {
            item.is_known(whole);
            item.seek(&self.words);
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|item| item.copy.id == id)
    }

    /// Those that have all the words in them, by where they are.
    pub fn found(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.is_found)
    }
}

/// What is typed as the words that are looked for.
pub fn words(typed: &str) -> Vec<String> {
    typed.to_lowercase().split_whitespace().map(str::to_owned).collect()
}

/// Where the words are in a line, in order and none in another.
pub fn places(line: &str, words: &[String]) -> Vec<std::ops::Range<usize>> {
    let low = line.to_lowercase();
    if low.len() != line.len() {
        // a few letters are longer in lower case: then it is not known where they are
        return Vec::new();
    }
    let mut places: Vec<_> = words
        .iter()
        .flat_map(|word| low.match_indices(&**word).map(|(at, found)| at..at + found.len()))
        .filter(|place| line.is_char_boundary(place.start) && line.is_char_boundary(place.end))
        .collect();
    places.sort_by_key(|place| (place.start, usize::MAX - place.end));
    let mut end = 0;
    places.retain(|place| {
        let free = place.start >= end;
        end = if free { place.end } else { end };
        free
    });
    places
}

#[cfg(test)]
mod tests {
    use desk::copies::Kind;

    use super::*;
    use crate::item::tests::copy;

    fn ids(shelf: &Shelf) -> Vec<u64> {
        shelf.items().iter().map(|item| item.copy.id).collect()
    }

    #[test]
    fn the_newest_comes_first_and_one_copied_again_is_the_newest() {
        let mut shelf = Shelf::default();
        for id in 1..=3 {
            shelf.told(&Told::Copy(copy(id, Kind::Text, &format!("text {id}"))));
        }
        shelf.told(&Told::Now(Some(3)));
        shelf.told(&Told::All);
        assert_eq!((ids(&shelf), shelf.now, shelf.is_all), (vec![3, 2, 1], Some(3), true));
        shelf.is_known(1, "text 1 and snow");
        shelf.told(&Told::Copy(Copy { when: 9, ..copy(1, Kind::Text, "text 1") }));
        assert_eq!(ids(&shelf), [1, 3, 2]);
        assert_eq!(shelf.get(1).unwrap().copy.when, 9);
        shelf.told(&Told::Gone(3));
        assert_eq!(ids(&shelf), [1, 2]);
        let found = |shelf: &Shelf| shelf.found().map(|item| item.copy.id).collect::<Vec<u64>>();
        shelf.seek(words(" SNOW "));
        assert_eq!(found(&shelf), [1], "what is known of its whole stays");
        // one that comes, or is known only now, is looked through as well
        shelf.told(&Told::Copy(copy(4, Kind::Text, "Snow")));
        shelf.is_known(2, "text 2 and snow");
        assert_eq!(found(&shelf), [4, 1, 2]);
        shelf.seek(Vec::new());
        assert_eq!(found(&shelf), [4, 1, 2]);
    }

    #[test]
    fn words_are_marked_where_they_are_and_none_twice() {
        let of = |line, typed| -> Vec<&str> {
            places(line, &words(typed)).into_iter().map(|place| &line[place]).collect()
        };
        assert_eq!(of("Let it snow, let", "let"), ["Let", "let"]);
        assert_eq!(of("letter", "let lette tt"), ["lette"]);
        assert!(of("a", "").is_empty());
        assert!(of("İa", "a").is_empty(), "its letters are not where they seem");
    }
}
