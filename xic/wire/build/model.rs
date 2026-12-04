//! The protocol model read from a parsed XML tree, with every name and value
//! checked. It does not parse XML and emits no code.

use crate::xml::Element;

pub struct Interface {
    pub name: String,
    pub version: u32,
    pub requests: Vec<Message>,
    pub events: Vec<Message>,
    pub enums: Vec<Enum>,
}

pub struct Message {
    pub name: String,
    /// The first interface version that has it.
    pub since: u32,
    pub destructor: bool,
    pub args: Vec<Arg>,
}

pub struct Arg {
    pub name: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Int,
    Uint,
    Fixed,
    String {
        nullable: bool,
    },
    Object {
        nullable: bool,
    },
    NewId,
    /// A `new_id` without an interface (only `wl_registry.bind`).
    AnyNewId,
    Array,
    Fd,
}

pub struct Enum {
    pub name: String,
    pub entries: Vec<(String, u32)>,
}

/// Reads the interfaces of one `<protocol>` document.
pub fn protocol(root: &Element) -> Result<Vec<Interface>, String> {
    if root.name != "protocol" {
        return Err(format!("root element is <{}>, not <protocol>", root.name));
    }
    children(root, "interface").map(interface).collect()
}

fn children<'a>(of: &'a Element, name: &'a str) -> impl Iterator<Item = &'a Element> {
    of.children.iter().filter(move |c| c.name == name)
}

fn required<'a>(element: &'a Element, attribute: &str) -> Result<&'a str, String> {
    element
        .attribute(attribute)
        .ok_or_else(|| format!("<{}> without {attribute}", element.name))
}

/// The element's `name`, limited to characters that are safe in generated code.
fn name(element: &Element) -> Result<String, String> {
    let name = required(element, "name")?;
    let safe = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    // A name of only `_` would leave no variant name.
    if !name.bytes().all(safe) || !name.bytes().any(|b| b != b'_') {
        return Err(format!("bad name {name:?} on <{}>", element.name));
    }
    Ok(name.to_owned())
}

fn interface(element: &Element) -> Result<Interface, String> {
    let name = name(element)?;
    let in_interface = |e: String| format!("{name}: {e}");
    let version = required(element, "version").map_err(in_interface)?;
    let version = number(version).map_err(in_interface)?;
    let messages = |tag| -> Result<Vec<Message>, String> {
        children(element, tag)
            .map(message)
            .collect::<Result<_, _>>()
            .map_err(in_interface)
    };
    let enums = children(element, "enum")
        .map(enumeration)
        .collect::<Result<_, _>>()
        .map_err(in_interface)?;
    Ok(Interface {
        version,
        requests: messages("request")?,
        events: messages("event")?,
        enums,
        name,
    })
}

fn message(element: &Element) -> Result<Message, String> {
    let since = match element.attribute("since") {
        Some(text) => number(text)?,
        None => 1,
    };
    Ok(Message {
        since,
        name: name(element)?,
        destructor: element.attribute("type") == Some("destructor"),
        args: children(element, "arg")
            .map(arg)
            .collect::<Result<_, _>>()?,
    })
}

fn arg(element: &Element) -> Result<Arg, String> {
    let name = name(element)?;
    let nullable = element.attribute("allow-null") == Some("true");
    let kind = match required(element, "type")? {
        "int" => Kind::Int,
        "uint" => Kind::Uint,
        "fixed" => Kind::Fixed,
        "string" => Kind::String { nullable },
        "object" => Kind::Object { nullable },
        "new_id" if element.attribute("interface").is_some() => Kind::NewId,
        "new_id" => Kind::AnyNewId,
        "array" => Kind::Array,
        "fd" => Kind::Fd,
        other => return Err(format!("arg {name}: unknown type {other:?}")),
    };
    let takes_null = matches!(kind, Kind::String { .. } | Kind::Object { .. });
    if nullable && !takes_null {
        return Err(format!("arg {name}: allow-null on a type without null"));
    }
    Ok(Arg { name, kind })
}

fn enumeration(element: &Element) -> Result<Enum, String> {
    let entry = |e: &Element| -> Result<(String, u32), String> {
        Ok((name(e)?, number(required(e, "value")?)?))
    };
    Ok(Enum {
        name: name(element)?,
        entries: children(element, "entry")
            .map(entry)
            .collect::<Result<_, _>>()?,
    })
}

/// A decimal or `0x` hexadecimal `u32`.
fn number(text: &str) -> Result<u32, String> {
    let parsed = match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse(),
    };
    parsed.map_err(|_| format!("bad number {text:?}"))
}
