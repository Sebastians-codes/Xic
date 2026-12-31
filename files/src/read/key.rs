//! Names as people read them: big and small letters alike, accents aside, numbers by their value.

/// `name` for comparing: small letters, Latin ones without their accents. Bytes that are no text
/// stay as they are.
pub(super) fn fold(name: &[u8], out: &mut Vec<u8>) {
    if name.is_ascii() {
        out.extend(name.iter().map(u8::to_ascii_lowercase));
        return;
    }
    for chunk in name.utf8_chunks() {
        chunk.valid().chars().for_each(|c| fold_char(c, out));
        out.extend_from_slice(chunk.invalid());
    }
}

pub(super) fn fold_char(c: char, out: &mut Vec<u8>) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase() as u8);
        return;
    }
    for c in c.to_lowercase() {
        match plain(c) {
            Some(plain) => out.extend_from_slice(plain.as_bytes()),
            None => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
}

fn plain(c: char) -> Option<&'static str> {
    Some(match c {
        // the accents of a name written in pieces, as macOS does
        '\u{300}'..='\u{36f}' => "",
        'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'þ' => "th",
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

/// Bytes that compare as the names do for a reader: "file 9" before "file 10", "report.pdf"
/// before "report 2.pdf". `folded` is a scratch.
pub(super) fn sort_key(name: &[u8], folded: &mut Vec<u8>, out: &mut Vec<u8>) {
    folded.clear();
    fold(name, folded);
    let mut rest = &folded[..];
    if let [b'.', after @ ..] = rest {
        out.push(b'.');
        rest = after;
    }
    while let [first, after @ ..] = rest {
        if !first.is_ascii_digit() {
            // a name that ends here comes before one that goes on with a blank
            out.push(if *first == b'.' { 1 } else { *first });
            rest = after;
            continue;
        }
        let run = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        let (digits, after) = rest.split_at(run);
        let digits = &digits[digits.iter().take_while(|&&b| b == b'0').count()..];
        // the longer number is the bigger one, so its length goes first
        out.push(b'0');
        let mut len = digits.len();
        while len >= 255 {
            out.push(255);
            len -= 255;
        }
        out.push(len as u8);
        out.extend_from_slice(digits);
        rest = after;
    }
}

/// The sort keys of the entries, by slot.
#[derive(Default)]
pub(super) struct Keys {
    bytes: Vec<u8>,
    at: Vec<(u32, u32)>,
    unused: usize,
    folded: Vec<u8>,
}

impl Keys {
    pub fn set(&mut self, slot: u32, name: &[u8]) {
        let slot = slot as usize;
        if slot >= self.at.len() {
            self.at.resize(slot + 1, (0, 0));
        }
        self.unused += (self.at[slot].1 - self.at[slot].0) as usize;
        if self.unused > (1 << 20) + self.bytes.len() / 2 {
            let old = std::mem::take(&mut self.bytes);
            self.at[slot] = (0, 0);
            for at in &mut self.at {
                let from = self.bytes.len() as u32;
                self.bytes.extend_from_slice(&old[at.0 as usize..at.1 as usize]);
                *at = (from, self.bytes.len() as u32);
            }
            self.unused = 0;
        }
        let from = self.bytes.len() as u32;
        sort_key(name, &mut self.folded, &mut self.bytes);
        self.at[slot] = (from, self.bytes.len() as u32);
    }

    pub fn get(&self, slot: u32) -> &[u8] {
        let (from, to) = self.at[slot as usize];
        &self.bytes[from as usize..to as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        sort_key(name.as_bytes(), &mut Vec::new(), &mut out);
        out
    }

    #[test]
    fn names_stand_as_a_reader_expects_them() {
        let long = format!("n{}", "1".repeat(300));
        let longer = format!("n{}", "1".repeat(301));
        let names = [
            ".bashrc",
            ".Config",
            "1.txt",
            "2.txt",
            "10.txt",
            "_notes",
            "Ärger.txt",
            "Argument.txt",
            "IMG_9.jpg",
            "img_10.jpg",
            "IMG_0011.jpg",
            "n7",
            &long,
            &longer,
            "report.pdf",
            "report 2.pdf",
            "report 10.pdf",
            "Straße",
            "strasse 2",
            "Zoo",
            "zoo 1",
        ];
        for pair in names.windows(2) {
            assert!(key(pair[0]) < key(pair[1]), "{} before {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn letters_and_accents_count_alike() {
        assert_eq!(key("Éa"), key("ea"));
        assert_eq!(key("e\u{301}a"), key("éa"));
        assert_eq!(key("a01"), key("a1"));
        assert_eq!(key("0"), key("000"));
    }

    #[test]
    fn bytes_that_are_no_text_stay() {
        let mut out = Vec::new();
        fold(b"\xffA\xc3\x84", &mut out);
        assert_eq!(out, b"\xffaa");
    }

    #[test]
    fn keys_set_again_and_again_stay_right() {
        let mut keys = Keys::default();
        keys.set(0, b"First");
        for n in 0..200_000 {
            keys.set(1, format!("temporary {n}").as_bytes());
        }
        assert_eq!(keys.get(0), b"first");
        assert_eq!(keys.get(1), key("temporary 199999"));
        assert!(keys.bytes.len() < 4 << 20);
    }
}
