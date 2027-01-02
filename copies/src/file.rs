//! What a file is, as far as its name tells. Pure.

use qxtui::text::syntax::for_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Folder,
    Picture,
    Film,
    Sound,
    Archive,
    Code,
    Paper,
    Other,
}

impl File {
    pub fn of(path: &str) -> Self {
        if path.ends_with('/') {
            return Self::Folder;
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let end = name.rsplit_once('.').filter(|(before, _)| !before.is_empty());
        match &*end.map_or("", |(_, end)| end).to_ascii_lowercase() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic" | "bmp" | "svg" | "ico"
            | "tif" | "tiff" | "jxl" | "xcf" | "kra" => Self::Picture,
            "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "mpg" | "mpeg" => Self::Film,
            "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" | "mid" => Self::Sound,
            "zip" | "tar" | "gz" | "xz" | "zst" | "bz2" | "7z" | "rar" | "deb" | "rpm" | "iso"
            | "jar" | "tgz" => Self::Archive,
            "txt" | "md" | "pdf" | "odt" | "ods" | "odp" | "doc" | "docx" | "xls" | "xlsx"
            | "ppt" | "pptx" | "epub" | "rtf" | "tex" | "csv" | "log" => Self::Paper,
            _ if for_path(name).is_some() => Self::Code,
            _ => Self::Other,
        }
    }
}

/// The folder a path is in, and its name there.
pub fn parted(path: &str) -> (&str, &str) {
    let name = path.trim_end_matches('/').rfind('/').map_or(0, |at| at + 1);
    let (folder, name) = path.split_at(name);
    let folder = if folder.len() > 1 { folder.trim_end_matches('/') } else { folder };
    // the root is its own name
    if name.is_empty() { ("", path) } else { (folder, name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_tells_what_it_is() {
        let of = |path| File::of(path);
        assert_eq!([of("/a/b/"), of("/a.d/b.PNG"), of("x.tar.gz")], {
            [File::Folder, File::Picture, File::Archive]
        });
        assert_eq!([of("main.rs"), of("notes.md"), of("/a.png/b"), of(".png")], {
            [File::Code, File::Paper, File::Other, File::Other]
        });
    }

    #[test]
    fn a_path_is_parted_at_its_name() {
        assert_eq!(parted("/home/me/a.png"), ("/home/me", "a.png"));
        assert_eq!(parted("/srv/b/"), ("/srv", "b/"));
        assert_eq!((parted("/b"), parted("/"), parted("b")), (("/", "b"), ("", "/"), ("", "b")));
    }
}
