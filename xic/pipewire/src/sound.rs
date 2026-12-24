//! The parameters of a port that takes one channel of sound, as the server
//! hands it around: 32 bit floats at the pace of the graph.

use crate::parameter::{ASYNC_EXCHANGE, EXCHANGE, exchange, id, memory};
use crate::pod::{Writer, choice};

const FORMAT: u32 = 0x40003;
const BUFFERS: u32 = 0x40004;
const AUDIO: u32 = 1;
const DSP: u32 = 2;
const FLOATS: u32 = 0x206;
/// The most samples of one turn the server is made for.
const MOST: i32 = 8192;

/// The one format there is, offered or agreed on.
pub fn format(w: &mut Writer, parameter: u32) {
    w.object(FORMAT, parameter, |w| {
        for (key, value) in [(1, AUDIO), (2, DSP), (0x10001, FLOATS)] {
            w.property(key, 0);
            w.id(value);
        }
    });
}

/// What the buffers are to be like: the other side brings them.
pub fn buffers(w: &mut Writer) {
    w.object(BUFFERS, id::BUFFERS, |w| {
        w.property(1, 0);
        w.choice_int(choice::RANGE, &[1, 1, 64]);
        w.property(2, 0);
        w.int(1);
        w.property(3, 0);
        w.choice_int(choice::RANGE, &[MOST * 4, 4, i32::MAX]);
        w.property(4, 0);
        w.int(4);
        w.property(6, 0);
        let kinds = 1 << memory::HERE | 1 << memory::FILE;
        w.choice_int(choice::FLAGS, &[kinds]);
    });
}

/// Where buffers are handed over: at once, or a turn later.
pub fn exchanges(w: &mut Writer) {
    exchange(w, (EXCHANGE, 8));
    exchange(w, (ASYNC_EXCHANGE, 16));
}
