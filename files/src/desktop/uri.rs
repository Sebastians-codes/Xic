//! `file://` addresses, byte for byte: a name need not be text.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// The address of an absolute path.
pub fn from_path(path: &Path) -> String {
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'()*+,=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The local path an address (or a plain absolute path) names; `None` for another
/// kind of address or another machine.
pub fn to_path(uri: &str) -> Option<PathBuf> {
    if uri.starts_with('/') {
        return Some(PathBuf::from(uri));
    }
    let rest = uri.strip_prefix("file:")?;
    let rest = match rest.strip_prefix("//") {
        Some(r) => r.strip_prefix("localhost").unwrap_or(r),
        None => rest,
    };
    if !rest.starts_with('/') {
        return None;
    }
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let bytes = decode(rest);
    (!bytes.contains(&0)).then(|| PathBuf::from(OsString::from_vec(bytes)))
}

/// The bytes meant by a text with `%20` and the like in it.
pub fn decode(text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let hex = |i: usize| b.get(i).and_then(|&c| (c as char).to_digit(16));
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn any_bytes_go_there_and_back() {
        let path = Path::new(OsStr::from_bytes(b"/a b/\xff#?%25\n.txt"));
        let uri = from_path(path);
        assert_eq!(uri, "file:///a%20b/%FF%23%3F%2525%0A.txt");
        assert_eq!(to_path(&uri).unwrap(), path);
    }

    #[test]
    fn only_local_addresses_are_paths() {
        assert_eq!(to_path("file://localhost/x").unwrap(), Path::new("/x"));
        assert_eq!(to_path("/x%20y").unwrap(), Path::new("/x%20y"));
        assert_eq!(to_path("file://other/x"), None);
        assert_eq!(to_path("sftp://h/x"), None);
        assert_eq!(to_path("file:///a%00b"), None);
    }
}
