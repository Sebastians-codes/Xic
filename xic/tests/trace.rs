//! `XIC_DEBUG=protocol` shows what is sent. The trace goes to stderr, so the
//! test runs itself as a child and reads it.

mod client;

use std::process::Command;

use client::Scenario;
use wire::proto::wl_display;
use xic::log;

const CHILD: &str = "XIC_TEST_TRACE_CHILD";

/// Runs only in the child: one good request and one that earns an error.
#[test]
fn child_with_tracing_on() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    log::set_protocol_trace(true);
    Scenario::new()
        .client("a")
        .run(|c| c.send(|out| out.message(99, 0, |_| Ok(()))))
        .expect_error(wl_display::error::INVALID_OBJECT);
}

#[test]
fn requests_events_and_protocol_errors_are_traced() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_with_tracing_on"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    for line in [
        "wl_display@1.get_registry(new @2)",
        "-> wl_registry@2.global(1, \"wl_fixes\", 1)",
        "-> wl_display@1.delete_id(3)",
        "-> wl_display@1.error(@1, 0, ",
    ] {
        assert!(text.contains(line), "no {line:?} in:\n{text}");
    }
}
