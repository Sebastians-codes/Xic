//! A text in rows. Pure.

use std::ops::Range;

use qxtui::render::width;

use crate::item::shown;

/// Columns a tab goes on to the next one of.
const TAB: usize = 4;

/// The lines of a text as they can be shown: no tabs, and nothing a terminal would take for more
/// than letters.
pub fn lines(text: &str) -> Vec<String> {
    text.lines().map(clean).collect()
}

fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut wide = 0;
    for letter in line.chars() {
        if letter == '\t' {
            let blanks = TAB - wide % TAB;
            out.extend(std::iter::repeat_n(' ', blanks));
            wide += blanks;
            continue;
        }
        let letter = shown(letter);
        out.push(letter);
        wide += if letter.is_ascii() { 1 } else { wide_of(letter) as usize };
    }
    out
}

fn wide_of(letter: char) -> i32 {
    width::of_text(letter.encode_utf8(&mut [0; 4]))
}

/// The pieces of a line that each are a row: broken between words where there are some, and in code
/// that goes in far not right after that.
pub fn rows(line: &str, columns: i32) -> Vec<Range<usize>> {
    let columns = columns.max(2);
    if line.len() <= columns as usize && line.is_ascii() {
        return std::iter::once(0..line.len()).collect();
    }
    let mut rows = Vec::new();
    let (mut from, mut wide) = (0, 0);
    // after the last blank: its place in the line, and how wide the row is there
    let mut blank: Option<(usize, i32)> = None;
    for (at, letter) in line.char_indices() {
        let more = if letter.is_ascii() { 1 } else { wide_of(letter) };
        if wide + more > columns {
            let (next, before) = match blank.filter(|(_, wide)| *wide > columns / 3) {
                Some(blank) => blank,
                None => (at, wide),
            };
            rows.push(from..next);
            (from, wide) = (next, wide - before);
            blank = None;
        }
        wide += more;
        if letter == ' ' {
            blank = Some((at + 1, wide));
        }
    }
    rows.push(from..line.len());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str, columns: i32) -> Vec<String> {
        let cut = |line: String| -> Vec<String> {
            rows(&line, columns).into_iter().map(|row| line[row].to_owned()).collect()
        };
        lines(text).into_iter().flat_map(cut).collect()
    }

    #[test]
    fn a_line_breaks_between_words_and_a_long_word_where_it_has_to() {
        assert_eq!(of("the snow falls", 9), ["the snow ", "falls"]);
        assert_eq!(of("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(of("a bcdefghij", 6), ["a bcde", "fghij"], "little would be left of the row");
        assert_eq!(of("日本語です", 4), ["日本", "語で", "す"]);
    }

    #[test]
    fn lines_stay_and_what_is_no_letter_is_a_dot() {
        assert_eq!(of("a\r\n\n\tb\nc\u{1b}", 20), ["a", "", "    b", "c·"]);
        assert_eq!(lines("ab\tc\n日\td"), ["ab  c", "日  d"]);
        assert!(of("", 5).is_empty());
        // no width is too small to end
        assert_eq!(of("日本", 0), ["日", "本"]);
    }
}
