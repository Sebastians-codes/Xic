//! Compiles the two shaders with glslangValidator.
use std::process::Command;

fn main() {
    let out = std::env::var("OUT_DIR").expect("cargo sets it");
    for kind in ["vert", "frag"] {
        println!("cargo::rerun-if-changed=src/load.{kind}");
        let made = Command::new("glslangValidator")
            .args(["-V", "--quiet", &format!("src/load.{kind}"), "-o", &format!("{out}/{kind}.spv")])
            .status();
        assert!(made.is_ok_and(|s| s.success()), "glslangValidator failed");
    }
}
