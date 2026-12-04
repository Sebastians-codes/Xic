//! Tests of the build script's code generator.

#[path = "../build/codegen.rs"]
mod codegen;
#[path = "../build/emit.rs"]
mod emit;
#[path = "../build/idents.rs"]
mod idents;
#[path = "../build/model.rs"]
mod model;
#[path = "../build/xml.rs"]
mod xml;

fn generate(body: &str) -> Result<String, String> {
    let source = format!("<protocol name=\"p\">{body}</protocol>");
    codegen::generate(&[("p.xml".to_owned(), source)])
}

fn interface(inner: &str) -> String {
    format!("<interface name=\"x_y\" version=\"2\">{inner}</interface>")
}

#[test]
fn escapes_keywords_and_leading_digits() {
    let code = generate(&interface(
        "<request name=\"move\"><arg name=\"type\" type=\"uint\"/>\
         <arg name=\"out\" type=\"int\"/></request>\
         <enum name=\"transform\"><entry name=\"90\" value=\"0x1f\"/></enum>",
    ))
    .unwrap();
    assert!(code.contains("Move { type_: u32, out: i32, }"));
    assert!(
        code.contains(
            "pub fn move_(out: &mut crate::codec::Out, this: u32, type_: u32, out_: i32)"
        )
    );
    assert!(code.contains("pub const _90: u32 = 31;"));
    assert_eq!(idents::camel("self"), "Self_");
}

#[test]
fn keeps_names_apart_from_the_ones_the_generated_code_uses() {
    let code = generate(&interface(
        "<request name=\"a\"><arg name=\"body\" type=\"uint\"/></request>\
         <enum name=\"req\"/><enum name=\"ev\"/>",
    ))
    .unwrap();
    assert!(code.contains("body_: u32) ->"));
    assert!(code.contains("body.uint(body_)?;"));
    assert!(code.contains("pub mod req_ {"));
    assert!(code.contains("pub mod ev_ {"));
}

#[test]
fn accepts_a_well_formed_interface() {
    let code = generate(&interface("")).unwrap();
    assert!(code.contains("pub const VERSION: u32 = 2;"));
    assert!(code.contains("pub enum Iface {\nXY,\n}"));
}

#[test]
fn rejects_what_it_cannot_generate_faithfully() {
    for inner in [
        "<request/>",
        "<request name=\"a b\"/>",
        "<request name=\"_\"/>",
        "<request name=\"\"/>",
        "<request name=\"x(){}\"/>",
        "<request name=\"a\"><arg name=\"b\"/></request>",
        "<request name=\"a\"><arg name=\"b\" type=\"double\"/></request>",
        "<request name=\"a\"><arg name=\"b\" type=\"int\" allow-null=\"true\"/></request>",
        "<enum name=\"e\"><entry name=\"a\" value=\"-1\"/></enum>",
        "<enum name=\"e\"><entry name=\"a\" value=\"0x100000000\"/></enum>",
    ] {
        assert!(generate(&interface(inner)).is_err(), "{inner}");
    }
    assert!(generate("<interface name=\"a\"/>").is_err());
    assert!(generate(&interface("").repeat(2)).is_err());
    assert!(codegen::generate(&[("p".into(), "<other/>".into())]).is_err());
}
