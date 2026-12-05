use std::fs;

use crate::scratch::Scratch;

#[test]
fn accepts_one_name_asked_for_twice_with_two_directories() {
    let (a, b) = (
        Scratch::beside_the_tests("twice"),
        Scratch::beside_the_tests("twice"),
    );
    assert_ne!(*a, *b);
    assert!(a.is_dir() && b.is_dir());
}

#[test]
fn rejects_leaving_a_directory_behind() {
    let dir = Scratch::beside_the_tests("gone");
    let path = dir.to_path_buf();
    fs::write(dir.join("file"), "x").unwrap();
    drop(dir);
    assert!(!path.exists());
}
