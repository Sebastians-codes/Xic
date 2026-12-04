//! The xic binary: arguments and backend choice. Thin; the work lives in the
//! library and the workspace crates.
#![deny(unsafe_code)]

use xic::log::{self, Level};

fn main() {
    log::init();
    xic::log!(
        Level::Info,
        "xic {}: no backend yet",
        env!("CARGO_PKG_VERSION")
    );
}
