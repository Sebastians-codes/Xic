//! What the server tells of others' objects: those there are, what a node
//! says of itself, and which devices are the user's own choice.

use crate::Malformed;
use crate::event::NOTHING;
use crate::pod::Reader;

/// The most properties taken of an object.
const MOST: usize = 1024;

/// An object's properties, still to be read.
#[derive(Clone, Debug)]
pub struct Properties<'a> {
    from: Reader<'a>,
    count: usize,
}

impl<'a> Properties<'a> {
    fn read(from: &mut Reader<'a>) -> Result<Self, Malformed> {
        let mut from = from.structure()?;
        let count = from.count()?;
        match count <= MOST {
            true => Ok(Properties { from, count }),
            false => Err(Malformed("too many properties")),
        }
    }

    /// The value of `key`, if it has one that can be read.
    pub fn get(&self, key: &str) -> Option<&'a str> {
        let mut from = self.from.clone();
        for _ in 0..self.count {
            let (named, value) = (from.string().ok()?, from.string().ok()?);
            if named == Some(key) {
                return value;
            }
        }
        None
    }

    pub fn number(&self, key: &str) -> Option<u32> {
        self.get(key)?.parse().ok()
    }
}

#[derive(Clone, Debug)]
pub enum Registry<'a> {
    New {
        id: u32,
        kind: &'a str,
        properties: Properties<'a>,
    },
    Gone {
        id: u32,
    },
    Other,
}

impl<'a> Registry<'a> {
    pub fn parse(opcode: u8, mut from: Reader<'a>) -> Result<Self, Malformed> {
        let from = &mut from;
        Ok(match opcode {
            0 => {
                let id = from.int()? as u32;
                // What we may do with it.
                from.int()?;
                let kind = from.string()?.unwrap_or("");
                // Its version.
                from.int()?;
                Registry::New {
                    id,
                    kind,
                    properties: Properties::read(from)?,
                }
            }
            1 => Registry::Gone {
                id: from.int()? as u32,
            },
            _ => Registry::Other,
        })
    }
}

/// In what a node says anew: its properties are among it.
const PROPERTIES: i64 = 1 << 3;

/// All a node says of itself, from its `info` event; `None` where that only
/// tells of something else, as of its state.
pub fn node(opcode: u8, mut from: Reader<'_>) -> Result<Option<Properties<'_>>, Malformed> {
    if opcode != 0 {
        return Ok(None);
    }
    for _ in 0..3 {
        from.int()?;
    }
    let news = from.long()?;
    if news & PROPERTIES == 0 {
        return Ok(None);
    }
    // How many ports it has, its state, and why if that is an error.
    from.int()?;
    from.int()?;
    from.id()?;
    from.string()?;
    Properties::read(&mut from).map(Some)
}

/// A setting everyone shares: `None` for its value once it has none.
pub fn setting(
    opcode: u8,
    mut from: Reader<'_>,
) -> Result<Option<(&str, Option<&str>)>, Malformed> {
    if opcode != 0 {
        return Ok(None);
    }
    let of = from.int()? as u32;
    let key = from.string()?;
    from.string()?;
    let value = from.string()?;
    // What is said of some object is not everyone's.
    Ok(key
        .filter(|_| of == 0 || of == NOTHING)
        .map(|key| (key, value)))
}

/// The name in `{"name":"..."}`, as devices are named in settings.
pub fn named(value: &str) -> Option<&str> {
    let (_, after) = value.split_once("\"name\"")?;
    let after = after.trim_start().strip_prefix(':')?.trim_start();
    let (name, _) = after.strip_prefix('"')?.split_once('"')?;
    Some(name).filter(|n| !n.is_empty() && !n.contains('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pod::Writer;

    fn properties(w: &mut Writer, all: &[(&str, &str)]) {
        w.structure(|w| {
            w.int(all.len() as i32);
            for (key, value) in all {
                w.string(key);
                w.string(value);
            }
        });
    }

    fn global(all: &[(&str, &str)]) -> Vec<u8> {
        let mut w = Writer::default();
        w.int(40);
        w.int(0o700);
        w.string("PipeWire:Interface:Port");
        w.int(3);
        properties(&mut w, all);
        w.into_bytes()
    }

    #[test]
    fn a_new_object_says_what_it_is() {
        let bytes = global(&[("node.id", "38"), ("port.name", "output_FL")]);
        let read = Registry::parse(0, Reader::new(&bytes)).unwrap();
        let Registry::New {
            id,
            kind,
            properties,
        } = read
        else {
            panic!("an object");
        };
        assert_eq!((id, kind), (40, "PipeWire:Interface:Port"));
        assert_eq!(properties.number("node.id"), Some(38));
        assert_eq!(properties.get("port.name"), Some("output_FL"));
        assert_eq!(properties.get("port"), None);
    }

    #[test]
    fn a_node_says_more_of_itself_than_the_registry_does() {
        let info = |news, all: &[(&str, &str)]| {
            let mut w = Writer::default();
            [40, 0, 2].iter().for_each(|&n| w.int(n));
            w.long(news);
            w.int(0);
            w.int(2);
            w.id(3);
            w.none();
            properties(&mut w, all);
            w.into_bytes()
        };
        let state = info(0b100, &[]);
        assert!(node(0, Reader::new(&state)).unwrap().is_none());
        let bytes = info(31, &[("application.process.id", "77")]);
        let read = node(0, Reader::new(&bytes)).unwrap().unwrap();
        assert_eq!(read.number("application.process.id"), Some(77));
        assert!(node(1, Reader::new(&[])).unwrap().is_none());
    }

    #[test]
    fn a_setting_names_a_device() {
        let said = |of: i32, value: Option<&str>| {
            let mut w = Writer::default();
            w.int(of);
            w.string("default.audio.sink");
            w.string("Spa:String:JSON");
            match value {
                Some(value) => w.string(value),
                None => w.none(),
            }
            w.into_bytes()
        };
        let bytes = said(0, Some(r#"{ "name": "alsa_output.x" }"#));
        let (key, value) = setting(0, Reader::new(&bytes)).unwrap().unwrap();
        assert_eq!(key, "default.audio.sink");
        assert_eq!(named(value.unwrap()), Some("alsa_output.x"));
        let bytes = said(0, None);
        let read = setting(0, Reader::new(&bytes)).unwrap();
        assert_eq!(read, Some(("default.audio.sink", None)));
        assert_eq!(setting(0, Reader::new(&said(55, Some("x")))), Ok(None));
    }

    #[test]
    fn rejects_a_device_without_a_name() {
        for value in ["", "{}", r#"{"name":}"#, r#"{"name":""}"#, r#"{"name":"a"#] {
            assert_eq!(named(value), None, "{value}");
        }
    }

    #[test]
    fn nonsense_never_panics() {
        let good = global(&[("node.id", "38")]);
        for at in 0..good.len() {
            for flip in [1, 0x80, 0xff] {
                let mut bytes = good.clone();
                bytes[at] ^= flip;
                if let Ok(Registry::New { properties, .. }) =
                    Registry::parse(0, Reader::new(&bytes))
                {
                    let _ = properties.get("node.id");
                }
                let _ = node(0, Reader::new(&bytes[..at]));
                let _ = setting(0, Reader::new(&bytes[at / 8 * 8..]));
            }
        }
    }
}
