//! Regular expressions, the C library's own (POSIX extended), for renaming many.

use std::ffi::{CStr, CString};

/// The whole match and the nine groups a replacement can name.
const GROUPS: usize = 10;

pub(super) struct Pattern {
    /// Boxed: it must not move once compiled.
    compiled: Box<libc::regex_t>,
    locale: Utf8,
}

/// Names are UTF-8 as a rule, and `.` is to take a letter of one, not a byte of it.
struct Utf8(libc::locale_t);

impl Utf8 {
    fn new() -> Utf8 {
        // SAFETY: the name is a C string, and a null base asks for a new locale.
        Utf8(unsafe {
            libc::newlocale(libc::LC_CTYPE_MASK, c"C.UTF-8".as_ptr(), std::ptr::null_mut())
        })
    }

    /// Runs `what` with this as the thread's locale.
    fn with<T>(&self, what: impl FnOnce() -> T) -> T {
        if self.0.is_null() {
            return what();
        }
        // SAFETY: the locale is a live one of `newlocale`'s.
        let before = unsafe { libc::uselocale(self.0) };
        let done = what();
        // SAFETY: what `uselocale` gave is valid to give back.
        unsafe { libc::uselocale(before) };
        done
    }
}

impl Drop for Utf8 {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: made by `newlocale`, and no thread has it in use outside `with`.
            unsafe { libc::freelocale(self.0) };
        }
    }
}

impl Pattern {
    /// The error is the library's own words.
    pub fn new(pattern: &str) -> Result<Pattern, String> {
        let pattern = CString::new(pattern).map_err(|_| "a pattern can't hold a zero byte")?;
        let locale = Utf8::new();
        // SAFETY: an all-zero `regex_t` is a valid one to compile into.
        let mut compiled: Box<libc::regex_t> = Box::new(unsafe { std::mem::zeroed() });
        // SAFETY: both pointers are to live values of the types the call takes.
        let code = locale.with(|| unsafe {
            libc::regcomp(&mut *compiled, pattern.as_ptr(), libc::REG_EXTENDED)
        });
        if code == 0 {
            return Ok(Pattern { compiled, locale });
        }
        let mut message = [0u8; 200];
        // SAFETY: the buffer is as long as it is said to be.
        unsafe {
            libc::regerror(code, &*compiled, message.as_mut_ptr().cast(), message.len());
        }
        let message = CStr::from_bytes_until_nul(&message).unwrap_or(c"not a pattern");
        Err(message.to_string_lossy().into_owned())
    }

    /// Every match in `text` becomes `with`, where `$1` to `$9` are the groups, `$0` all that
    /// matched and `$$` a dollar.
    pub fn replace(&self, text: &[u8], with: &[u8]) -> Vec<u8> {
        let Ok(whole) = CString::new(text) else { return text.to_vec() };
        let mut out = Vec::with_capacity(text.len());
        let mut from = 0;
        // where the match before ended: nothing is matched again right there
        let mut ended = None;
        while from <= text.len() {
            let none = libc::regmatch_t { rm_so: -1, rm_eo: -1 };
            let mut groups = [none; GROUPS];
            // where to search, with what stands before still seen: `\b` asks for it
            groups[0] = libc::regmatch_t { rm_so: from as _, rm_eo: text.len() as _ };
            let before = if from == 0 { 0 } else { libc::REG_NOTBOL };
            let flags = libc::REG_STARTEND | before;
            // SAFETY: the range given lies in the C string, and the array is as long as it is
            // said to be.
            let code = self.locale.with(|| unsafe {
                let at = whole.as_ptr();
                libc::regexec(&*self.compiled, at, GROUPS, groups.as_mut_ptr(), flags)
            });
            if code != 0 {
                break;
            }
            let (start, end) = (groups[0].rm_so as usize, groups[0].rm_eo as usize);
            out.extend_from_slice(&text[from..start]);
            if start < end || ended != Some(start) {
                fill(&mut out, with, text, &groups);
            }
            ended = Some(end);
            from = end;
            // an empty match would be found here for ever: the next letter is passed over
            if start == end {
                let letter = text[end..].utf8_chunks().next();
                let long = letter.and_then(|c| c.valid().chars().next()).map_or(1, char::len_utf8);
                let next = (end + long).min(text.len());
                out.extend_from_slice(&text[end..next]);
                from = if end == text.len() { end + 1 } else { next };
            }
        }
        out.extend_from_slice(text.get(from..).unwrap_or_default());
        out
    }
}

impl Drop for Pattern {
    fn drop(&mut self) {
        // SAFETY: compiled in `new`, and freed only here.
        unsafe { libc::regfree(&mut *self.compiled) };
    }
}

fn fill(out: &mut Vec<u8>, with: &[u8], text: &[u8], groups: &[libc::regmatch_t; GROUPS]) {
    let mut rest = with;
    while let Some((&first, mut tail)) = rest.split_first() {
        match tail.first() {
            Some(&digit @ b'0'..=b'9') if first == b'$' => {
                let group = groups[usize::from(digit - b'0')];
                if group.rm_so >= 0 {
                    out.extend_from_slice(&text[group.rm_so as usize..group.rm_eo as usize]);
                }
                tail = &tail[1..];
            }
            Some(b'$') if first == b'$' => {
                out.push(b'$');
                tail = &tail[1..];
            }
            _ => out.push(first),
        }
        rest = tail;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_are_replaced_with_their_groups() {
        let run = |pattern: &str, with: &str, text: &str| {
            let out = Pattern::new(pattern).unwrap().replace(text.as_bytes(), with.as_bytes());
            String::from_utf8(out).unwrap()
        };
        assert_eq!(
            run("([0-9]+)-([a-z]+)", "$2 $1 $$ $0 $7", "12-ab 3-c"),
            "ab 12 $ 12-ab  c 3 $ 3-c "
        );
        assert_eq!(run("^a", "_", "aaa"), "_aa");
        assert_eq!(run("x*", "-", "äb"), "-ä-b-");
        assert_eq!(run("b*", "-", "abc"), "-a-c-");
        assert_eq!(run("\\bfoo", "x", "foofoo foo"), "xfoo x");
        assert_eq!(run("(o)\\b", "$1$1", "foo ofo"), "fooo ofoo");
        assert_eq!(run(".", "?", "äö€"), "???");
        assert!(Pattern::new("(").is_err());
    }
}
