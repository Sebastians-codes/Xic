//! Every test works only in a folder of its own under the build folder, and no job is ever given
//! a path outside it: a guard that failed must not be able to cost anything.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use files::ops::{
    Answer, Case, Control, Dirs, Event, History, Kind, New, Op, Rule, Summary, list_archive,
    plan_rename, read_member, run, trash_list, unfinished,
};

struct Place {
    root: PathBuf,
    dirs: Dirs,
}

fn place(name: &str) -> Place {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("data")).unwrap();
    let dirs = Dirs { data: root.join("data"), mounts: Vec::new() };
    Place { root, dirs }
}

impl Place {
    fn at(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.at(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap_or_else(|_| "(none)".into())
    }

    /// Does `op`, answering every question with `answer`.
    fn answering(&self, op: Op, answer: Answer) -> (Summary, usize) {
        let control = Control::default();
        let mut asked = 0;
        let summary = run(op, &self.dirs, &control, |event| {
            if !matches!(event, Event::Progress(_)) {
                asked += 1;
                control.answer(answer, false);
            }
        });
        (summary, asked)
    }

    fn done(&self, op: Op) -> Summary {
        let (summary, asked) = self.answering(op, Answer::Cancel);
        assert_eq!((asked, &summary.failed), (0, &Vec::new()));
        summary
    }

    /// Undoes or redoes, and takes what that did into the history.
    fn back(&self, history: &mut History, redo: bool) {
        let op = if redo { history.redo() } else { history.undo() };
        history.add(self.done(op.expect("something to do")).record);
    }

    /// Every folder, file and link under `name`, with what is in it.
    fn tree(&self, name: &str) -> Vec<String> {
        fn walk(path: &Path, under: &Path, out: &mut Vec<String>) {
            let meta = fs::symlink_metadata(path).unwrap();
            let name = path.strip_prefix(under).unwrap().display().to_string();
            if meta.is_dir() {
                out.push(format!("{name}/"));
                for entry in fs::read_dir(path).unwrap() {
                    walk(&entry.unwrap().path(), under, out);
                }
            } else if meta.is_symlink() {
                out.push(format!("{name} -> {}", fs::read_link(path).unwrap().display()));
            } else {
                out.push(format!("{name}={}", fs::read_to_string(path).unwrap()));
            }
        }
        let mut out = Vec::new();
        if fs::symlink_metadata(self.at(name)).is_ok() {
            walk(&self.at(name), &self.at(name), &mut out);
        }
        out.sort();
        out
    }
}

fn copy(sources: &[&PathBuf], into: &Path) -> Op {
    Op::Copy { sources: sources.iter().map(|&p| p.clone()).collect(), into: into.to_owned() }
}

fn moving(sources: &[&PathBuf], into: &Path) -> Op {
    Op::Move { sources: sources.iter().map(|&p| p.clone()).collect(), into: into.to_owned() }
}

#[test]
fn two_jobs_putting_the_same_names_in_one_place_ask_and_never_fail() {
    let p = place("two-jobs");
    for n in 0..200 {
        p.file(&format!("from/d{n}/f"), "1");
        p.file(&format!("from/f{n}"), "2");
    }
    let into = p.folder("into");
    let sources: Vec<PathBuf> =
        fs::read_dir(p.at("from")).unwrap().map(|e| e.unwrap().path()).collect();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                let control = Control::default();
                start.wait();
                let op = Op::Copy { sources: sources.clone(), into: into.clone() };
                let summary = run(op, &p.dirs, &control, |event| match event {
                    Event::Conflict(_) => control.answer(Answer::KeepBoth, false),
                    Event::Problem { error, .. } => panic!("{error}"),
                    Event::Progress(_) => {}
                });
                assert_eq!(summary.failed, []);
            });
        }
    });
    assert_eq!(fs::read_dir(&into).unwrap().count(), 800);
}

#[test]
fn a_copy_takes_modes_times_and_links_as_they_are() {
    let p = place("copy");
    p.file("a/tool", "run");
    p.file("outside", "not to be followed");
    symlink(p.at("outside"), p.at("a/link")).unwrap();
    fs::set_permissions(p.at("a/tool"), fs::Permissions::from_mode(0o751)).unwrap();
    let into = p.folder("into");
    let summary = p.done(copy(&[&p.at("a")], &into));
    assert_eq!(p.tree("into/a"), p.tree("a"));
    let meta = |name| fs::metadata(p.at(name)).unwrap();
    assert_eq!(meta("into/a/tool").permissions().mode() & 0o777, 0o751);
    assert_eq!(meta("into/a/tool").modified().unwrap(), meta("a/tool").modified().unwrap());
    assert_eq!(meta("into/a").modified().unwrap(), meta("a").modified().unwrap());
    assert_eq!(summary.record.steps().len(), 1, "a folder is one step");
}

#[test]
fn a_copy_into_its_own_folder_gets_a_free_name() {
    let p = place("duplicate");
    let file = p.file("x.tar.gz", "1");
    let folder = p.folder("d.d");
    p.done(copy(&[&file, &folder], &p.root));
    p.done(copy(&[&file], &p.root));
    assert_eq!(p.read("x.tar (2).gz"), "1");
    assert_eq!(p.read("x.tar (3).gz"), "1");
    assert!(p.at("d.d (2)").is_dir());
}

#[test]
fn a_name_that_is_no_text_is_copied_byte_for_byte() {
    let p = place("bytes");
    let file = p.root.join(OsStr::from_bytes(b"\xff\n name"));
    fs::write(&file, "1").unwrap();
    let into = p.folder("into");
    p.done(copy(&[&file], &into));
    p.done(Op::Trash(vec![file.clone()]));
    assert!(into.join(file.file_name().unwrap()).exists());
    assert_eq!(trash_list(&p.dirs)[0].original, file);
}

#[test]
fn a_folder_cannot_go_into_itself_even_by_a_link() {
    let p = place("itself");
    let a = p.folder("a");
    p.folder("a/b");
    symlink(p.at("a/b"), p.at("way")).unwrap();
    for into in [p.at("a/b"), p.at("way"), a.clone()] {
        for op in [copy(&[&a], &into), moving(&[&a], &into)] {
            let (summary, _) = p.answering(op, Answer::Cancel);
            assert_eq!(summary.failed.len(), 1);
        }
    }
    assert_eq!(p.tree("a"), ["/", "b/"]);
}

#[test]
fn nothing_is_written_over_without_an_answer() {
    for (answer, there, beside) in [
        (Answer::Skip, "old", "(none)"),
        (Answer::Cancel, "old", "(none)"),
        (Answer::KeepBoth, "old", "new"),
        (Answer::Replace, "new", "(none)"),
    ] {
        for moves in [false, true] {
            let p = place("conflict");
            let source = p.file("from/f", "new");
            p.file("into/f", "old");
            let op = if moves { moving } else { copy };
            let (summary, asked) = p.answering(op(&[&source], &p.at("into")), answer);
            assert_eq!(asked, 1);
            assert_eq!((p.read("into/f"), p.read("into/f (2)")), (there.into(), beside.into()));
            let left = moves && matches!(answer, Answer::KeepBoth | Answer::Replace);
            assert_eq!(source.exists(), !left, "{answer:?} {moves}");
            // and all of it can be taken back, what was replaced too
            let mut history = History::default();
            history.add(summary.record);
            if history.undo_name().is_some() {
                p.back(&mut history, false);
                assert_eq!(p.tree("from"), ["/", "f=new"], "{answer:?} {moves}");
                assert_eq!(p.tree("into"), ["/", "f=old"], "{answer:?} {moves}");
                p.back(&mut history, true);
                assert_eq!(p.read("into/f"), there);
                assert_eq!(p.read("into/f (2)"), beside);
            }
        }
    }
}

#[test]
fn replace_all_said_of_files_does_not_replace_a_folder() {
    let p = place("for-all");
    let (a, b, d) = (p.file("from/a", "1"), p.file("from/b", "2"), p.folder("from/d"));
    p.file("into/a", "old");
    p.file("into/b", "old");
    p.file("into/d/keep", "k");
    let control = Control::default();
    let mut folders = Vec::new();
    run(copy(&[&a, &b, &d], &p.at("into")), &p.dirs, &control, |event| {
        if let Event::Conflict(conflict) = event {
            folders.push(conflict.folders);
            control.answer(if conflict.folders { Answer::Skip } else { Answer::Replace }, true);
        }
    });
    assert_eq!(folders, [false, true]);
    assert_eq!(p.tree("into"), ["/", "a=1", "b=2", "d/", "d/keep=k"]);
}

#[test]
fn merged_folders_keep_both_sides_and_undo_parts_them_again() {
    for moves in [false, true] {
        let p = place("merge");
        let source = p.folder("from/d");
        p.file("from/d/new", "n");
        p.file("from/d/sub/deep", "x");
        p.file("into/d/old", "o");
        let before = (p.tree("from"), p.tree("into"));
        let op = if moves { moving } else { copy };
        let (summary, _) = p.answering(op(&[&source], &p.at("into")), Answer::Merge);
        assert_eq!(p.tree("into/d"), ["/", "new=n", "old=o", "sub/", "sub/deep=x"]);
        assert_eq!(source.exists(), !moves);
        let after = (p.tree("from"), p.tree("into"));
        let mut history = History::default();
        history.add(summary.record);
        p.back(&mut history, false);
        assert_eq!((p.tree("from"), p.tree("into")), before);
        p.back(&mut history, true);
        assert_eq!((p.tree("from"), p.tree("into")), after);
    }
}

#[test]
fn trash_is_listed_restored_and_undone() {
    let p = place("trash");
    let (a, d) = (p.file("a b%.txt", "1"), p.folder("d"));
    p.file("d/in", "2");
    let second = p.file("other/a b%.txt", "3");
    let mut history = History::default();
    history.add(p.done(Op::Trash(vec![a.clone(), d.clone(), second.clone()])).record);
    assert!(!a.exists() && !d.exists() && !second.exists());
    let listed = trash_list(&p.dirs);
    let mut originals: Vec<_> = listed.iter().map(|item| item.original.clone()).collect();
    originals.sort();
    let mut expected = [a, d, second];
    expected.sort();
    assert_eq!(originals, expected);
    let info = fs::read_to_string(p.dirs.data.join("Trash/info/a b%.txt.trashinfo")).unwrap();
    assert!(info.starts_with("[Trash Info]\nPath=/") && info.contains("a%20b%25.txt\n"), "{info}");

    let read = || (p.read("a b%.txt"), p.read("d/in"), p.read("other/a b%.txt"));
    p.back(&mut history, false);
    assert_eq!(read(), ("1".into(), "2".into(), "3".into()));
    assert_eq!(trash_list(&p.dirs), []);
    p.back(&mut history, true);
    assert_eq!(trash_list(&p.dirs).len(), 3);

    let restored = p.done(Op::Restore(trash_list(&p.dirs)));
    assert_eq!(read(), ("1".into(), "2".into(), "3".into()));
    history.add(restored.record);
    p.back(&mut history, false);
    assert_eq!(trash_list(&p.dirs).len(), 3, "undoing a restore trashes again");

    p.done(Op::Purge(trash_list(&p.dirs)));
    assert_eq!(p.tree("data/Trash"), ["/", "files/", "info/"]);
}

#[test]
fn delete_never_follows_a_link() {
    let p = place("delete");
    p.file("keep/precious", "1");
    let d = p.folder("d");
    p.file("d/sub/f", "2");
    symlink(p.at("keep"), p.at("d/link")).unwrap();
    symlink(p.at("keep"), p.at("direct")).unwrap();
    let summary = p.done(Op::Delete(vec![d.clone(), p.at("direct")]));
    assert!(!d.exists() && fs::symlink_metadata(p.at("direct")).is_err());
    assert_eq!(p.read("keep/precious"), "1");
    assert!(summary.record.steps().is_empty());
}

#[test]
fn a_folder_that_keeps_its_owner_out_is_deleted_with_all_in_it() {
    let p = place("delete-closed");
    let close = |name: &str, mode| {
        fs::set_permissions(p.at(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    let mode = |name: &str| fs::metadata(p.at(name)).unwrap().permissions().mode() & 0o777;
    p.file("beside/f", "1");
    p.file("alone/f", "2");
    for name in ["d/locked/in/f", "d/unlisted/f", "d/no-entry/f", "d/no-writing/f"] {
        p.file(name, "3");
    }
    symlink(p.at("beside"), p.at("d/no-writing/link")).unwrap();
    close("d/locked/in", 0o500);
    for (name, mode) in
        [("locked", 0o000), ("unlisted", 0o300), ("no-entry", 0o615), ("no-writing", 0o555)]
    {
        close(&format!("d/{name}"), mode);
    }
    close("beside", 0o555);
    close("alone", 0o555);
    p.done(Op::Delete(vec![p.at("d")]));
    assert!(!p.at("d").exists());
    // what only a link leads to keeps its mode, as it keeps what is in it
    assert_eq!((p.read("beside/f").as_str(), mode("beside")), ("1", 0o555));

    // a file alone, picked out of a folder that keeps it, is not worth opening that for
    let (summary, asked) = p.answering(Op::Delete(vec![p.at("alone/f")]), Answer::Skip);
    assert_eq!((asked, summary.failed.len()), (1, 1));
    assert_eq!((p.read("alone/f").as_str(), mode("alone")), ("2", 0o555));
    close("beside", 0o755);
    close("alone", 0o755);
}

#[test]
fn a_closed_folder_is_closed_again_when_deleting_it_is_called_off() {
    let p = place("delete-closed-stopped");
    p.file("d/sub/f", "1");
    p.file("d/sub/g", "2");
    fs::set_permissions(p.at("d"), fs::Permissions::from_mode(0o500)).unwrap();
    let control = Control::default();
    let mode = || fs::metadata(p.at("d")).unwrap().permissions().mode() & 0o777;
    let mut opened = false;
    // what is missing is asked about, and time passes: from then on each step is told of
    let both = vec![p.at("missing"), p.at("d")];
    let summary = run(Op::Delete(both), &p.dirs, &control, |event| {
        if !matches!(event, Event::Progress(_)) {
            control.answer(Answer::Skip, false);
        } else if !opened && mode() == 0o700 {
            opened = true;
            control.cancel();
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
    });
    assert!(opened && summary.cancelled);
    assert_eq!(mode(), 0o500);
    fs::set_permissions(p.at("d"), fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn what_cannot_be_done_is_asked_about_and_named() {
    let p = place("problem");
    let (summary, asked) = p.answering(Op::Trash(vec![p.at("missing")]), Answer::Skip);
    assert_eq!((asked, summary.failed.len()), (1, 1));
}

#[test]
fn a_cancelled_copy_leaves_no_half_file() {
    let p = place("cancel");
    let big = p.at("big");
    fs::write(&big, vec![7u8; 32 << 20]).unwrap();
    let into = p.folder("into");
    let control = Control::default();
    control.cancel();
    let summary = run(copy(&[&big], &into), &p.dirs, &control, |_| {});
    assert!(summary.cancelled);
    assert_eq!(p.tree("into"), ["/"]);
}

#[test]
fn a_copy_that_was_cut_off_is_taken_up_and_a_wrong_part_is_not() {
    let p = place("resume");
    let source = p.file("f", "0123456789");
    for (number, part) in ["01234", "XXXXX", "0123456789 and more"].iter().enumerate() {
        let into = p.folder(&format!("into{number}"));
        fs::write(into.join(".f.files-part"), part).unwrap();
        p.done(copy(&[&source], &into));
        assert_eq!(p.tree(&format!("into{number}")), ["/", "f=0123456789"]);
    }
}

#[test]
fn make_builds_the_way_and_undo_takes_back_only_what_is_still_empty() {
    let p = place("make");
    let mut history = History::default();
    history.add(p.done(Op::Make { path: p.at("x/y/f"), what: New::File }).record);
    assert_eq!(p.tree("x"), ["/", "y/", "y/f="]);
    p.back(&mut history, false);
    assert_eq!(p.tree("x"), Vec::<String>::new());
    p.back(&mut history, true);
    fs::write(p.at("x/y/f"), "written since").unwrap();
    p.back(&mut history, false);
    assert!(!p.at("x/y/f").exists());
    assert!(trash_list(&p.dirs).iter().any(|item| item.original == p.at("x/y/f")));
    let taken = Op::Make { path: p.at("data"), what: New::Folder };
    let (summary, _) = p.answering(taken, Answer::Skip);
    assert_eq!(summary.failed.len(), 1);
}

#[test]
fn names_swap_and_undo() {
    let p = place("rename");
    let (a, b) = (p.file("a", "A"), p.file("b", "B"));
    let c = p.file("c", "C");
    let mut history = History::default();
    let renames = vec![(a, "b".into()), (b, "a".into()), (c, "d".into())];
    history.add(p.done(Op::Rename(renames)).record);
    let read = || (p.read("a"), p.read("b"), p.read("c"), p.read("d"));
    assert_eq!(read(), ("B".into(), "A".into(), "(none)".into(), "C".into()));
    p.back(&mut history, false);
    assert_eq!(read(), ("A".into(), "B".into(), "C".into(), "(none)".into()));
    p.back(&mut history, true);
    assert_eq!(read(), ("B".into(), "A".into(), "(none)".into(), "C".into()));
}

#[test]
fn a_rename_that_is_skipped_leaves_the_old_name() {
    let p = place("rename-skip");
    let (a, b) = (p.file("d/a", "A"), p.file("d/b", "B"));
    p.file("d/z", "Z");
    let (_, asked) = p.answering(Op::Rename(vec![(a, "b".into()), (b, "z".into())]), Answer::Skip);
    assert!(asked > 0);
    assert_eq!(p.tree("d"), ["/", "a=A", "b=B", "z=Z"]);
}

#[test]
fn the_plan_shows_what_many_renames_would_do() {
    let p = place("plan");
    let paths = vec![p.file("IMG_1.JPG", ""), p.file("IMG_2.JPG", "")];
    let rule = Rule {
        find: "IMG_".into(),
        template: "trip {n:3}{ext}".into(),
        start: 7,
        ..Rule::default()
    };
    let names: Vec<_> = plan_rename(&paths, &rule).unwrap().into_iter().map(|r| r.to).collect();
    assert_eq!(names, ["trip 007.JPG", "trip 008.JPG"]);
    let same = Rule { template: "x{nope}".into(), ..Rule::default() };
    let plan = plan_rename(&paths, &same).unwrap();
    assert_eq!(plan[0].to, "x{nope}");
    assert!(plan.iter().all(|r| r.problem.is_some()));

    let names = |paths: &[PathBuf], rule: Rule| -> Vec<_> {
        plan_rename(paths, &rule).unwrap().into_iter().map(|r| r.to).collect()
    };
    let regex = Rule {
        find: "^IMG_([0-9]+)$".into(),
        regex: true,
        replace: "photo-$1".into(),
        ..Rule::default()
    };
    assert_eq!(names(&paths, regex), ["photo-1.JPG", "photo-2.JPG"]);
    let title = Rule { case: Case::Title, ..Rule::default() };
    let shouted = [p.file("DON'T STOP_me 2ND.TXT", "")];
    assert_eq!(names(&shouted, title), ["Don't Stop_Me 2nd.txt"]);
    let broken = Rule { find: "(".into(), regex: true, ..Rule::default() };
    assert!(plan_rename(&paths, &broken).is_err());
}

#[test]
fn permissions_are_changed_through_a_tree_and_back() {
    let p = place("mode");
    let d = p.folder("d");
    p.file("d/f", "1");
    let mode = |name| fs::metadata(p.at(name)).unwrap().permissions().mode() & 0o777;
    let before = (mode("d"), mode("d/f"));
    let mut history = History::default();
    let op = Op::SetMode { paths: vec![d], set: 0, clear: 0o077, recursive: true };
    history.add(p.done(op).record);
    assert_eq!((mode("d") & 0o077, mode("d/f") & 0o077), (0, 0));
    p.back(&mut history, false);
    assert_eq!((mode("d"), mode("d/f")), before);
}

fn extract(archive: &Path, into: &Path, only: &[&str]) -> Op {
    let only = only.iter().map(PathBuf::from).collect();
    Op::Extract { archive: archive.to_owned(), into: into.to_owned(), only, passphrase: None }
}

#[test]
fn an_archive_is_made_listed_and_taken_out_again() {
    for kind in ["zip", "tar.gz", "7z"] {
        let p = place("archive");
        let d = p.folder("d");
        p.file("d/in", "1");
        let odd = p.file("-a [1]*", "2");
        let archive = p.at(&format!("both.{kind}"));
        let mut history = History::default();
        let op = Op::Compress { sources: vec![d, odd], archive: archive.clone() };
        history.add(p.done(op).record);
        let listed = list_archive(&archive, None).unwrap();
        let file = listed.iter().find(|m| m.path.ends_with("in")).unwrap();
        assert_eq!((file.kind, file.len), (Kind::File, 1), "{kind}: {listed:?}");

        let into = p.folder("out");
        history.add(p.done(extract(&archive, &into, &[])).record);
        assert_eq!(p.tree("out"), ["/", "both/", "both/-a [1]*=2", "both/d/", "both/d/in=1"]);
        p.back(&mut history, false);
        assert_eq!(p.tree("out"), ["/"], "{kind}");
        p.back(&mut history, false);
        assert!(!archive.exists(), "{kind}");
        p.back(&mut history, true);
        assert!(archive.exists(), "{kind}");
    }
}

#[test]
fn taking_out_of_an_archive_writes_over_nothing_unasked() {
    let p = place("archive-conflict");
    let f = p.file("from/f", "new");
    let archive = p.at("a.zip");
    p.done(Op::Compress { sources: vec![f], archive: archive.clone() });
    p.file("out/f", "old");
    let (summary, asked) = p.answering(extract(&archive, &p.at("out"), &[]), Answer::Skip);
    assert_eq!((asked, summary.record.steps().len()), (1, 0));
    assert_eq!(p.tree("out"), ["/", "f=old"]);
    p.done(extract(&archive, &p.folder("one"), &["f"]));
    assert_eq!(p.tree("one"), ["/", "f=new"]);
}

#[test]
fn one_entry_is_read_and_picked_out_without_the_way_to_it() {
    for kind in ["zip", "tar.gz", "7z"] {
        let p = place(&format!("member-{kind}"));
        p.file("d/sub/a [1]", "hello");
        p.file("d/sub/b", "2");
        p.file("d/other", "3");
        let archive = p.at(&format!("x.{kind}"));
        p.done(Op::Compress { sources: vec![p.at("d")], archive: archive.clone() });
        let listed = list_archive(&archive, None).unwrap();
        let name = |path: &str| listed.iter().find(|m| m.path == Path::new(path)).unwrap();
        let file = name("d/sub/a [1]").name.clone();
        assert_eq!(read_member(&archive, &file, None, 100).unwrap(), b"hello", "{kind}");
        assert_eq!(read_member(&archive, &file, None, 3).unwrap(), b"hel", "{kind}");
        assert!(read_member(&archive, Path::new("not there"), None, 3).is_err(), "{kind}");

        let only = vec![file, name("d/sub/b").name.clone()];
        let into = p.folder("out");
        p.done(Op::Extract { archive: archive.clone(), into, only, passphrase: None });
        assert_eq!(p.tree("out"), ["/", "a [1]=hello", "b=2"], "{kind}");
    }
}

#[test]
fn an_encrypted_7z_is_read_by_7z_when_bsdtar_cannot() {
    if std::process::Command::new("7z").arg("i").output().is_err() {
        return;
    }
    for header in ["-mhe=off", "-mhe=on"] {
        let p = place(&format!("sealed{header}"));
        p.file("d/f", "secret text");
        let made = std::process::Command::new("7z")
            .current_dir(&p.root)
            .args(["a", "-psesame", header, "a.7z", "d"])
            .output()
            .unwrap();
        assert!(made.status.success());
        let archive = p.at("a.7z");
        let key = Some(OsStr::new("sesame"));
        let listed = list_archive(&archive, key).unwrap();
        let seen: Vec<_> = listed.iter().map(|m| (m.path.to_str().unwrap(), m.kind)).collect();
        assert_eq!(seen, [("d", Kind::Folder), ("d/f", Kind::File)], "{header}");
        assert_eq!(listed[1].len, 11);
        assert!(listed[1].modified > 0);
        assert_eq!(read_member(&archive, &listed[1].name, key, 6).unwrap(), b"secret");
        assert!(read_member(&archive, &listed[1].name, Some(OsStr::new("no")), 6).is_err());
        let into = p.folder("out");
        let passphrase = key.map(OsStr::to_owned);
        p.done(Op::Extract { archive, into, only: Vec::new(), passphrase });
        assert_eq!(p.tree("out"), ["/", "d/", "d/f=secret text"], "{header}");

        let picks = p.folder("picked");
        let pick = |name: &str| Op::Extract {
            archive: p.at("a.7z"),
            into: picks.clone(),
            only: vec![PathBuf::from(name)],
            passphrase: key.map(OsStr::to_owned),
        };
        p.done(pick("d/f"));
        assert_eq!(p.tree("picked"), ["/", "f=secret text"], "{header}");
        let (missing, _) = p.answering(pick("d/nope"), Answer::Skip);
        assert_eq!(missing.failed.len(), 1, "{header}");
    }
}

/// `bsdtar` fails at the link with words of its own, after saying why it failed at the file.
#[test]
fn a_link_in_an_encrypted_7z_does_not_hide_that_it_is_encrypted() {
    if std::process::Command::new("7z").arg("i").output().is_err() {
        return;
    }
    let p = place("sealed-link");
    p.file("d/f", "x");
    symlink("f", p.at("d/s")).unwrap();
    let made = std::process::Command::new("7z")
        .current_dir(&p.root)
        .args(["a", "-snl", "-psesame", "a.7z", "d"])
        .output()
        .unwrap();
    assert!(made.status.success());
    let into = p.folder("out");
    let passphrase = Some(OsString::from("sesame"));
    p.done(Op::Extract { archive: p.at("a.7z"), into, only: Vec::new(), passphrase });
    assert_eq!(p.tree("out/d"), p.tree("d"));
}

#[test]
fn names_that_are_not_utf8_are_refused_for_a_zip_and_read_from_one_already_made() {
    if std::process::Command::new("7z").arg("i").output().is_err() {
        return;
    }
    let p = place("bytes-in-zip");
    let bad = OsStr::from_bytes(b"bad\xff");
    p.file("d/good", "1");
    fs::write(p.at("d").join(bad), "2").unwrap();
    for ending in ["zip", "7z"] {
        let archive = p.at(&format!("refused.{ending}"));
        let op = Op::Compress { sources: vec![p.at("d")], archive: archive.clone() };
        let (refused, _) = p.answering(op, Answer::Cancel);
        assert_eq!(refused.failed.len(), 1);
        assert!(!archive.exists());
    }
    let made = std::process::Command::new("bsdtar")
        .env("LC_ALL", "C.UTF-8")
        .current_dir(&p.root)
        .args(["-a", "-cf", "a.zip", "d"])
        .output()
        .unwrap();
    assert!(made.status.success());
    let listed = list_archive(&p.at("a.zip"), None).unwrap();
    assert_eq!(listed.len(), 3, "{listed:?}");
    let into = p.folder("out");
    p.done(Op::Extract { archive: p.at("a.zip"), into, only: Vec::new(), passphrase: None });
    assert_eq!(p.tree("out/d"), p.tree("d"));
}

/// An archive of "." has the top itself in it, which is nothing to show.
#[test]
fn a_tar_of_a_folder_from_inside_lists_no_nameless_entry() {
    let p = place("tar-of-dot");
    p.file("d/b/c/one", "1");
    p.file("d/b/two", "2");
    let made = std::process::Command::new("bsdtar")
        .current_dir(p.at("d"))
        .args(["-cf", "../a.tar", "."])
        .output()
        .unwrap();
    assert!(made.status.success());
    let listed = list_archive(&p.at("a.tar"), None).unwrap();
    assert!(listed.iter().all(|m| !m.path.as_os_str().is_empty()), "{listed:?}");
    // picks from different depths lose only what both are in
    let only = listed.iter().filter(|m| m.kind == Kind::File).map(|m| m.name.clone()).collect();
    let into = p.folder("out");
    p.done(Op::Extract { archive: p.at("a.tar"), into, only, passphrase: None });
    assert_eq!(p.tree("out"), ["/", "c/", "c/one=1", "two=2"]);
}

/// The files under `name` that are only there while something is under way.
fn leftovers(p: &Place, name: &str) -> Vec<String> {
    p.tree(name).into_iter().filter(|line| line.contains(".files-")).collect()
}

#[test]
fn delete_works_in_a_folder_reached_through_a_link() {
    let p = place("delete-through-link");
    p.file("real/d/f", "1");
    symlink(p.at("real"), p.at("way")).unwrap();
    p.done(Op::Delete(vec![p.at("way/d")]));
    assert_eq!(p.tree("real"), ["/"]);
}

#[test]
fn a_part_another_job_holds_is_left_alone() {
    let p = place("held-part");
    let a = p.file("a/f", "mine");
    let held = p.file("into/.f.files-part", "theirs, half");
    let lock = fs::File::open(&held).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::LockExclusive).unwrap();
    p.done(copy(&[&a], &p.at("into")));
    assert_eq!(p.read("into/f"), "mine");
    assert_eq!(p.read("into/.f.files-part"), "theirs, half");
}

#[test]
fn replace_all_said_of_files_does_not_replace_a_folder_with_a_file() {
    let p = place("replace-mixed");
    let a = p.file("from/a", "new");
    let b = p.file("from/b", "a file");
    p.file("into/a", "old");
    p.file("into/b/kept", "1");
    let control = Control::default();
    let mut asked = 0;
    run(copy(&[&a, &b], &p.at("into")), &p.dirs, &control, |event| {
        if matches!(event, Event::Conflict(_)) {
            asked += 1;
            control.answer(if asked == 1 { Answer::Replace } else { Answer::Skip }, true);
        }
    });
    assert_eq!(asked, 2);
    assert_eq!(p.read("into/b/kept"), "1");
}

#[test]
fn an_undo_that_is_cancelled_or_skipped_can_be_done_later() {
    let p = place("undo-cancelled");
    let a = p.file("a", "1");
    p.folder("into");
    let mut history = History::default();
    history.add(p.done(moving(&[&a], &p.at("into"))).record);
    p.file("a", "newcomer");
    for answer in [Answer::Cancel, Answer::Skip] {
        let undo = history.undo().expect("still there");
        history.add(p.answering(undo, answer).0.record);
    }
    fs::remove_file(&a).unwrap();
    p.back(&mut history, false);
    assert_eq!(p.read("a"), "1");
}

#[test]
fn a_chain_of_names_with_a_taken_end_hides_nothing() {
    let p = place("chain");
    let renames = ["1", "2", "3"].map(|name| {
        (p.file(&format!("d/{name}"), name), (name.parse::<u8>().unwrap() + 1).to_string().into())
    });
    p.file("d/4", "4");
    let (summary, asked) = p.answering(Op::Rename(renames.to_vec()), Answer::Skip);
    assert_eq!(asked, 3);
    assert_eq!(p.tree("d"), ["/", "1=1", "2=2", "3=3", "4=4"]);
    assert_eq!(summary.record.steps().len(), 0);
}

#[test]
fn a_trash_on_a_drive_restores_nothing_off_the_drive() {
    let mut p = place("drive-trash");
    let uid = rustix::process::getuid().as_raw();
    let trash = format!("drive/.Trash-{uid}");
    p.file(&format!("{trash}/files/climbs"), "1");
    p.file(&format!("{trash}/info/climbs.trashinfo"), "[Trash Info]\nPath=../escape\n");
    p.file(&format!("{trash}/files/linked"), "2");
    p.file(&format!("{trash}/info/linked.trashinfo"), "[Trash Info]\nPath=way/escape\n");
    p.folder("outside");
    symlink(p.at("outside"), p.at("drive/way")).unwrap();
    p.dirs.mounts = vec![p.at("drive")];
    let (summary, _) = p.answering(Op::Restore(trash_list(&p.dirs)), Answer::Skip);
    assert_eq!(p.read("drive/climbs"), "1");
    assert_eq!(p.read("escape"), "(none)");
    assert_eq!(p.tree("outside"), ["/"]);
    assert_eq!(summary.failed.len(), 1);
}

#[test]
fn a_read_only_folder_is_moved_trashed_and_taken_out_of_an_archive() {
    let p = place("read-only");
    p.file("d/inner/f", "1");
    let shut = |path: &str| {
        fs::set_permissions(p.at(path), fs::Permissions::from_mode(0o555)).unwrap();
    };
    let mode = |path: &str| fs::metadata(p.at(path)).unwrap().permissions().mode() & 0o777;
    shut("d/inner");
    shut("d");
    p.done(Op::Compress { sources: vec![p.at("d")], archive: p.at("d.tar") });
    let into = p.folder("out");
    p.done(extract(&p.at("d.tar"), &into, &[]));
    assert_eq!((p.read("out/d/inner/f").as_str(), mode("out/d")), ("1", 0o555));
    assert_eq!(leftovers(&p, "out"), Vec::<String>::new());
    let mut history = History::default();
    let there = p.folder("there");
    history.add(p.done(moving(&[&p.at("out/d")], &there)).record);
    history.add(p.done(Op::Trash(vec![p.at("there/d")])).record);
    assert!(!p.at("there/d").exists());
    p.back(&mut history, false);
    assert_eq!(mode("there/d"), 0o555);
    // a test run that follows has to be able to clear it away
    for path in ["d", "d/inner", "there/d", "there/d/inner"] {
        fs::set_permissions(p.at(path), fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn members_named_like_options_are_only_names() {
    let p = place("option-names");
    let sources: Vec<PathBuf> = ["-P", "--use-compress-program=touch PWNED", "^a$", "plain"]
        .iter()
        .map(|name| p.file(&format!("d/{name}"), "1"))
        .collect();
    p.done(Op::Compress { sources, archive: p.at("a.tar") });
    let members = list_archive(&p.at("a.tar"), None).unwrap();
    assert_eq!(members.len(), 4);
    let into = p.folder("out");
    let only = members.iter().map(|member| member.name.clone()).collect();
    p.done(Op::Extract { archive: p.at("a.tar"), into, only, passphrase: None });
    assert_eq!(p.tree("out"), p.tree("d"));
}

#[test]
fn an_archive_that_would_not_hold_what_was_asked_is_not_made() {
    let p = place("refused-archives");
    let a = p.file("a/f", "a");
    let b = p.file("b/f", "b");
    for (sources, name) in [(vec![a.clone(), b], "two.zip"), (vec![a], "x.rar")] {
        let (summary, _) = p.answering(Op::Compress { sources, archive: p.at(name) }, Answer::Skip);
        assert_eq!(summary.failed.len(), 1, "{name}");
        assert!(!p.at(name).exists());
    }
}

#[test]
fn a_resumed_job_keeps_to_what_was_chosen() {
    let p = place("resume-keep-both");
    p.file("from/d/one", "1");
    p.file("from/d/two", "2");
    p.file("into/d/theirs", "x");
    fs::set_permissions(p.at("from/d"), fs::Permissions::from_mode(0o750)).unwrap();
    // a second source that can't be read: the job stops to ask when "d" is settled
    let shut = p.file("from/z", "z");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
    let control = Control::default();
    // copied beside it, then cut off: as a crash leaves it, the note stays
    let note = p.at("data/files/jobs");
    let mut kept = None;
    let sources = [&p.at("from/d"), &shut];
    run(copy(&sources, &p.at("into")), &p.dirs, &control, |event| match event {
        Event::Conflict(_) => control.answer(Answer::KeepBoth, false),
        Event::Problem { .. } => {
            let path = fs::read_dir(&note).unwrap().next().unwrap().unwrap().path();
            kept = Some((path.clone(), fs::read(path).unwrap()));
            control.answer(Answer::Skip, false);
        }
        Event::Progress(_) => {}
    });
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o644)).unwrap();
    let (path, text) = kept.expect("a note was seen while it ran");
    fs::write(path, text).unwrap();
    fs::remove_file(p.at("into/d (2)/two")).unwrap();
    fs::set_permissions(p.at("into/d (2)"), fs::Permissions::from_mode(0o700)).unwrap();

    let job = unfinished(&p.dirs).remove(0);
    p.done(Op::Resume(job));
    assert_eq!(p.tree("into/d"), ["/", "theirs=x"]);
    assert_eq!(p.tree("into/d (2)"), ["/", "one=1", "two=2"]);
    assert_eq!(fs::metadata(p.at("into/d (2)")).unwrap().permissions().mode() & 0o777, 0o750);
    assert_eq!(unfinished(&p.dirs), []);
}

#[test]
fn an_owner_with_a_space_in_the_name_is_listed_all_the_same() {
    let p = place("owner-space");
    p.file("d/f", "1");
    let made = std::process::Command::new("bsdtar")
        .args(["--uname", "domain users", "--gname", "a b", "-cf"])
        .arg(p.at("a.tar"))
        .arg("-C")
        .arg(p.at("d"))
        .arg("f")
        .status()
        .unwrap();
    assert!(made.success());
    let members = list_archive(&p.at("a.tar"), None).unwrap();
    assert_eq!((members[0].path.as_os_str(), members[0].len), (OsStr::new("f"), 1));
}

#[test]
fn a_source_that_is_not_there_is_done_with_only_when_it_is_known_to_have_left() {
    let p = place("resume-away");
    // half of what a move was bringing over
    p.folder("into/d");
    p.folder("drive");
    p.folder("data/files/jobs");
    let note = |kind: &str, name: &str, after: &str| {
        let (into, source) = (p.at("into"), p.at("drive/d"));
        let text = format!("{kind}\0{}\01\0{}\0{after}", into.display(), source.display());
        fs::write(p.at("data/files/jobs").join(name), text).unwrap();
    };
    note("copy", "1-1", "");
    note("move", "2-2", "");
    for job in unfinished(&p.dirs) {
        let (summary, _) = p.answering(Op::Resume(job), Answer::Skip);
        assert_eq!(summary.failed.len(), 1);
    }
    assert_eq!(unfinished(&p.dirs).len(), 2);
    for job in unfinished(&p.dirs) {
        job.forget();
    }
    note("move", "3-3", &format!("D\0{}\0\0", p.at("drive/d").display()));
    p.done(Op::Resume(unfinished(&p.dirs).remove(0)));
    assert_eq!(unfinished(&p.dirs), []);
}
