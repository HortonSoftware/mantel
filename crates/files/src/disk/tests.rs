use super::*;
use crate::seen::By;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::sync::atomic::AtomicUsize;
use windows::Win32::Devices::DeviceAndDriverInstallation::{CM_NOTIFY_ACTION_DEVICECUSTOMEVENT, CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::WindowsAndMessaging::{GUID_IO_VOLUME_LOCK, GUID_IO_VOLUME_UNLOCK};

/// A folder of its own for each test, gone afterwards.
struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Scratch {
        let at = std::env::temp_dir().join(format!("mantel-files-disk-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        fs::create_dir_all(&at).unwrap();
        Scratch(at)
    }
    fn file(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        // Whoever watched a folder lets go of it a moment later.
        for _ in 0..50 {
            if fs::remove_dir_all(hands::exact(&self.0)).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
fn run(program: &str, args: &[&str]) {
    const NO_WINDOW: u32 = 0x0800_0000;
    assert!(std::process::Command::new(program).args(args).creation_flags(NO_WINDOW).output().unwrap().status.success(), "{program} {args:?}");
}

struct Window {
    folder: Shown,
    told: Arc<AtomicUsize>,
}
fn open_as(path: &Path, order: Order) -> Window {
    let told = Arc::new(AtomicUsize::new(0));
    let count = told.clone();
    let told_so = Arc::new(move || _ = count.fetch_add(1, Ordering::SeqCst));
    Window { folder: Shown(Open::begin(path, order, told_so, Arc::default(), FIRST)), told }
}
fn open(path: &Path) -> Window {
    open_as(path, Order::default())
}
impl Window {
    fn until(&self, what: &str, is: impl Fn(&Seen) -> bool) -> Arc<Seen> {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let seen = self.folder.seen();
            if is(&seen) {
                return seen;
            }
            assert!(Instant::now() < end, "{what}: {:?} with {} items", seen.how, seen.items.len());
            std::thread::sleep(Duration::from_millis(3));
        }
    }
    fn ready(&self) -> Arc<Seen> {
        self.until("ready", |s| s.how == How::Ready)
    }
    fn until_names(&self, names: &[&str]) -> Arc<Seen> {
        self.until(&format!("{names:?}"), |s| s.how == How::Ready && self::names(s) == names)
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        lock(&self.folder.0.watch).clone()
    }
}
fn names(seen: &Seen) -> Vec<String> {
    seen.items.iter().map(|i| i.name.to_string_lossy().into_owned()).collect()
}

#[test]
fn disk_reads_what_is_there() {
    let s = Scratch::new("reads");
    s.file("b10.txt", "12345");
    s.file("B2.txt", "");
    s.file("secret", "x");
    fs::create_dir_all(s.0.join("z/inner")).unwrap();
    let path = |name: &str| s.0.join(name).to_string_lossy().into_owned();
    run("attrib", &["+h", &path("secret")]);
    run("attrib", &["+o", &path("b10.txt")]);
    run("cmd", &["/c", "mklink", "/J", &path("a-link"), &path("z")]);
    let w = open(&s.0);
    let seen = w.until_names(&["a-link", "z", "B2.txt", "b10.txt"]);
    assert_eq!(seen.left, 1);
    let of = |n: usize| (seen.items[n].folder, seen.items[n].link, seen.items[n].away, seen.items[n].size);
    assert_eq!((0..4).map(of).collect::<Vec<_>>(), [(true, true, false, 0), (true, false, false, 0), (false, false, false, 0), (false, false, true, 5)]);
    assert!(seen.items.iter().all(|i| i.changed > 130_000_000_000_000_000));

    let reads = lock(&w.folder.0.todo).last;
    w.folder.order(Order { by: By::Size, down: true, hidden: true });
    let seen = w.until("in the other order", |s| names(s) == ["a-link", "z", "b10.txt", "secret", "B2.txt"]);
    assert!(seen.items[3].hidden && seen.version > 1 && seen.left == 0, "{seen:?}");
    assert_eq!(lock(&w.folder.0.todo).last, reads);
    // The folder that is behind a link is shown by the path of the link.
    open(&s.0.join("a-link")).until_names(&["inner"]);
}

#[test]
fn disk_shows_changes_as_they_come() {
    let s = Scratch::new("changes");
    s.file("a", "");
    let w = open(&s.0);
    let first = w.until_names(&["a"]);
    s.file("c", "");
    w.until_names(&["a", "c"]);
    s.file("b", "123");
    let seen = w.until_names(&["a", "b", "c"]);
    assert!(seen.version > first.version && first.items.len() == 1);
    s.file("a", "longer");
    w.until("the size", |s| s.items[0].size == 6);
    fs::rename(s.0.join("a"), s.0.join("d")).unwrap();
    w.until_names(&["b", "c", "d"]);
    fs::rename(s.0.join("d"), s.0.join("D")).unwrap();
    w.until_names(&["b", "c", "D"]);
    fs::create_dir(s.0.join("x")).unwrap();
    fs::remove_file(s.0.join("b")).unwrap();
    w.until_names(&["x", "c", "D"]);
    run("attrib", &["+h", &s.0.join("c").to_string_lossy()]);
    w.until_names(&["x", "D"]);
    fs::remove_dir(s.0.join("x")).unwrap();
    w.until_names(&["D"]);
    assert!(w.told.load(Ordering::SeqCst) >= 9);
    // Far more than Windows keeps for us, and in the middle of it something else.
    for n in 0..1500 {
        s.file(&format!("many {n} {}", "x".repeat(60)), "");
    }
    fs::remove_file(s.0.join("D")).unwrap();
    w.until("all of many", |s| s.items.len() == 1500 && s.items[1499].name.to_string_lossy().starts_with("many 1499 "));
}

#[test]
fn disk_is_not_in_the_way_of_deleting() {
    let s = Scratch::new("deleting");
    let folder = s.0.join("above/shown");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a"), "").unwrap();
    let w = open(&folder);
    w.until_names(&["a"]);
    let begun = Instant::now();
    fs::remove_dir_all(s.0.join("above")).unwrap();
    assert!(begun.elapsed() < Duration::from_secs(1), "{:?}", begun.elapsed());
    let seen = w.until("gone", |s| s.how == How::Failed(Why::Gone));
    assert!(seen.items.len() <= 1);
    assert!(w.watch().is_none());
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("b"), "").unwrap();
    w.folder.again();
    w.until_names(&["b"]);
    fs::write(folder.join("c"), "").unwrap();
    w.until_names(&["b", "c"]);
}

/// Whoever deletes is at the folder itself before we have answered for the file that was in it. On a busy PC that happens by itself.
#[test]
fn disk_lets_go_when_it_was_too_slow_to_answer() {
    let s = Scratch::new("too-slow");
    let folder = s.0.join("above/shown");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a"), "").unwrap();
    let w = open(&folder);
    w.until_names(&["a"]);
    w.watch().unwrap().slow.store(100, Ordering::SeqCst);
    let (say, said) = std::sync::mpsc::channel();
    let above = s.0.join("above");
    std::thread::spawn(move || say.send(fs::remove_dir_all(above)));
    let done = said.recv_timeout(Duration::from_secs(5));
    // Closed first in any case, or the deletion would hold up the end of this test as well.
    let gone = done.is_ok().then(|| w.until("gone", |s| s.how == How::Failed(Why::Gone)));
    drop(w);
    done.expect("the deletion still waits for us").unwrap();
    assert!(gone.is_some());
}

#[test]
fn disk_is_not_in_the_way_of_renaming() {
    let s = Scratch::new("renaming");
    let folder = s.0.join("above/shown");
    fs::create_dir_all(&folder).unwrap();
    let w = open(&folder);
    w.ready();
    // Again after a change, for which the oplock has to be renewed.
    fs::write(folder.join("a"), "").unwrap();
    w.until_names(&["a"]);
    std::thread::sleep(Duration::from_millis(300));
    let begun = Instant::now();
    fs::rename(s.0.join("above"), s.0.join("other")).unwrap();
    assert!(begun.elapsed() < Duration::from_secs(1), "{:?}", begun.elapsed());
    let seen = w.until("gone", |s| s.how == How::Failed(Why::Gone));
    assert_eq!(names(&seen), ["a"], "what was there still shows");
    // And the folder itself.
    let w = open(&s.0.join("other/shown"));
    w.until_names(&["a"]);
    fs::rename(s.0.join("other/shown"), s.0.join("other/else")).unwrap();
    w.until("gone", |s| s.how == How::Failed(Why::Gone));
}

/// Several changes come before the folder is looked at again, and then somebody renames the one above.
#[test]
fn disk_is_not_in_the_way_after_several_changes() {
    let s = Scratch::new("several");
    let at = |i: usize| s.0.join(format!("above {i}"));
    fs::create_dir_all(at(0).join("shown")).unwrap();
    for i in 0..10 {
        let folder = at(i).join("shown");
        let w = open(&folder);
        w.ready();
        for n in 0..3 {
            fs::write(folder.join(format!("{i} {n}")), "x").unwrap();
        }
        let begun = Instant::now();
        // Windows takes the oplock away for each change, and refuses at once in the moment until we have asked for it again. The next look
        // at the folder comes much later than this.
        while let Err(e) = fs::rename(at(i), at(i + 1)) {
            assert!(begun.elapsed() < Duration::from_millis(100), "{i}: {e}");
            println!("refused {i}");
            std::thread::yield_now();
        }
        assert!(begun.elapsed() < Duration::from_secs(1), "{i}: {:?}", begun.elapsed());
        w.until("gone", |s| s.how == How::Failed(Why::Gone));
    }
}
/// So much happens that the folder is let go of. All of it is seen in the end, and it is watched again.
#[test]
fn disk_sees_everything_after_very_many_changes() {
    let s = Scratch::new("very-many");
    let w = open(&s.0);
    w.ready();
    let all: Vec<String> = (0..400).map(|i| format!("{i:03}")).collect();
    all.iter().for_each(|n| s.file(n, ""));
    w.until_names(&all.iter().map(String::as_str).collect::<Vec<_>>());
    s.file("400", "");
    w.until("the last", |s| s.items.len() == 401);
}

#[test]
fn disk_lets_a_drive_go() {
    let s = Scratch::new("drive");
    s.file("a", "");
    let w = open(&s.0);
    w.until_names(&["a"]);
    let watch = w.watch().unwrap();
    assert!(!watch.is_far(), "a disk of this PC does not call itself one of a server");
    assert!(watch::can_ask_before_going(&watch), "Windows takes the question");
    for (go, stay) in [
        ((CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, Default::default()), (CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED, Default::default())),
        ((CM_NOTIFY_ACTION_DEVICECUSTOMEVENT, GUID_IO_VOLUME_LOCK), (CM_NOTIFY_ACTION_DEVICECUSTOMEVENT, GUID_IO_VOLUME_UNLOCK)),
    ] {
        let watch = w.watch().unwrap();
        assert!(watch.is_open());
        watch.drive_says(go.0, go.1);
        assert!(!watch.is_open(), "before the answer");
        let name = format!("b{}", go.0 .0);
        s.file(&name, "");
        std::thread::sleep(Duration::from_millis(400));
        assert!(!w.watch().unwrap().is_open(), "left alone until it is known what happens");
        watch.drive_says(stay.0, stay.1);
        w.until("what came meanwhile", |s| names(s).contains(&name));
    }
    s.file("z", "");
    w.until("watched again", |s| names(s).contains(&"z".into()));
}

#[test]
fn disk_twenty_thousand_files() {
    let s = Scratch::new("many");
    for n in 0..20_000 {
        fs::File::create(s.0.join(format!("file {n}.txt"))).unwrap();
    }
    let w = open(&s.0);
    let seen = w.ready();
    assert_eq!(seen.items.len(), 20_000);
    for (n, i) in seen.items.iter().enumerate() {
        assert_eq!(i.name.to_str(), Some(format!("file {n}.txt").as_str()));
    }
    s.file("file 7000a.txt", "");
    fs::remove_file(s.0.join("file 3.txt")).unwrap();
    let seen = w.until("one more, one less", |s| s.items.len() == 20_000 && s.items[3].name == "file 4.txt");
    assert_eq!(seen.items[7000].name, "file 7000a.txt");
    w.folder.order(Order { down: true, ..Default::default() });
    w.until("down", |s| s.items[0].name == "file 19999.txt");
}

#[test]
fn disk_shows_parts_of_a_slow_folder() {
    let parts = Arc::new(Mutex::new(vec![]));
    let (add, open) = (parts.clone(), Arc::new(Mutex::new(None::<Arc<Open>>)));
    let inside = open.clone();
    let told = Arc::new(move || {
        if let Some(open) = &*lock(&inside) {
            lock(&add).push(lock(&open.seen).clone());
        }
    });
    let mut hold = lock(&open);
    let folder = Shown(Open::begin(Path::new("C:/Windows/WinSxS"), Order::default(), told, Arc::default(), Duration::ZERO));
    *hold = Some(folder.0.clone());
    drop(hold);
    let end = Instant::now() + Duration::from_secs(20);
    while folder.seen().how != How::Ready {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(20));
    *lock(&open) = None;
    let parts = lock(&parts);
    assert!((3..60).contains(&parts.len()), "{} parts", parts.len());
    for two in parts.windows(2) {
        assert!(two[0].how == How::Reading && two[0].items.len() < two[1].items.len() && two[0].version < two[1].version);
    }
    for part in parts.iter() {
        let mut sorted = part.items.to_vec();
        order::sort(&mut sorted, Order::default());
        assert!(sorted == *part.items, "each part is in order");
    }
}

#[test]
fn disk_odd_names() {
    let s = Scratch::new("odd");
    let base = hands::exact(&s.0);
    let broken = OsString::from_wide(&[b'a' as u16, 0xD800, b'b' as u16]);
    fs::write(base.join(&broken), "1").unwrap();
    fs::write(base.join("dot."), "").unwrap();
    fs::write(base.join("space "), "").unwrap();
    fs::write(base.join("日本 é 🎈"), "").unwrap();
    let mut deep = base.join("folder.");
    for n in 0..6 {
        deep.push(format!("{n}{}", "long".repeat(15)));
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("x"), "").unwrap();
    let w = open(&s.0);
    let seen = w.ready();
    assert_eq!(seen.items.len(), 5);
    let has = |name: &OsStr| seen.items.iter().any(|i| i.name == name);
    assert!(has(&broken) && has("dot.".as_ref()) && has("space ".as_ref()) && has("日本 é 🎈".as_ref()));
    fs::remove_file(base.join(&broken)).unwrap();
    fs::remove_file(base.join("dot.")).unwrap();
    w.until("two less", |s| s.items.len() == 3);
    // As the window makes its paths: from what is shown and the name of an item.
    let deep = s.0.join(deep.strip_prefix(&base).unwrap());
    assert!(deep.as_os_str().len() > 300);
    let w = open(&deep);
    w.until_names(&["x"]);
    fs::write(hands::exact(&deep).join("y"), "").unwrap();
    w.until_names(&["x", "y"]);
}

#[test]
fn disk_says_why_not() {
    let s = Scratch::new("why");
    s.file("file", "");
    let fails = |path: &Path, why: Why| {
        open(path).until("why", |s| s.how == How::Failed(why.clone()) && s.items.is_empty() && s.version == 0);
    };
    fails(&s.0.join("not there"), Why::Gone);
    fails(&s.0.join("not/there"), Why::Gone);
    fails(&s.0.join("file"), Why::Gone);
    let closed = s.0.join("closed");
    fs::create_dir(&closed).unwrap();
    let w = open(&closed);
    w.ready();
    run("icacls", &[&closed.to_string_lossy(), "/deny", "*S-1-1-0:(RD)"]);
    fails(&closed, Why::Denied);
    w.folder.again();
    w.until("denied now", |s| s.how == How::Failed(Why::Denied));
    run("icacls", &[&closed.to_string_lossy(), "/reset"]);
    w.folder.again();
    w.ready();
    for (code, why) in [(ERROR_NOT_READY, Why::Away), (ERROR_BAD_NETPATH, Why::Away), (ERROR_LOGON_FAILURE, Why::Denied)] {
        assert_eq!(Failed(code).why(), why);
    }
    assert!(matches!(Failed(ERROR_DISK_CORRUPT).why(), Why::Other(text) if text.len() > 5));
}

#[test]
fn disk_what_is_not_on_this_pc_is_away() {
    let of = |attributes: u32, tag: u32| {
        let i = item(&WIN32_FIND_DATAW { dwFileAttributes: attributes, dwReserved0: tag, nFileSizeHigh: 1, nFileSizeLow: 2, ..Default::default() });
        (i.away, i.link, i.folder, i.size)
    };
    const CLOUD: u32 = 0x9000_601A;
    let size = (1 << 32) + 2;
    assert_eq!(of(0x0040_0000 | 0x400 | 0x200 | 0x20, CLOUD), (true, false, false, size));
    assert_eq!(of(0x0004_0000 | 0x400 | 0x10, CLOUD), (true, false, true, 0));
    assert_eq!(of(0x1000, 0), (true, false, false, size));
    assert_eq!(of(0x400 | 0x20, CLOUD), (false, false, false, size), "of a cloud, and here");
    assert_eq!(of(0x400 | 0x10, 0xA000_0003), (false, true, true, 0));
    assert_eq!(of(0x400, 0xA000_000C), (false, true, false, size));
}

#[test]
fn disk_dropping_never_waits() {
    for wait in [0, 1, 5, 20, 60] {
        let begun = Instant::now();
        let w = open(Path::new("C:/Windows/WinSxS"));
        assert!(begun.elapsed() < Duration::from_millis(50), "opening took {:?}", begun.elapsed());
        std::thread::sleep(Duration::from_millis(wait));
        let (hands, told) = (w.folder.0.hands.clone(), w.told.clone());
        let begun = Instant::now();
        drop(w);
        assert!(begun.elapsed() < Duration::from_millis(50), "dropping took {:?}", begun.elapsed());
        let end = Instant::now() + Duration::from_secs(5);
        while hands.threads() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(hands.threads(), 0);
        let last = told.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(told.load(Ordering::SeqCst), last);
    }
}

/// Processor time of this process so far.
fn busy() -> Duration {
    let mut t = [FILETIME::default(); 4];
    let [a, b, kernel, user] = &mut t;
    // SAFETY: four places of ours, and our own process.
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, kernel, user) }.unwrap();
    let of = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Duration::from_nanos((of(kernel) + of(user)) * 100)
}

/// `cargo test --release -p mantel-files disk_measure -- --ignored --nocapture`, alone, as it looks at the whole process.
#[test]
#[ignore = "measures"]
fn disk_measure() {
    let ms = |t: Duration| t.as_secs_f64() * 1000.0;
    for path in ["C:/Windows/System32", "C:/Windows/WinSxS"] {
        for round in 0..3 {
            let begun = Instant::now();
            let w = open(Path::new(path));
            let mut first = None;
            let mut shown = 0;
            let seen = loop {
                let seen = w.folder.seen();
                if !seen.items.is_empty() {
                    first.get_or_insert_with(|| (begun.elapsed(), seen.items.len()));
                }
                if seen.how == How::Ready {
                    break seen;
                }
                std::thread::sleep(Duration::from_micros(200));
            };
            let whole = begun.elapsed();
            shown += w.told.load(Ordering::SeqCst);
            let first = first.unwrap();
            println!("{path} #{round}: {} items, first {} after {:.1} ms, all after {:.1} ms, told {shown} times", seen.items.len(), first.1, ms(first.0), ms(whole));
            if round == 2 {
                let mut n = 0;
                let begun = Instant::now();
                assert!(list(&hands::exact(Path::new(path)), |_| {
                    n += 1;
                    true
                })
                .is_ok());
                println!("  only reading {n}: {:.1} ms", ms(begun.elapsed()));
                let begun = Instant::now();
                let keys = order::keys(&seen.items);
                println!("  keys: {:.1} ms", ms(begun.elapsed()));
                for by in [By::Name, By::Changed, By::Kind, By::Size] {
                    let begun = Instant::now();
                    let places = order::places(&seen.items, &keys, Order { by, down: true, hidden: true });
                    println!("  order by {by:?}: {:.1} ms", ms(begun.elapsed()));
                    assert_eq!(places.len(), seen.items.len());
                }
                let begun = Instant::now();
                println!("  find: {} in {:.1} ms", order::find(&seen.items, "microsoft 10").len(), ms(begun.elapsed()));
                let before = seen.version;
                let begun = Instant::now();
                w.folder.order(Order { by: By::Name, down: true, hidden: true });
                w.until("ordered", |s| s.version > before);
                println!("  other order, until it is seen: {:.1} ms", ms(begun.elapsed()));
            }
        }
    }
    let mut many: Vec<Item> = (0..100_000u64).map(|n| crate::order::tests::item(&format!("Picture {} of {}.jpg", n * 7919 % 100_003, n % 13), n % 50 == 0, n * 31 % 4099, n)).collect();
    let begun = Instant::now();
    let keys = order::keys(&many);
    let made = begun.elapsed();
    let places = order::places(&many, &keys, Order::default());
    println!("100,000 made-up names: keys {:.1} ms, order {:.1} ms", ms(made), ms(begun.elapsed() - made));
    many = places.iter().map(|&at| many[at as usize].clone()).collect();
    let mut rows = Rows { items: Arc::new(many), keys: places.iter().map(|&at| keys[at as usize].clone()).collect(), order: Some(Order::default()) };
    let begun = Instant::now();
    rows.patch(&HashSet::from(["Picture 5 of 1.jpg".into()]), vec![crate::order::tests::item("Picture 5 of 2.jpg", false, 1, 1)]);
    println!("  one change in them: {:.1} ms", ms(begun.elapsed()));
    drop(rows);

    let s = Scratch::new("quiet");
    s.file("a", "");
    let all: Vec<Window> = (0..5).map(|_| open(&s.0)).collect();
    all.iter().for_each(|w| drop(w.ready()));
    std::thread::sleep(Duration::from_millis(1500));
    let before = busy();
    std::thread::sleep(Duration::from_secs(5));
    println!("5 folders open and quiet for 5 s: {:.2} ms of processor time", ms(busy() - before));
    let write = || {
        let (before, begun, mut writes) = (busy(), Instant::now(), 0);
        while begun.elapsed() < Duration::from_secs(8) {
            s.file("log", &"x".repeat(writes % 1000));
            writes += 1;
            std::thread::sleep(Duration::from_millis(2));
        }
        (writes, ms(busy() - before))
    };
    let before = all[0].told.load(Ordering::SeqCst);
    let (writes, watched) = write();
    println!("{writes} writes in 8 s with the 5 folders open: {watched:.0} ms of processor time, told {} times", all[0].told.load(Ordering::SeqCst) - before);
    drop(all);
    std::thread::sleep(Duration::from_millis(500));
    assert!(watch::is_quiet(), "no thread is left");
    let (writes, alone) = write();
    println!("{writes} writes with none open: {alone:.0} ms");
}

/// Asks an address that never answers. By name only, as it goes out to the network.
#[test]
#[ignore = "asks the network"]
fn disk_a_dead_server_holds_up_nobody() {
    let begun = Instant::now();
    let dead: Vec<Window> = (0..6).map(|n| open(Path::new(&format!(r"\\192.0.2.1\share{n}")))).collect();
    assert!(begun.elapsed() < Duration::from_millis(100));
    let near = Instant::now();
    open(Path::new("C:/Windows")).ready();
    println!("C:/Windows after {:?}", near.elapsed());
    assert!(near.elapsed() < Duration::from_secs(1));
    let begun = Instant::now();
    let mut dead = dead.into_iter();
    let one = dead.next().unwrap();
    drop(dead);
    assert!(begun.elapsed() < Duration::from_millis(50));
    let begun = Instant::now();
    let end = begun + Duration::from_secs(90);
    while !matches!(one.folder.seen().how, How::Failed(_)) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("{:?} after {:?}", one.folder.seen().how, begun.elapsed());
    assert_eq!(one.folder.seen().how, How::Failed(Why::Away));
}
