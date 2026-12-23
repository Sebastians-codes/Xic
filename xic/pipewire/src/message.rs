//! A message on the socket: a head of sixteen bytes, a struct with its
//! arguments, and at times a footer. Owns that framing; what the arguments
//! mean is `request`'s and `event`'s.

use crate::Malformed;
use crate::pod::{Reader, Writer};

const HEAD: usize = 16;
/// The longest message taken: far more than PipeWire says of one stream.
pub const MOST_MESSAGE: usize = 1 << 20;
/// The most descriptors taken with one message.
pub const MOST_DESCRIPTORS: usize = 64;

/// In a footer, from either side: how new the ids it speaks of are.
const GENERATION: u32 = 0;

/// A message of the server's.
#[derive(Clone, Debug)]
pub struct Message<'a> {
    pub object: u32,
    pub opcode: u8,
    pub sequence: u32,
    /// How many descriptors came with it.
    pub descriptors: usize,
    pub arguments: Reader<'a>,
    /// The server's registry generation, when it changed: the next message
    /// to it says it back.
    pub generation: Option<i64>,
}

fn word(bytes: &[u8], index: usize) -> Option<u32> {
    let at = index * 4;
    let found = bytes.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_ne_bytes(found))
}

/// How long the message `bytes` begin with is; `None` until its head is
/// there.
pub fn length(bytes: &[u8]) -> Result<Option<usize>, Malformed> {
    let (Some(second), Some(descriptors)) = (word(bytes, 1), word(bytes, 3)) else {
        return Ok(None);
    };
    let length = HEAD + (second & 0x00ff_ffff) as usize;
    if length > MOST_MESSAGE {
        return Err(Malformed("a message too long"));
    }
    if descriptors as usize > MOST_DESCRIPTORS {
        return Err(Malformed("too many descriptors"));
    }
    Ok(Some(length))
}

/// Reads one message, `bytes` being all of it.
pub fn parse(bytes: &[u8]) -> Result<Message<'_>, Malformed> {
    let short = Malformed("a message cut short");
    let at = |index| word(bytes, index).ok_or(short);
    let (object, second) = (at(0)?, at(1)?);
    let (sequence, descriptors) = (at(2)?, at(3)? as usize);
    let mut body = Reader::new(&bytes[HEAD..]);
    let arguments = body.structure()?;
    let generation = match body.is_empty() {
        true => None,
        false => generation(body.structure()?)?,
    };
    Ok(Message {
        object,
        opcode: (second >> 24) as u8,
        sequence,
        descriptors,
        arguments,
        generation,
    })
}

fn generation(mut footer: Reader<'_>) -> Result<Option<i64>, Malformed> {
    let mut found = None;
    while !footer.is_empty() {
        let what = footer.id()?;
        let mut said = footer.structure()?;
        if what == GENERATION {
            found = Some(said.long()?);
        }
    }
    Ok(found)
}

/// What we say: numbers the messages and answers the server's generation.
#[derive(Clone, Debug, Default)]
pub struct Speaker {
    sequence: u32,
    generation: Option<i64>,
}

impl Speaker {
    /// The server's generation, as a message of its told it.
    pub fn heard(&mut self, generation: i64) {
        self.generation = Some(generation);
    }

    /// Appends to `out` a message to `object`, `descriptors` of them going
    /// with it.
    pub fn say(
        &mut self,
        out: &mut Vec<u8>,
        (object, opcode): (u32, u8),
        descriptors: usize,
        arguments: impl FnOnce(&mut Writer),
    ) {
        let mut body = Writer::default();
        body.structure(arguments);
        if let Some(generation) = self.generation.take() {
            body.structure(|w| {
                w.id(GENERATION);
                w.structure(|w| w.long(generation));
            });
        }
        let size = body.bytes().len() as u32;
        debug_assert!(size < 1 << 24);
        let head = [
            object,
            u32::from(opcode) << 24 | size,
            self.sequence,
            descriptors as u32,
        ];
        out.extend(head.iter().flat_map(|word| word.to_ne_bytes()));
        out.extend_from_slice(body.bytes());
        self.sequence = self.sequence.wrapping_add(1) & 0x3fff_ffff;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(speaker: &mut Speaker, value: i32) -> Vec<u8> {
        let mut out = Vec::new();
        speaker.say(&mut out, (3, 9), 2, |w| w.int(value));
        out
    }

    #[test]
    fn a_message_reads_back_as_it_was_said() {
        let mut speaker = Speaker::default();
        said(&mut speaker, 1);
        let bytes = said(&mut speaker, 7);
        assert_eq!(length(&bytes), Ok(Some(bytes.len())));
        let mut message = parse(&bytes).unwrap();
        assert_eq!((message.object, message.opcode), (3, 9));
        assert_eq!((message.sequence, message.descriptors), (1, 2));
        assert_eq!(message.arguments.int(), Ok(7));
        assert_eq!(message.generation, None);
    }

    #[test]
    fn a_generation_heard_is_said_once() {
        let mut speaker = Speaker::default();
        speaker.heard(41);
        speaker.heard(42);
        let bytes = said(&mut speaker, 7);
        assert_eq!(parse(&bytes).unwrap().generation, Some(42));
        let bytes = said(&mut speaker, 7);
        assert_eq!(parse(&bytes).unwrap().generation, None);
    }

    #[test]
    fn an_unknown_footer_is_passed_over() {
        let mut footer = Writer::default();
        footer.id(5);
        footer.structure(|w| w.int(1));
        footer.id(GENERATION);
        footer.structure(|w| w.long(9));
        assert_eq!(generation(Reader::new(footer.bytes())), Ok(Some(9)));
    }

    #[test]
    fn waits_for_a_whole_head() {
        let bytes = said(&mut Speaker::default(), 7);
        for end in 0..HEAD {
            assert_eq!(length(&bytes[..end]), Ok(None));
            assert!(parse(&bytes[..end]).is_err());
        }
        assert_eq!(length(&bytes[..HEAD]), Ok(Some(bytes.len())));
    }

    fn head(size: usize, descriptors: usize) -> Vec<u8> {
        let words = [0, size as u32, 0, descriptors as u32];
        words.iter().flat_map(|w| w.to_ne_bytes()).collect()
    }

    #[test]
    fn accepts_the_longest_message_and_the_most_descriptors() {
        let longest = head(MOST_MESSAGE - HEAD, MOST_DESCRIPTORS);
        assert_eq!(length(&longest), Ok(Some(MOST_MESSAGE)));
    }

    #[test]
    fn rejects_a_longer_message_and_more_descriptors() {
        assert!(length(&head(MOST_MESSAGE - HEAD + 1, 0)).is_err());
        assert!(length(&head(8, MOST_DESCRIPTORS + 1)).is_err());
    }
}
