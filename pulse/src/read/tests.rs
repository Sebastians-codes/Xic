use super::*;

/// A folder of its own that goes with it.
pub(crate) struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        let at = std::env::temp_dir().join(format!("pulse-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        fs::create_dir_all(&at).unwrap();
        Self(at)
    }

    pub fn write(&self, name: &str, text: &str) {
        let at = self.0.join(name);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stat(pid: i32, name: &str, ticks: [u64; 2], started: u64) -> String {
    let [user, system] = ticks;
    format!(
        "{pid} ({name}) S 7 1 1 0 -1 4194560 9 9 9 9 {user} {system} 3 4 20 0 5 0 {started} 99 88 7"
    )
}

#[test]
fn a_folder_like_proc_is_read_whole() {
    let folder = Folder::new("whole");
    folder.write("stat", "cpu  10 0 5 80 5 0 0 0 4 0\ncpu0 4 0 1 45 0 0 0 0 0 0\nintr 5\ncpu9 1\n");
    folder.write("meminfo", "MemTotal: 1000 kB\nMemFree:  100 kB\nMemAvailable: 400 kB\n");
    folder.write("pressure/io", "some avg10=0.00 avg60=0.00 total=77\nfull avg10=0 total=5\n");
    folder.write("42/stat", &stat(42, "a) (b", [30, 12], 900));
    folder.write("42/smaps_rollup", "0-f ---p [rollup]\nRss: 9 kB\nPss: 7 kB\nSwapPss: 3 kB\n");
    folder.write("block/zram0/mm_stat", "900 300 400 0 500");
    folder.write("block/nvme0n1/mm_stat", "1 1 1");
    folder.write("self/stat", "not a number");

    let sample = Reader::new(&folder.0, &folder.0, u32::MAX).read();
    assert_eq!(sample.all, Ticks { busy: 15, total: 100 }, "waiting for a disk is idle");
    assert_eq!(sample.threads, [Ticks { busy: 5, total: 50 }]);
    assert_eq!(sample.memory.used(), 600 * 1024);
    assert_eq!(sample.memory.cache(), 300 * 1024);
    assert_eq!(sample.waits, Waits { cpu: 0, memory: 0, disk: 77 });
    let [only] = &sample.procs[..] else { panic!("{:?}", sample.procs) };
    assert_eq!((only.pid, only.parent, only.started), (42, 7, 900));
    assert_eq!((&*only.name, only.ticks, only.threads), ("a) (b", 42, 5));
    assert_eq!(only.held, Held { ram: 7 * 1024, swapped: 3 * 1024 });
    assert_eq!(sample.memory.packed, 400);
    assert!(!only.mine);
}

#[test]
fn a_name_the_kernel_cut_is_made_whole() {
    let folder = Folder::new("names");
    folder.write("1/stat", &stat(1, "xwayland-satell", [0, 0], 1));
    folder.write("1/cmdline", "/usr/bin/xwayland-satellite\0:0\0");
    folder.write("2/stat", &stat(2, "exactly-fifteen", [0, 0], 1));
    folder.write("2/cmdline", "/usr/bin/python\0");
    folder.write("3/stat", &stat(3, "layout-7c38b8f6", [0, 0], 1));
    folder.write("3/cmdline", "/x/deps/layout-7c38b8f6572a6c16\0--quiet\0");
    let mut names: Vec<_> = Reader::new(&folder.0, &folder.0, 0)
        .read()
        .procs
        .iter()
        .map(|p| p.name.to_string())
        .collect();
    names.sort();
    assert_eq!(names, ["exactly-fifteen", "layout", "xwayland-satellite"]);
}

#[test]
fn a_pid_given_to_another_process_is_a_new_one() {
    let folder = Folder::new("again");
    let mut reader = Reader::new(&folder.0, &folder.0, 0);
    folder.write("5/stat", &stat(5, "first", [1, 0], 10));
    assert_eq!(&*reader.read().procs[0].name, "first");
    folder.write("5/stat", &stat(5, "second", [1, 0], 20));
    assert_eq!(&*reader.read().procs[0].name, "second");
    assert_eq!(reader.known.len(), 1, "the one that ended is forgotten");
    assert_eq!(started(&folder.0, 5), Some(20));
    assert_eq!(started(&folder.0, 6), None);
}

#[test]
fn nothing_there_is_no_panic() {
    let folder = Folder::new("empty");
    folder.write("3/stat", "3 (cut");
    folder.write("4/stat", ") (");
    let sample = Reader::new(&folder.0, &folder.0, 0).read();
    assert_eq!(Sample { at: Duration::ZERO, wall: 0.0, ..sample }, Sample::default());
}

#[test]
fn a_process_of_somebody_else_counts_with_what_it_alone_has() {
    let folder = Folder::new("others");
    folder.write("8/stat", &stat(8, "theirs", [0, 0], 1));
    folder
        .write("8/status", "Name:\ttheirs\nVmSwap:\t  20 kB\nRssAnon:\t 5 kB\nRssFile:\t 90 kB\n");
    let held = Reader::new(&folder.0, &folder.0, 0).read().procs[0].held;
    assert_eq!(held, Held { ram: 5 * 1024, swapped: 20 * 1024 });
}

#[test]
fn memory_is_read_again_when_it_grows_and_now_and_then() {
    let folder = Folder::new("grows");
    let mut reader = Reader::new(&folder.0, &folder.0, 0);
    let mut look = |pages: u32, kb: u32| {
        folder.write(
            "6/stat",
            &format!("6 (it) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 5 99 {pages} 7"),
        );
        folder.write("6/smaps_rollup", &format!("Pss: {kb} kB\n"));
        reader.read().procs[0].held.ram / 1024
    };
    assert_eq!(look(1000, 10), 10);
    assert_eq!(look(1001, 11), 10, "the same but for a page");
    assert_eq!(look(1100, 12), 12, "a tenth more");
    let later: Vec<u64> = (0..=STALE).map(|_| look(1100, 13)).collect();
    assert_eq!((later[0], later.last()), (12, Some(&13)));
}
