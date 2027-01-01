//! A text in rows of so many columns. Pure.

use qxtui::render::width;

use crate::item::shown;

/// Columns a tab goes on to the next one of.
const TAB: usize = 4;

/// The rows of a text, each as it is shown, and at which byte of the text it begins.
pub fn rows(text: &str, columns: i32) -> Vec<(usize, String)> {
    let columns = columns.max(2);
    let mut rows = Vec::new();
    let mut begin = 0;
    for line in text.split_inclusive('\n') {
        broken(line.trim_end_matches(['\n', '\r']), begin, columns, &mut rows);
        begin += line.len();
    }
    rows
}

/// A line in as many rows as it takes: broken between words where there are some, and in code that
/// goes in far not right after that.
fn broken(line: &str, begin: usize, columns: i32, rows: &mut Vec<(usize, String)>) {
    let mut row = String::new();
    let (mut from, mut wide) = (0, 0);
    // after the last blank: its place in the line and in the row, and how wide the row is there
    let mut blank: Option<(usize, usize, i32)> = None;
    for (at, letter) in line.char_indices() {
        let one: String = match letter {
            '\t' => " ".repeat(TAB - wide as usize % TAB),
            _ => shown(letter).into(),
        };
        let more = width::of_text(&one);
        if wide + more > columns {
            match blank.filter(|(_, _, wide)| *wide > columns / 3) {
                Some((next, cut, before)) => {
                    let rest = row.split_off(cut);
                    rows.push((begin + from, std::mem::replace(&mut row, rest)));
                    (from, wide) = (next, wide - before);
                }
                None => {
                    rows.push((begin + from, std::mem::take(&mut row)));
                    (from, wide) = (at, 0);
                }
            }
            blank = None;
        }
        row.push_str(&one);
        wide += more;
        if letter == ' ' || letter == '\t' {
            blank = Some((at + letter.len_utf8(), row.len(), wide));
        }
    }
    rows.push((begin + from, row));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str, columns: i32) -> Vec<String> {
        rows(text, columns).into_iter().map(|(_, row)| row).collect()
    }

    #[test]
    fn a_line_breaks_between_words_and_a_long_word_where_it_has_to() {
        assert_eq!(of("the snow falls", 9), ["the snow ", "falls"]);
        assert_eq!(of("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(of("a bcdefghij", 6), ["a bcde", "fghij"], "little would be left of the row");
        assert_eq!(of("日本語です", 4), ["日本", "語で", "す"]);
    }

    #[test]
    fn lines_stay_and_each_row_knows_where_it_begins() {
        assert_eq!(of("a\r\n\n\tb\nc\u{1b}", 20), ["a", "", "    b", "c·"]);
        assert_eq!(rows("ab cd\nef", 3), [(0, "ab ".into()), (3, "cd".into()), (6, "ef".into())]);
        assert!(of("", 5).is_empty());
        // no width is too small to end
        assert_eq!(of("日本", 0), ["日", "本"]);
    }
}
