//! Pictures, video and sound, read by ffmpeg as a child process that writes to a pipe.
//!
//! What a file is comes from [`Kind::of`](super::kind::Kind::of), and ffmpeg is told to read it as
//! that and nothing else: left to guess it would follow a playlist to other files.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use qxtui::core::Cancel;
use qxtui::terminal::pictures::Still;
use qxtui::{Color, Point, Size};

use super::cut;
use super::front::Front;
use super::header;
use super::kind::Format;
use super::thumbs::png;
use super::tool::{self, Failed, Limits, MEDIA};

pub(super) const UNREADABLE: &str = "ffmpeg finds nothing in it that it can show";

/// What ffmpeg calls the reader of a format.
fn demuxer(format: Format) -> &'static str {
    match format {
        // the one in front of its layers is one too
        Format::Png | Format::Shots => "png_pipe",
        Format::Jpeg => "jpeg_pipe",
        Format::Webp => "webp_pipe",
        Format::Bmp => "bmp_pipe",
        Format::Tiff => "tiff_pipe",
        Format::Ico => "ico",
        Format::Psd => "psd_pipe",
        Format::Jxl => "jpegxl_pipe",
        Format::Svg => "svg_pipe",
        Format::Gif => "gif",
        Format::Matroska => "matroska",
        Format::Mp4 | Format::Avif | Format::Heif => "mov",
        Format::Avi => "avi",
        Format::MpegTs => "mpegts",
        Format::Mp3 => "mp3",
        Format::Flac => "flac",
        Format::Wav => "wav",
        Format::Ogg => "ogg",
        Format::Aac => "aac",
    }
}

/// Has a photo read at a half, a quarter or an eighth of its size, as long as that is not less than
/// `least`: most of the work of reading a JPEG is left out then.
fn lighter(command: &mut Command, format: Format, look: &Look, least: (f64, f64)) {
    let times = (look.width / least.0).min(look.height / least.1);
    if format == Format::Jpeg && times >= 2.0 {
        command.args(["-lowres", &(times.log2() as u32).min(3).to_string()]);
    }
}

/// `file:` keeps a name from being read as an option or as another protocol.
fn input(command: &mut Command, format: Format, path: &Path) {
    let front = (format == Format::Shots).then(|| Front::of(path)).flatten();
    let (by, mut url) = match front {
        Some(Front { at, .. }) => {
            let part = format!("subfile,,start,{},end,{},,:file:", at.start, at.end);
            ("file,subfile", OsString::from(part))
        }
        None => ("file", OsString::from("file:")),
    };
    url.push(path);
    command.args(["-protocol_whitelist", by, "-f", demuxer(format), "-i"]).arg(url);
}

/// What there is in a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// The moving picture, else the picture, else a song's cover.
    pub picture: Option<Look>,
    /// Seconds; `None` for what has no length.
    pub length: Option<f64>,
    pub sound: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// What there is to say of its sound, a name and a value each.
    pub details: Vec<(&'static str, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// As it is to be seen: turned and stretched as the file says.
    pub width: f64,
    pub height: f64,
    /// Frames a second; `None` when it doesn't move.
    pub rate: Option<f64>,
    /// ffmpeg's number for the tiles it is put together from, as phones store their photos.
    pub tiles: Option<u32>,
}

fn ratio(text: &str, between: char) -> Option<f64> {
    let (a, b) = text.split_once(between)?;
    let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
    (a > 0.0 && b > 0.0).then(|| a / b)
}

pub fn probe(path: &Path, format: Format, cancel: &Cancel) -> Result<Info, Failed> {
    if let Some(look) = header::look(path, format) {
        return Ok(Info { picture: Some(look), ..Info::default() });
    }
    let info = ask_ffprobe(path, format, cancel)?;
    // it names a stream also where it can't make out what is in it
    if info.picture.is_none() && !info.sound {
        return Err(Failed::Because(UNREADABLE.into()));
    }
    Ok(info)
}

pub(super) fn ask_ffprobe(path: &Path, format: Format, cancel: &Cancel) -> Result<Info, Failed> {
    let entries = "stream=codec_type,width,height,sample_aspect_ratio,avg_frame_rate,\
                   codec_name,sample_rate,channels,bits_per_raw_sample,bits_per_sample\
                   :stream_disposition=attached_pic:stream_side_data=rotation\
                   :frame_side_data=rotation\
                   :stream_tags=title,artist,album,track,date,genre\
                   :format=duration,bit_rate:format_tags=title,artist,album,track,date,genre";
    // an older ffprobe has no groups, and refuses to answer when asked for them
    let groups = if matches!(format, Format::Avif | Format::Heif) {
        ":stream_group=index,type:stream_group_component=width,height\
         :stream_group_disposition=default:stream_group_side_data=rotation"
    } else {
        ""
    };
    let arguments = |command: &mut Command| {
        // a photo's turn is on its frame, not on its stream
        command.args(["-v", "error", "-read_intervals", "%+#1"]);
        command.args(["-show_entries", &format!("{entries}{groups}"), "-of", "default"]);
        input(command, format, path);
    };
    let limits = Limits { bytes: 1 << 20, memory: MEDIA, ..Limits::default() };
    let said = tool::output("ffprobe", arguments, limits, cancel)?;
    Ok(read_probe(&String::from_utf8_lossy(&said), format))
}

/// Reads the parts ffprobe writes for groups of streams: the picture that one of them is the
/// tiles of. The streams are named in there too, and once more after them.
fn read_tiles(groups: &str) -> Option<Look> {
    groups.split("[STREAM_GROUP]").skip(1).find_map(|group| {
        let group = group.split("[STREAM]").next()?;
        let value = |key: &str| {
            let mut values = group.lines().filter_map(|l| l.strip_prefix(key)?.strip_prefix('='));
            values.next().map(str::trim)
        };
        let number = |key| value(key).and_then(|v| v.parse::<f64>().ok());
        // the others are what belongs to the picture: how far away things are, how bright
        if value("type") != Some("Tile Grid") || value("DISPOSITION:default") != Some("1") {
            return None;
        }
        let size = (number("width")?, number("height")?);
        let (width, height) = turned(size, number("rotation"));
        let tiles = value("index")?.parse().ok();
        (width >= 1.0 && height >= 1.0).then_some(Look { width, height, rate: None, tiles })
    })
}

/// The size of a picture that is to be turned by so many degrees.
fn turned((width, height): (f64, f64), rotation: Option<f64>) -> (f64, f64) {
    let lies = rotation.is_some_and(|turn| (turn.abs() % 180.0 - 90.0).abs() < 1.0);
    if lies { (height, width) } else { (width, height) }
}

/// ffprobe writes a part per stream and one for the whole file, a `key=value` a line.
fn read_probe(said: &str, format: Format) -> Info {
    let (groups, said) = said.rsplit_once("[/STREAM_GROUP]").unwrap_or(("", said));
    let mut info = Info { picture: read_tiles(groups), ..Info::default() };
    let tiled = info.picture.is_some();
    let (mut made, mut heard) = (Vec::new(), Vec::new());
    let mut tags = Tags::default();
    for part in said.split("[/STREAM]") {
        let value = |key: &str| {
            let mut values = part.lines().filter_map(|l| l.strip_prefix(key)?.strip_prefix('='));
            values.next().map(str::trim).filter(|v| !v.is_empty() && *v != "N/A")
        };
        let number = |key| value(key).and_then(|v| v.parse::<f64>().ok());
        match value("codec_type") {
            Some("audio") if info.sound => {}
            Some("audio") => {
                info.sound = true;
                (made, heard) = sound(value);
                // Ogg has them on the stream
                tags.read(value);
            }
            Some("video") if tiled => {}
            Some("video") => {
                let cover = value("DISPOSITION:attached_pic") == Some("1");
                let moves = info.picture.is_some_and(|picture| picture.rate.is_some());
                let (Some(mut width), Some(height)) = (number("width"), number("height")) else {
                    continue;
                };
                if moves || (cover && info.picture.is_some()) || width < 1.0 || height < 1.0 {
                    continue;
                }
                width *= value("sample_aspect_ratio").and_then(|v| ratio(v, ':')).unwrap_or(1.0);
                let (width, height) = turned((width, height), number("rotation"));
                let rate = value("avg_frame_rate").and_then(|v| ratio(v, '/')).unwrap_or(25.0);
                let rate = (!cover && moving(format)).then_some(rate);
                info.picture = Some(Look { width, height, rate, tiles: None });
            }
            _ => {
                info.length = number("duration").filter(|_| moving(format) || info.sound);
                tags.read(value);
                let rate = number("bit_rate").filter(|rate| *rate >= 1000.0);
                made.extend(rate.map(|rate| format!("{:.0} kb/s", rate / 1000.0)));
            }
        }
    }
    if info.sound {
        let words = |words: Vec<String>| Some(words.join(" · ")).filter(|words| !words.is_empty());
        let named = NAMES.iter().zip(&tags.0).map(|((name, _), value)| (*name, value.clone()));
        let all = named.chain([("Format", words(made)), ("Sound", words(heard))]);
        info.details = all.filter_map(|(name, value)| Some((name, value?))).collect();
    }
    let [title, artist, album, ..] = tags.0;
    (info.title, info.artist, info.album) = (title, artist, album);
    info
}

/// The tags shown, by the names people and files have for them.
const NAMES: [(&str, &str); 6] = [
    ("Title", "title"),
    ("Artist", "artist"),
    ("Album", "album"),
    ("Track", "track"),
    ("Year", "date"),
    ("Genre", "genre"),
];

#[derive(Default)]
struct Tags([Option<String>; NAMES.len()]);

impl Tags {
    fn read<'a>(&mut self, value: impl Fn(&str) -> Option<&'a str>) {
        for ((_, key), tag) in NAMES.iter().zip(&mut self.0) {
            let read = value(&format!("TAG:{key}"));
            let read = read.or_else(|| value(&format!("TAG:{}", key.to_uppercase())));
            if let Some(read) = read {
                // a name may hold anything, also what would move the cursor
                *tag = Some(read.chars().filter(|c| !c.is_control()).collect());
            }
        }
    }
}

/// How a stream of sound is written, and what it holds: how often and how finely it was
/// measured, for how many ears.
fn sound<'a>(value: impl Fn(&str) -> Option<&'a str>) -> (Vec<String>, Vec<String>) {
    let codec = value("codec_name").map(|codec| match codec {
        codec if codec.starts_with("pcm_") => "PCM".to_owned(),
        "vorbis" => "Vorbis".to_owned(),
        "opus" => "Opus".to_owned(),
        codec => codec.to_uppercase(),
    });
    let rate = value("sample_rate").and_then(|rate| rate.parse::<f64>().ok());
    let rate = rate.map(|rate| format!("{} kHz", (rate / 100.0).round() / 10.0));
    let bits = value("bits_per_raw_sample").filter(|bits| *bits != "0");
    let bits = bits.or_else(|| value("bits_per_sample").filter(|bits| *bits != "0"));
    let bits = bits.map(|bits| format!("{bits} bit"));
    let channels = value("channels").map(|channels| match channels {
        "1" => "mono".to_owned(),
        "2" => "stereo".to_owned(),
        "6" => "5.1".to_owned(),
        "8" => "7.1".to_owned(),
        many => format!("{many} channels"),
    });
    (codec.into_iter().collect(), [rate, bits, channels].into_iter().flatten().collect())
}

fn moving(format: Format) -> bool {
    use Format::{Avi, Gif, Matroska, Mp4, MpegTs, Ogg};
    matches!(format, Avi | Gif | Matroska | MpegTs | Mp4 | Ogg)
}

/// Where a picture goes: the cells it takes, the pixels made for them, and how many of those
/// the picture itself covers. The rest is see-through.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    pub cells: Size,
    pub pixels: Size,
    pub image: Size,
    /// Where the picture's upper left corner is among the pixels.
    pub at: Point,
}

/// Fits a picture into `room` cells, with at most as many pixels as `limit` where that is given.
pub fn fit(look: &Look, room: Size, cell: Size, limit: Option<Size>) -> Fit {
    let cell = if cell.w > 0 && cell.h > 0 { cell } else { Size::new(8, 16) };
    let (wide, high) = (f64::from(room.w * cell.w), f64::from(room.h * cell.h));
    let scale = (wide / look.width).min(high / look.height);
    let image = (look.width * scale, look.height * scale);
    let cells = Size::new(
        ((image.0 / f64::from(cell.w) - 0.01).ceil() as i32).clamp(1, room.w.max(1)),
        ((image.1 / f64::from(cell.h) - 0.01).ceil() as i32).clamp(1, room.h.max(1)),
    );
    let pixels = (f64::from(cells.w * cell.w), f64::from(cells.h * cell.h));
    let shrink = limit.map_or(1.0, |most| {
        (f64::from(most.w) / pixels.0).min(f64::from(most.h) / pixels.1).min(1.0)
    });
    let whole = |v: f64| ((v * shrink) as i32).max(1);
    let image = Size::new(whole(image.0), whole(image.1));
    let pixels = Size::new(whole(pixels.0).max(image.w), whole(pixels.1).max(image.h));
    let at = Point::new((pixels.w - image.w) / 2, (pixels.h - image.h) / 2);
    Fit { cells, pixels, image, at }
}

/// The file to read and what is to be done with its picture.
fn picture(command: &mut Command, format: Format, path: &Path, look: Option<&Look>, filter: &str) {
    let Some(tiles) = look.and_then(|look| look.tiles) else {
        input(command, format, path);
        command.args(["-map", "0:v:0", "-vf", filter]);
        return;
    };
    // it would turn each tile where it is; the whole picture is turned in any case
    command.arg("-noautorotate");
    input(command, format, path);
    command.args(["-filter_complex", &format!("[0:g:{tiles}]{filter}")]);
}

/// ffmpeg writing frames of `fit.pixels`, four bytes a pixel, the picture at its place: from
/// `from` seconds on so many a second, or only one.
pub(super) fn decoder(
    format: Format,
    path: &Path,
    look: Option<&Look>,
    fit: Fit,
    from: f64,
    rate: Option<f64>,
) -> Command {
    let mut command = Command::new("ffmpeg");
    command.args(["-nostdin", "-v", "error"]);
    if rate.is_some() {
        // a thread per core holds as many frames back before the first one comes out; four
        // keep up with any video that is played here
        command.args(["-threads", "4"]);
    }
    if from > 0.0 {
        // half a frame early: rounding must not step past the frame wanted
        let from = (from - rate.map_or(0.0, |rate| 0.5 / rate)).max(0.0);
        command.args(["-ss", &format!("{from:.3}")]);
    }
    if format == Format::Gif && rate.is_some() {
        // as often as the file says, mostly for ever
        command.args(["-ignore_loop", "0"]);
    }
    if let Some(look) = look {
        let least = (f64::from(fit.image.w), f64::from(fit.image.h));
        lighter(&mut command, format, look, least);
    }
    let steady = rate.map_or_else(String::new, |rate| format!("fps={rate:.4}:start_time=0,"));
    let filter = format!(
        "{steady}scale={}:{},format=rgba,pad={}:{}:{}:{}:color=black@0",
        fit.image.w, fit.image.h, fit.pixels.w, fit.pixels.h, fit.at.x, fit.at.y
    );
    picture(&mut command, format, path, look, &filter);
    if rate.is_none() {
        command.args(["-frames:v", "1"]);
    }
    command.args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    command
}

/// ffmpeg writing the sound from `from` seconds on: two channels of 16 bits, 48000 times a
/// second.
pub(super) fn hearer(format: Format, path: &Path, from: f64) -> Command {
    let mut command = Command::new("ffmpeg");
    command.args(["-nostdin", "-v", "error"]);
    if from > 0.0 {
        command.args(["-ss", &format!("{from:.3}")]);
    }
    input(&mut command, format, path);
    // sound that begins after the picture has silence put before it
    command.args(["-map", "0:a:0", "-vn", "-af", "aresample=async=1:first_pts=0"]);
    command.args(["-f", "s16le", "-ac", "2", "-ar", "48000", "pipe:1"]);
    command
}

/// A PNG of the picture, a frame of the video or the song's cover, `side` pixels at most and
/// never larger than it is.
pub fn small(
    path: &Path,
    format: Format,
    side: i32,
    limits: Limits,
    cancel: &Cancel,
) -> Result<Vec<u8>, Failed> {
    let limits = Limits { memory: MEDIA, ..limits };
    let filter = format!(
        "scale='min(iw,{side})':'min(ih,{side})':force_original_aspect_ratio=decrease,format=rgba"
    );
    let look = match format {
        Format::Avif | Format::Heif => probe(path, format, cancel)?.picture,
        _ => header::look(path, format),
    };
    // most pictures are unpacked by one thread, and starting more only costs; for a video more
    // than a few hold more frames and are no faster
    let several = moving(format) || matches!(format, Format::Avif | Format::Heif);
    let threads = if several { "4" } else { "1" };
    let shot = |from: Option<&str>| {
        let arguments = |command: &mut Command| {
            command.args(["-nostdin", "-v", "error", "-filter_threads", "1", "-threads", threads]);
            if let Some(from) = from {
                command.args(["-ss", from]);
            }
            if let Some(look) = &look {
                let shrink = (f64::from(side) / look.width.max(look.height)).min(1.0);
                lighter(command, format, look, (look.width * shrink, look.height * shrink));
            }
            picture(command, format, path, look.as_ref(), &filter);
            command.args(["-frames:v", "1"]);
            command.args(["-f", "image2pipe", "-c:v", "png", "pipe:1"]);
        };
        let png = tool::output("ffmpeg", arguments, limits, cancel)?;
        if png.is_empty() { Err(Failed::Because(UNREADABLE.into())) } else { Ok(png) }
    };
    if moving(format) && format != Format::Gif {
        // many begin in black; one that is shorter has its first frame
        match shot(Some("3")) {
            Err(Failed::Because(_)) => {}
            other => return other,
        }
    }
    shot(None)
}

/// The longest side of a PNG unpacked here: that of the largest thumbnail there is. A file
/// that only says it is huge gets no memory of this program's.
const LONGEST: i32 = 1024;

/// The thumbnail's middle filling `size`, four bytes a pixel.
pub fn cover(png: Arc<[u8]>, size: Size, cancel: &Cancel) -> Result<Vec<u8>, Failed> {
    // starting a program takes many times as long as this
    match unpacked(&png) {
        Some((whole, rgba)) => Ok(cut::middle(&rgba, whole, size)),
        None => cover_by_ffmpeg(png, size, cancel),
    }
}

/// A thumbnail's size and its pixels, four bytes each. `None` for one that is damaged,
/// interlaced or too large, as another program may have left in the cache.
pub fn unpacked(png: &Arc<[u8]>) -> Option<(Size, Arc<[u8]>)> {
    png::size(png).filter(|size| size.w.max(size.h) <= LONGEST)?;
    match Still::png(Arc::clone(png)).decoded()? {
        Still::Pixels { size, bytes, .. } => Some((size, bytes)),
        Still::Png(_) => None,
    }
}

fn cover_by_ffmpeg(png: Arc<[u8]>, size: Size, cancel: &Cancel) -> Result<Vec<u8>, Failed> {
    let Size { w, h } = size;
    let filter =
        format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},format=rgba");
    let arguments = |command: &mut Command| {
        command.args(["-v", "error", "-protocol_whitelist", "pipe", "-f", "png_pipe"]);
        // thumbnails are upright, whatever still stands in them of how a photo was held
        command.arg("-noautorotate");
        command.args(["-i", "pipe:0", "-vf", &filter, "-frames:v", "1"]);
        command.args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    };
    let limits = Limits { bytes: bytes(size), ..Limits::default() };
    let pixels = tool::piped("ffmpeg", arguments, png, limits, cancel)?;
    if pixels.len() == bytes(size) { Ok(pixels) } else { Err(Failed::Because(UNREADABLE.into())) }
}

fn bytes(size: Size) -> usize {
    size.w as usize * size.h as usize * 4
}

/// The picture's pixels for `fit`, of a video the frame at `at` seconds.
pub fn still(
    path: &Path,
    format: Format,
    look: &Look,
    fit: Fit,
    at: f64,
    cancel: &Cancel,
) -> Result<Vec<u8>, Failed> {
    let bytes = fit.pixels.w as usize * fit.pixels.h as usize * 4;
    let command =
        |command: &mut Command| *command = decoder(format, path, Some(look), fit, at, None);
    let limits = Limits { memory: MEDIA, ..Limits::default() };
    let mut pixels = tool::output("ffmpeg", command, limits, cancel)?;
    if pixels.len() < bytes {
        return Err(Failed::Because(UNREADABLE.into()));
    }
    pixels.truncate(bytes);
    Ok(pixels)
}

/// A line of text as a see-through picture, for letters larger than the terminal has; `None`
/// where it can't be drawn or doesn't go into `room` at any good size.
pub fn letters(
    line: &str,
    room: Size,
    cell: Size,
    ink: Color,
    cancel: &Cancel,
) -> Option<(Size, Vec<u8>)> {
    let Size { w, h } = room;
    let hex = format!("0x{:02x}{:02x}{:02x}", ink.r(), ink.g(), ink.b());
    let ground = format!("color=c={hex}@0:s={w}x{h},format=rgba");
    for part in [0.84, 0.68, 0.56] {
        let size = (h as f32 * part) as i32;
        let filter = format!(
            "drawtext=font=Sans:expansion=none:text={}:fontsize={size}:fontcolor={hex}:x=0:y=2",
            quoted(line)
        );
        let arguments = |command: &mut Command| {
            command.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", &ground]);
            command.args(["-vf", &filter, "-frames:v", "1"]);
            command.args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
        };
        let limits = Limits { bytes: bytes(room), ..Limits::default() };
        let drawn = tool::output("ffmpeg", arguments, limits, cancel).ok()?;
        if drawn.len() != bytes(room) {
            return None;
        }
        let row = w as usize * 4;
        let has_ink = |x: usize| drawn.chunks_exact(row).any(|row| row[x * 4 + 3] > 0);
        let last = (0..w as usize).rev().find(|&x| has_ink(x))?;
        if last + 2 < w as usize {
            let wide = (last + 1).next_multiple_of(cell.w.max(1) as usize).min(w as usize);
            let rows = drawn.chunks_exact(row).flat_map(|row| &row[..wide * 4]);
            return Some((Size::new(wide as i32, h), rows.copied().collect()));
        }
    }
    None
}

/// Any text as the value of a filter's option: read once as that, and once as a filter.
pub fn quoted(line: &str) -> String {
    let guard = |line: &str, special: &str| {
        let mut out = String::with_capacity(line.len() + 8);
        for char in line.chars() {
            if special.contains(char) {
                out.push('\\');
            }
            out.push(if char.is_control() { ' ' } else { char });
        }
        out
    };
    guard(&guard(line.trim(), "\\':"), "\\'[],;")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::kind::Kind;
    use super::super::thumbs::{Edge, Thumbs};
    use super::*;

    /// Two tiles beside each other, red over green and blue over white, the whole to be turned
    /// to the left.
    const TILES: &[u8] = include_bytes!("media/tiles.avif");

    #[test]
    fn a_title_cannot_say_anything_to_the_filter() {
        assert_eq!(quoted(" Plain words "), "Plain words");
        assert_eq!(quoted("a:b"), r"a\\:b");
        assert_eq!(quoted("it's"), r"it\\\'s");
        assert_eq!(quoted("[x],y;z"), r"\[x\]\,y\;z");
        assert_eq!(quoted("one\ntwo"), "one two");
    }

    #[test]
    fn what_shots_keeps_is_seen_as_the_picture_in_front_of_it() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/media-shots");
        _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        // what stands in its name is no option of what reads it
        let path = folder.join("a, b,,end,9,,:c.shots");
        let whole = super::super::front::tests::file((180, 80));
        fs::write(&path, &whole).unwrap();
        let (never, format) = (Cancel::default(), Format::Shots);
        let look = probe(&path, format, &never).unwrap().picture.unwrap();
        assert_eq!((look.width, look.height), (180.0, 80.0));
        let fit = fit(&look, Size::new(10, 10), Size::new(8, 16), None);
        let pixels = still(&path, format, &look, fit, 0.0, &never).unwrap();
        let image = pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] == 255);
        assert!(image.clone().count() as i32 >= fit.image.w * (fit.image.h - 2));
        assert!(image.clone().all(|[r, g, b, _]| *r > 200 && *g < 30 && *b < 30));
        let small = small(&path, format, 30, Limits::default(), &never).unwrap();
        assert_eq!(png::size(&small), Some(Size::new(30, 13)));
        // one that was cut off shows nothing and not what stands behind
        fs::write(&path, &whole[..60]).unwrap();
        assert!(probe(&path, format, &never).is_err());
    }

    #[test]
    fn a_photo_in_tiles_is_seen_whole_and_turned() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/media-tiles");
        _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("tiles.avif");
        fs::write(&path, TILES).unwrap();
        assert_eq!(Kind::of("image/avif", TILES), Kind::Picture(Format::Avif));

        let never = Cancel::default();
        let look = probe(&path, Format::Avif, &never).unwrap().picture.unwrap();
        assert_eq!((look.width, look.height), (64.0, 128.0));
        let fit = fit(&look, Size::new(8, 8), Size::new(8, 16), None);
        assert_eq!(fit.pixels, Size::new(64, 128));
        let pixels = still(&path, Format::Avif, &look, fit, 0.0, &never).unwrap();
        // which of red, green and blue are bright there
        let at = |x: usize, y: usize| [0, 1, 2].map(|part| pixels[(y * 64 + x) * 4 + part] > 127);
        let quarters = [at(16, 32), at(48, 32), at(16, 96), at(48, 96)];
        let (red, green, blue) = ([true, false, false], [false, true, false], [false, false, true]);
        assert_eq!(quarters, [blue, [true; 3], red, green]);

        let thumbs = Thumbs::new(&folder.join("cache"));
        let small = thumbs.get(&path, "image/avif", Edge::Normal, &never).unwrap();
        assert_eq!(small.size, Size::new(64, 128));
        let small = cover(small.png, Size::new(64, 128), &never).unwrap();
        assert!(small[(32 * 64 + 16) * 4 + 2] > 127, "blue is still up on the left");
    }

    #[test]
    fn tiles_that_only_belong_to_a_picture_are_not_it() {
        let group = |index, main, size: (i32, i32)| {
            format!(
                "[STREAM_GROUP]\nindex={index}\ntype=Tile Grid\n[COMPONENT]\nwidth={}\n\
                 height={}\n[/COMPONENT]\nDISPOSITION:default={main}\n[STREAM]\n\
                 codec_type=video\nwidth=512\nheight=512\n[/STREAM]\n[/STREAM_GROUP]\n",
                size.0, size.1
            )
        };
        let tile = "[STREAM]\ncodec_type=video\nwidth=512\nheight=512\n[/STREAM]\n";
        let look = |said: String| read_probe(&said, Format::Heif).picture.unwrap();
        let both = look(group(0, 0, (900, 600)) + &group(1, 1, (4032, 3024)) + tile);
        assert_eq!((both.width, both.height, both.tiles), (4032.0, 3024.0, Some(1)));
        let whole = look(group(0, 0, (900, 600)) + tile);
        assert_eq!((whole.width, whole.height, whole.tiles), (512.0, 512.0, None));
    }

    #[test]
    fn a_video_is_seen_as_it_is_turned() {
        let said = "[STREAM]\ncodec_type=video\nwidth=1920\nheight=1080\n\
                    sample_aspect_ratio=1:1\navg_frame_rate=30000/1001\n\
                    DISPOSITION:attached_pic=0\n[SIDE_DATA]\nrotation=-90\n[/SIDE_DATA]\n\
                    [/STREAM]\n[STREAM]\ncodec_type=audio\navg_frame_rate=0/0\n[/STREAM]\n\
                    [FORMAT]\nduration=12.500000\nTAG:title=Sea\n[/FORMAT]\n";
        let info = read_probe(said, Format::Mp4);
        let look = info.picture.expect("a picture");
        assert_eq!((look.width, look.height), (1080.0, 1920.0));
        assert!((look.rate.expect("it moves") - 29.97).abs() < 0.01);
        assert_eq!((info.length, info.sound), (Some(12.5), true));
        assert_eq!(info.title.as_deref(), Some("Sea"));
    }

    #[test]
    fn a_cover_does_not_move_and_a_picture_has_no_length() {
        let said = "[STREAM]\ncodec_name=flac\ncodec_type=audio\nsample_rate=44100\n\
                    channels=2\nbits_per_sample=0\nbits_per_raw_sample=24\n[/STREAM]\n\
                    [STREAM]\ncodec_type=video\nTAG:title=The cover\nwidth=600\nheight=600\nsample_aspect_ratio=N/A\navg_frame_rate=0/0\n\
                    DISPOSITION:attached_pic=1\n[/STREAM]\n\
                    [FORMAT]\nduration=200.1\nbit_rate=912345\nTAG:ARTIST=Her\n[/FORMAT]\n";
        let info = read_probe(said, Format::Flac);
        assert_eq!(
            info.picture,
            Some(Look { width: 600.0, height: 600.0, rate: None, tiles: None })
        );
        assert_eq!((info.length, info.artist.as_deref()), (Some(200.1), Some("Her")));
        let made = ("Format", "FLAC · 912 kb/s".to_owned());
        let heard = ("Sound", "44.1 kHz · 24 bit · stereo".to_owned());
        let details = [("Artist", "Her".to_owned()), made, heard];
        assert_eq!((info.title, &info.details[..]), (None, &details[..]));

        let said = "[STREAM]\ncodec_type=video\nwidth=40\nheight=30\navg_frame_rate=25/1\n\
                    [/STREAM]\n[FORMAT]\nduration=0.040000\n[/FORMAT]\n";
        let info = read_probe(said, Format::Png);
        assert_eq!(info.picture, Some(Look { width: 40.0, height: 30.0, rate: None, tiles: None }));
        assert_eq!(info.length, None);
    }

    #[test]
    fn a_picture_fills_the_room_one_way_and_keeps_its_shape() {
        let look = Look { width: 200.0, height: 100.0, rate: None, tiles: None };
        let fit = fit(&look, Size::new(40, 40), Size::new(10, 20), None);
        assert_eq!(fit.cells, Size::new(40, 10));
        assert_eq!((fit.pixels, fit.image), (Size::new(400, 200), Size::new(400, 200)));
    }

    /// A PNG of ffmpeg's test picture, 200x120, made so and told so.
    fn sample(filter: &str, kind: &str) -> Arc<[u8]> {
        let arguments = |command: &mut Command| {
            command.args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=200x120:d=0.04,format=rgba",
            ]);
            command.args(["-vf", filter, "-frames:v", "1", "-pix_fmt", kind]);
            command.args(["-f", "image2pipe", "-c:v", "png", "pipe:1"]);
        };
        tool::output("ffmpeg", arguments, Limits::default(), &Cancel::default()).unwrap().into()
    }

    #[test]
    fn a_thumbnail_cut_here_looks_like_one_cut_by_ffmpeg() {
        let rise = "geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255*X/W'";
        let half = "geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255*gt(X,W/2)',\
                    split[a][b];[a]palettegen[p];[b][p]paletteuse";
        std::thread::scope(|threads| {
            for (filter, kind, wide, high) in [
                ("null", "rgb24", 60, 60),
                ("transpose", "rgb24", 90, 30),
                ("null", "rgb24", 300, 280),
                (rise, "rgba", 90, 30),
                ("null", "gray", 60, 60),
                (rise, "ya8", 60, 60),
                ("null", "gray16be", 90, 30),
                (rise, "rgba64be", 60, 60),
                (half, "pal8", 60, 60),
            ] {
                threads.spawn(move || {
                    let (png, size) = (sample(filter, kind), Size::new(wide, high));
                    let (whole, rgba) = unpacked(&png).expect(kind);
                    let here = cut::middle(&rgba, whole, size);
                    let there = cover_by_ffmpeg(png, size, &Cancel::default()).unwrap();
                    assert_eq!(here.len(), there.len(), "{kind}");
                    // as they show on black: the colour of what is clear is nobody's business
                    let shown = |rgba: &[u8]| -> Vec<i32> {
                        let seen =
                            |p: &[u8; 4]| p.map(|part| i32::from(part) * i32::from(p[3]) / 255);
                        rgba.as_chunks::<4>().0.iter().flat_map(seen).collect()
                    };
                    let (here, there) = (shown(&here), shown(&there));
                    let off = here.iter().zip(&there).map(|(a, b)| (a - b).abs());
                    let (all, most) = (off.clone().sum::<i32>(), off.max().unwrap());
                    let mean = f64::from(all) / here.len() as f64;
                    assert!(mean < 1.5, "{kind} {wide}x{high}: {mean:.2}, {most} at most");
                });
            }
        });
    }

    #[test]
    fn what_cannot_be_unpacked_here_is_left_to_ffmpeg() {
        // 8x8 of one colour, its rows in the order for slow lines
        let laced = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x08\0\0\0\x08\x08\x02\0\0\x01\x3c\x6a\x19\
            \x4a\0\0\0\x2eIDAT\x08\xd7\x63\x38\x91\xc2\xce\x70\x22\x85\x9d\xf1\x44\x0a\x3b\x03\x03\x03\
            \x94\x62\x62\x60\x60\x40\xf0\x20\x80\x89\x01\x09\xe0\x96\xc1\xcd\x41\xd1\x83\x53\x15\x65\
            \x12\0\xc3\xe5\x08\x7b\xc1\xfb\x85\x01\0\0\0\0IEND\xaeB\x60\x82";
        let (size, cancel) = (Size::new(6, 4), Cancel::default());
        let laced: Arc<[u8]> = laced.as_slice().into();
        assert!(unpacked(&laced).is_none());
        let pixels = cover(laced, size, &cancel).unwrap();
        assert!(pixels.chunks(4).all(|pixel| pixel == [200, 100, 7, 255]), "{pixels:?}");

        let whole = sample("null", "rgb24");
        let cut_off: Arc<[u8]> = whole[..whole.len() / 2].into();
        assert!(unpacked(&whole).is_some() && unpacked(&cut_off).is_none());
        let there = cover_by_ffmpeg(Arc::clone(&cut_off), size, &cancel);
        assert_eq!(cover(cut_off, size, &cancel).ok(), there.ok());

        let mut huge = whole.to_vec();
        huge[16..24].copy_from_slice(&[0, 0, 0x20, 0, 0, 0, 0x20, 0]);
        assert!(unpacked(&huge.into()).is_none());
    }

    #[test]
    fn a_small_picture_fills_the_size_asked_for() {
        let red = |command: &mut Command| {
            command.args(["-v", "error", "-f", "lavfi", "-i", "color=c=red:s=8x2"]);
            command.args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "pipe:1"]);
        };
        let png = tool::output("ffmpeg", red, Limits::default(), &Cancel::default()).unwrap();
        let pixels = cover(png.into(), Size::new(6, 4), &Cancel::default()).unwrap();
        assert_eq!(pixels.len(), 6 * 4 * 4);
        assert!(pixels[0] > 200 && pixels[1] < 40 && pixels[3] == 255);
        let broken = cover([1, 2, 3].into(), Size::new(6, 4), &Cancel::default());
        assert!(broken.is_err());
    }
}
