//! A password as it is typed, on the lock or for a network: in one page of memory of its own, kept out of
//! swap and of core dumps as far as the kernel lets us, and wiped as it is
//! let go. It never moves, so no copy is left where it grew out of.

use std::ffi::c_char;
use std::sync::atomic::{compiler_fence, Ordering};

use memmap2::{Advice, MmapMut};

/// What PAM takes for an answer, its closing NUL not counted.
const MOST: usize = 511;

pub struct Secret {
    /// Zeros but for the text, so that it always ends in a NUL.
    page: MmapMut,
    len: usize,
}

/// Overwrites `bytes`, also when nobody reads them again.
pub fn wipe(bytes: &mut [u8]) {
    for b in bytes {
        // SAFETY: a valid, exclusive reference to one byte.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

impl Secret {
    pub fn new() -> std::io::Result<Self> {
        let page = MmapMut::map_anon(MOST + 1)?;
        // Both may be refused (a limit on locked memory): it is wiped anyway.
        let _ = page.lock();
        let _ = page.advise(Advice::DontDump);
        Ok(Self { page, len: 0 })
    }

    /// Adds `text` and wipes it. What does not fit is left out whole.
    pub fn push(&mut self, text: String) {
        let mut text = text.into_bytes();
        // (A NUL would end the password early.)
        if self.len + text.len() <= MOST && !text.contains(&0) {
            self.page[self.len..self.len + text.len()].copy_from_slice(&text);
            self.len += text.len();
        }
        wipe(&mut text);
    }

    /// Takes the last character away.
    pub fn pop(&mut self) {
        let start = (0..self.len).rev().find(|&i| self.page[i] & 0xC0 != 0x80).unwrap_or(0);
        wipe(&mut self.page[start..self.len]);
        self.len = start;
    }

    pub fn clear(&mut self) {
        wipe(&mut self.page[..]);
        self.len = 0;
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many characters it has.
    pub fn count(&self) -> usize {
        self.page[..self.len].iter().filter(|&&b| b & 0xC0 != 0x80).count()
    }

    /// (Whole characters are added and taken away: it is always text.)
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.page[..self.len]).unwrap_or_default()
    }

    /// As C reads it, for as long as it is neither changed nor let go.
    pub fn as_ptr(&self) -> *const c_char {
        self.page.as_ptr().cast()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CStr;

    use super::*;

    fn read(s: &Secret) -> &str {
        // SAFETY: the page ends in a NUL and outlives the borrow.
        unsafe { CStr::from_ptr(s.as_ptr()) }.to_str().unwrap()
    }

    fn typed(texts: &[&str]) -> Secret {
        let mut s = Secret::new().unwrap();
        texts.iter().for_each(|t| s.push(t.to_string()));
        s
    }

    #[test]
    fn what_is_typed_reads_back_and_counts_characters() {
        let s = typed(&["p", "ä", "ß", "1"]);
        assert_eq!((read(&s), s.as_str(), s.count()), ("päß1", "päß1", 4));
    }

    #[test]
    fn a_character_taken_away_leaves_nothing_behind() {
        let mut s = typed(&["a", "€"]);
        s.pop();
        assert_eq!((read(&s), s.as_str(), s.count()), ("a", "a", 1));
        assert!(s.page[1..].iter().all(|&b| b == 0));
        s.pop();
        s.pop();
        assert!(s.is_empty());
    }

    #[test]
    fn cleared_it_is_zeros() {
        let mut s = typed(&["secret"]);
        s.clear();
        assert!(s.is_empty() && s.page.iter().all(|&b| b == 0));
    }

    #[test]
    fn accepts_as_much_as_pam_takes() {
        let s = typed(&[&"x".repeat(MOST)]);
        assert_eq!((s.count(), read(&s).len()), (MOST, MOST));
    }

    #[test]
    fn rejects_more_than_pam_takes_and_a_nul() {
        let mut s = typed(&[&"x".repeat(MOST), "y"]);
        assert_eq!(s.count(), MOST);
        s.clear();
        s.push("a\0b".into());
        assert!(s.is_empty());
    }
}
