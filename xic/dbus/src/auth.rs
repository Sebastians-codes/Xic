//! Logging a connection in: the `EXTERNAL` mechanism, where the bus takes our
//! uid from the socket and we only name it, then asking to pass descriptors.

use super::Malformed;

/// The longest line the bus may answer with.
const MOST_LINE: usize = 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// More must be read first.
    Wait,
    /// Send these bytes and read on.
    Send(Vec<u8>),
    /// Send these bytes: messages follow, and whatever was read past `read`
    /// bytes of the input is the first of them.
    Done { send: Vec<u8>, read: usize },
}

#[derive(Debug, Default)]
pub struct Auth {
    accepted: bool,
}

/// The bytes to send first: a zero, and our uid in hex as the bus asks.
pub fn begin(uid: u32) -> Vec<u8> {
    let digits = uid.to_string();
    let hex: String = digits.bytes().map(|b| format!("{b:02x}")).collect();
    format!("\0AUTH EXTERNAL {hex}\r\n").into_bytes()
}

impl Auth {
    /// Takes what the bus has said so far, from the first line not yet
    /// answered.
    pub fn step(&mut self, input: &[u8]) -> Result<Step, Malformed> {
        let Some(end) = input.windows(2).position(|w| w == b"\r\n") else {
            return match input.len() > MOST_LINE {
                true => Err(Malformed("the bus talks on without ending a line")),
                false => Ok(Step::Wait),
            };
        };
        let line = &input[..end];
        let read = end + 2;
        if !self.accepted {
            if !line.starts_with(b"OK ") {
                return Err(Malformed("the bus refused our login"));
            }
            self.accepted = true;
            return Ok(Step::Send(b"NEGOTIATE_UNIX_FD\r\n".to_vec()));
        }
        if line != b"AGREE_UNIX_FD" {
            return Err(Malformed("the bus cannot pass descriptors"));
        }
        Ok(Step::Done {
            send: b"BEGIN\r\n".to_vec(),
            read,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_an_ok_and_agreement_and_begins() {
        assert_eq!(begin(1000), b"\0AUTH EXTERNAL 31303030\r\n");
        let mut auth = Auth::default();
        assert_eq!(auth.step(b"OK 1234"), Ok(Step::Wait));
        let negotiate = Step::Send(b"NEGOTIATE_UNIX_FD\r\n".to_vec());
        assert_eq!(auth.step(b"OK 1234abcd\r\n"), Ok(negotiate));
        let done = Step::Done {
            send: b"BEGIN\r\n".to_vec(),
            read: 15,
        };
        assert_eq!(auth.step(b"AGREE_UNIX_FD\r\nl"), Ok(done));
    }

    #[test]
    fn rejects_a_refusal_no_descriptor_passing_and_endless_talk() {
        assert!(Auth::default().step(b"REJECTED EXTERNAL\r\n").is_err());
        let mut auth = Auth::default();
        auth.step(b"OK x\r\n").unwrap();
        assert!(auth.step(b"ERROR\r\n").is_err());
        assert!(Auth::default().step(&[b'a'; MOST_LINE + 1]).is_err());
    }
}
