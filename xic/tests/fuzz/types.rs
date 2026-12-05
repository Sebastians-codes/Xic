//! What interface each object argument of each request is to be, read from the
//! vendored protocols: the generated tables name only kinds, and a fuzzer
//! that hands any object to any request rarely gets past the first check.

use std::collections::HashMap;

/// `(interface, opcode, argument)` to the interface that argument names.
#[derive(Default)]
pub struct Types(HashMap<(String, u16, usize), String>);

/// The value of `name="..."` in a tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let rest = tag.split_once(&format!(" {name}=\""))?.1;
    Some(rest.split_once('"')?.0)
}

impl Types {
    pub fn read() -> Self {
        let mut types = Types::default();
        let directory = format!("{}/protocols", env!("CARGO_MANIFEST_DIR"));
        for entry in std::fs::read_dir(directory).expect("the protocols") {
            let path = entry.expect("an entry").path();
            if path.extension().is_some_and(|e| e == "xml") {
                types.take(&std::fs::read_to_string(path).expect("a protocol"));
            }
        }
        assert!(!types.0.is_empty(), "no object arguments found");
        types
    }

    fn take(&mut self, xml: &str) {
        let (mut interface, mut requests, mut request) = ("", 0_u16, None);
        let mut argument = 0;
        for tag in xml.split('<') {
            let tag = tag.split('>').next().unwrap_or("");
            let word = tag.split_whitespace().next().unwrap_or("");
            match word {
                "interface" => {
                    interface = attribute(tag, "name").unwrap_or("");
                    requests = 0;
                }
                "request" => {
                    request = Some(requests);
                    requests += 1;
                    argument = 0;
                }
                "event" | "/request" => request = None,
                "arg" => {
                    let object = attribute(tag, "type") == Some("object");
                    let named = attribute(tag, "interface").filter(|_| object);
                    if let Some((opcode, named)) = request.zip(named) {
                        let key = (interface.to_owned(), opcode, argument);
                        self.0.insert(key, named.to_owned());
                    }
                    argument += 1;
                }
                _ => {}
            }
        }
    }

    pub fn of(&self, interface: &str, opcode: u16, argument: usize) -> Option<&str> {
        let key = (interface.to_owned(), opcode, argument);
        self.0.get(&key).map(String::as_str)
    }
}
