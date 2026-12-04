//! Interfaces to Rust source: one module per interface and the `Iface` enum.
//! Message enums and writers are in `emit.rs`.

use std::collections::HashSet;
use std::fmt::Write;

use crate::emit::{self, Direction};
use crate::idents::{camel, constant, snake};
use crate::model::{self, Interface};
use crate::xml;

/// Generates the source for all documents, given as `(file name, XML)`.
pub fn generate(documents: &[(String, String)]) -> Result<String, String> {
    let mut interfaces = Vec::new();
    for (file, source) in documents {
        let in_file = |e: String| format!("{file}: {e}");
        let root = xml::parse(source).map_err(|e| in_file(e.to_string()))?;
        interfaces.extend(model::protocol(&root).map_err(in_file)?);
    }
    let mut seen = HashSet::new();
    if let Some(twice) = interfaces.iter().find(|i| !seen.insert(i.name.as_str())) {
        return Err(format!("interface {} is defined twice", twice.name));
    }
    let mut out = String::from("// Generated from protocols/*.xml. Do not edit.\n");
    for interface in &interfaces {
        module(&mut out, interface);
    }
    iface_enum(&mut out, &interfaces);
    Ok(out)
}

fn module(out: &mut String, interface: &Interface) {
    let name = &interface.name;
    // Writing to a String cannot fail.
    let _ = write!(
        out,
        "pub mod {} {{\n\
         pub const NAME: &str = \"{name}\";\n\
         pub const VERSION: u32 = {};\n",
        snake(name),
        interface.version
    );
    for e in &interface.enums {
        let _ = writeln!(out, "pub mod {} {{", enum_module(&e.name));
        for (entry, value) in &e.entries {
            let _ = writeln!(out, "pub const {}: u32 = {value};", constant(entry));
        }
        out.push_str("}\n");
    }
    emit::message_enum(out, Direction::Request, &interface.requests);
    emit::message_enum(out, Direction::Event, &interface.events);
    emit::signatures(out, Direction::Request, &interface.requests);
    emit::signatures(out, Direction::Event, &interface.events);
    emit::writers(out, Direction::Request, &interface.requests);
    emit::writers(out, Direction::Event, &interface.events);
    out.push_str("}\n");
}

/// An enum's module name, kept apart from the writer modules.
fn enum_module(name: &str) -> String {
    match name {
        "req" | "ev" => format!("{name}_"),
        other => snake(other),
    }
}

fn iface_enum(out: &mut String, interfaces: &[Interface]) {
    let variants: Vec<String> = interfaces.iter().map(|i| camel(&i.name)).collect();
    out.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub enum Iface {\n");
    for variant in &variants {
        let _ = writeln!(out, "{variant},");
    }
    out.push_str("}\nimpl Iface {\npub const ALL: &[Iface] = &[\n");
    for variant in &variants {
        let _ = writeln!(out, "Self::{variant},");
    }
    out.push_str("];\n");
    for (function, kind, field) in [
        ("name", "&'static str", "NAME"),
        ("version", "u32", "VERSION"),
    ] {
        let _ = writeln!(out, "pub fn {function}(self) -> {kind} {{\nmatch self {{");
        for (interface, variant) in interfaces.iter().zip(&variants) {
            let _ = writeln!(
                out,
                "Self::{variant} => {}::{field},",
                snake(&interface.name)
            );
        }
        out.push_str("}\n}\n");
    }
    for (function, table) in [("requests", "REQUESTS"), ("events", "EVENTS")] {
        let _ = writeln!(
            out,
            "pub fn {function}(self) -> &'static [crate::desc::Signature] {{\nmatch self {{"
        );
        for (interface, variant) in interfaces.iter().zip(&variants) {
            let _ = writeln!(
                out,
                "Self::{variant} => {}::{table},",
                snake(&interface.name)
            );
        }
        out.push_str("}\n}\n");
    }
    out.push_str("pub fn from_name(name: &str) -> Option<Self> {\nmatch name {\n");
    for (interface, variant) in interfaces.iter().zip(&variants) {
        let _ = writeln!(out, "\"{}\" => Some(Self::{variant}),", interface.name);
    }
    out.push_str("_ => None,\n}\n}\n}\n");
}
