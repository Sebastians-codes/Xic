//! The xic binary: arguments and backend choice. Thin; the work lives in
//! modules and workspace crates.
#![deny(unsafe_code)]

mod log;

fn main() {
    log::init();
    log!(
        log::Level::Info,
        "xic {}: no backend yet",
        env!("CARGO_PKG_VERSION")
    );
}
