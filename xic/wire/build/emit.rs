//! The per-direction part of an interface module: the `Request`/`Event` enum
//! with its parser, its signature table, and the writer functions in `req`/`ev`.

use std::fmt::Write;

use crate::idents::{camel, snake};
use crate::model::{Arg, Kind, Message};

#[derive(Clone, Copy)]
pub enum Direction {
    Request,
    Event,
}

impl Direction {
    fn type_name(self) -> &'static str {
        match self {
            Direction::Request => "Request",
            Direction::Event => "Event",
        }
    }

    fn writer_module(self) -> &'static str {
        match self {
            Direction::Request => "req",
            Direction::Event => "ev",
        }
    }
}

/// The type of a parsed field.
fn field_type(kind: Kind) -> &'static str {
    match kind {
        Kind::Int => "i32",
        Kind::Uint | Kind::NewId | Kind::Object { nullable: false } => "u32",
        Kind::Object { nullable: true } => "Option<u32>",
        Kind::Fixed => "crate::codec::Fixed",
        Kind::String { nullable: false } => "&'a str",
        Kind::String { nullable: true } => "Option<&'a str>",
        Kind::AnyNewId => "crate::codec::NewId<'a>",
        Kind::Array => "&'a [u8]",
        Kind::Fd => "std::os::fd::OwnedFd",
    }
}

/// The method that reads an argument from `Args` and writes it to `Out`.
fn method(kind: Kind) -> &'static str {
    match kind {
        Kind::Int => "int",
        Kind::Uint => "uint",
        Kind::Fixed => "fixed",
        Kind::String { nullable: false } => "string",
        Kind::String { nullable: true } => "string_opt",
        Kind::Object { nullable: false } => "object",
        Kind::Object { nullable: true } => "object_opt",
        Kind::NewId => "new_id",
        Kind::AnyNewId => "any_new_id",
        Kind::Array => "array",
        Kind::Fd => "fd",
    }
}

fn borrows(kind: Kind) -> bool {
    field_type(kind).contains("'a")
}

pub fn message_enum(out: &mut String, direction: Direction, messages: &[Message]) {
    let name = direction.type_name();
    let borrowed = messages
        .iter()
        .flat_map(|m| &m.args)
        .any(|a| borrows(a.kind));
    let (generics, args_lifetime) = if borrowed { ("<'a>", "'a") } else { ("", "'_") };
    // Writing to a String cannot fail.
    let _ = writeln!(out, "#[derive(Debug)]\npub enum {name}{generics} {{");
    for message in messages {
        variant(out, message);
    }
    let _ = writeln!(
        out,
        "}}\nimpl{generics} {name}{generics} {{\n\
         pub fn parse(opcode: u16, args: &mut crate::codec::Args<{args_lifetime}, '_>)\n\
         -> Result<Self, crate::codec::Error> {{"
    );
    parser_body(out, messages);
    out.push_str("}\n");
    is_destructor(out, messages);
    out.push_str("}\n");
}

fn variant(out: &mut String, message: &Message) {
    let name = camel(&message.name);
    if message.args.is_empty() {
        let _ = writeln!(out, "{name},");
        return;
    }
    let _ = write!(out, "{name} {{ ");
    for arg in &message.args {
        let _ = write!(out, "{}: {}, ", snake(&arg.name), field_type(arg.kind));
    }
    out.push_str("},\n");
}

fn parser_body(out: &mut String, messages: &[Message]) {
    if messages.is_empty() {
        out.push_str("let _ = args;\nErr(crate::codec::Error::UnknownOpcode(opcode))\n");
        return;
    }
    out.push_str("let message = match opcode {\n");
    for (opcode, message) in messages.iter().enumerate() {
        let _ = write!(out, "{opcode} => Self::{}", camel(&message.name));
        if !message.args.is_empty() {
            out.push_str(" { ");
            // Fields are read in wire order: initializers run as written.
            for arg in &message.args {
                let _ = write!(out, "{}: args.{}()?, ", snake(&arg.name), method(arg.kind));
            }
            out.push('}');
        }
        out.push_str(",\n");
    }
    out.push_str(
        "_ => return Err(crate::codec::Error::UnknownOpcode(opcode)),\n};\n\
         args.finish()?;\nOk(message)\n",
    );
}

fn is_destructor(out: &mut String, messages: &[Message]) {
    out.push_str("pub fn is_destructor(&self) -> bool {\n");
    let destructors: Vec<String> = messages
        .iter()
        .filter(|m| m.destructor)
        .map(|m| format!("Self::{} {{ .. }}", camel(&m.name)))
        .collect();
    if messages.is_empty() {
        out.push_str("match *self {}\n");
    } else if destructors.is_empty() {
        out.push_str("false\n");
    } else {
        let _ = writeln!(out, "matches!(self, {})", destructors.join(" | "));
    }
    out.push_str("}\n");
}

/// The kind of an argument as `desc::Kind` names it.
fn described(kind: Kind) -> &'static str {
    match kind {
        Kind::Int => "Int",
        Kind::Uint => "Uint",
        Kind::Fixed => "Fixed",
        Kind::String { .. } => "String",
        Kind::Object { .. } => "Object",
        Kind::NewId => "NewId",
        Kind::AnyNewId => "AnyNewId",
        Kind::Array => "Array",
        Kind::Fd => "Fd",
    }
}

/// The `REQUESTS`/`EVENTS` table: names and argument kinds, by opcode.
pub fn signatures(out: &mut String, direction: Direction, messages: &[Message]) {
    let table = match direction {
        Direction::Request => "REQUESTS",
        Direction::Event => "EVENTS",
    };
    let _ = writeln!(out, "pub const {table}: &[crate::desc::Signature] = &[");
    for message in messages {
        let kinds: Vec<String> = message
            .args
            .iter()
            .map(|a| format!("crate::desc::Kind::{}", described(a.kind)))
            .collect();
        let _ = writeln!(
            out,
            "crate::desc::Signature {{ name: \"{}\", since: {}, args: &[{}] }},",
            message.name,
            message.since,
            kinds.join(", ")
        );
    }
    out.push_str("];\n");
}

pub fn writers(out: &mut String, direction: Direction, messages: &[Message]) {
    let _ = writeln!(out, "pub mod {} {{", direction.writer_module());
    for (opcode, message) in messages.iter().enumerate() {
        writer(out, opcode, message);
    }
    out.push_str("}\n");
}

/// A writer parameter's name, kept apart from the names the writer uses.
fn parameter(arg: &Arg) -> String {
    match arg.name.as_str() {
        "out" | "this" | "body" => format!("{}_", arg.name),
        other => snake(other),
    }
}

fn writer(out: &mut String, opcode: usize, message: &Message) {
    let _ = write!(
        out,
        "pub fn {}(out: &mut crate::codec::Out, this: u32",
        snake(&message.name)
    );
    for arg in &message.args {
        let kind = field_type(arg.kind).replace("'a", "'_");
        let _ = write!(out, ", {}: {kind}", parameter(arg));
    }
    let _ = write!(
        out,
        ") -> Result<(), crate::codec::Error> {{\nout.message(this, {opcode}, |"
    );
    if message.args.is_empty() {
        out.push_str("_| Ok(()))\n}\n");
        return;
    }
    out.push_str("body| {\n");
    for arg in &message.args {
        let _ = writeln!(out, "body.{}({})?;", method(arg.kind), parameter(arg));
    }
    out.push_str("Ok(())\n})\n}\n");
}
