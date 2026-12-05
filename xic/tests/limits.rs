//! xic raises its own descriptor limit, and the programs it starts are given
//! the one it was started with.

mod client;

use std::io::Write;
use std::process::Command;

use xic::backend::child::Child;
use xic::backend::limits;

fn soft() -> u64 {
    let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
    let line = limits.lines().find(|l| l.starts_with("Max open files"));
    let word = line.unwrap().split_whitespace().nth(3).unwrap();
    word.parse().unwrap()
}

#[test]
fn accepts_more_descriptors_for_ourselves_and_rejects_them_for_what_we_start() {
    let started_with = soft();
    limits::raise_descriptors().unwrap();
    assert!(soft() >= started_with);
    let scratch = client::scratch("limits");
    let said = scratch.join("said");
    let (wait, mut go) = std::io::pipe().unwrap();
    let mut command = Command::new("sh");
    command.args(["-c", "read _; ulimit -n"]);
    command.stdin(wait);
    command.stdout(std::fs::File::create(&said).unwrap());
    let child = Child::spawn(command).unwrap();
    // It asks only once told to: by then it has been given its limit.
    go.write_all(b"\n").unwrap();
    assert!(child.reap().unwrap().success());
    let said = std::fs::read_to_string(said).unwrap();
    assert_eq!(said.trim(), started_with.to_string());
}
