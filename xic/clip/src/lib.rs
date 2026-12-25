//! What a clip of a game is made of: the encoded pictures of the last while
//! (`ring`), the H.264 they are in (`h264`), the sound beside them (`sound`),
//! and the MP4 file they are saved as (`mp4`), or that grows while something is
//! recorded (`mp4::long`), or of sound alone (`wav`). Pure: bytes and times in, bytes out. Encoding,
//! files and the clock are the caller's.

#![forbid(unsafe_code)]

pub mod h264;
pub mod mp4;
pub mod ring;
pub mod sound;
pub mod wav;
