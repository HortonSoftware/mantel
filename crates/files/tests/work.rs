//! Real files, changed by the real engine of Windows, in folders of their own. After each job everything that is there is looked at.
#[allow(dead_code)]
mod lab;
use lab::*;
use mantel_files::work::{Job, State, Tally, Work};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

fn copy(what: &[PathBuf], to: PathBuf) -> Job {
    Job::Copy { what: what.to_vec(), to }
}
fn moves(what: &[PathBuf], to: PathBuf) -> Job {
    Job::Move { what: what.to_vec(), to }
}
fn rename(what: PathBuf, name: &str) -> Job {
    Job::Rename { what, name: name.into() }
}
fn failed(s: State) -> String {
    match s {
        State::Failed(t) => t,
        s => panic!("{s:?}"),
    }
}

#[test]
fn work_copies() {
    if !hidden("work_copies") {
        return;
    }
    let (s, r) = (Scratch::new("work_copies"), real());
    s.make(&["a\\boat.txt=1", "a\\Harbour\\pier.txt=2", "a\\Harbour\\empty\\", "a\\zw\u{f6}lf \u{1F6A2}.txt=3", "b\\"]);
    let before = s.all();
    let what = [s.at("a\\boat.txt"), s.at("a\\Harbour"), s.at("a\\zw\u{f6}lf \u{1F6A2}.txt")];
    let now = Instant::now();
    let new: Vec<PathBuf> = what.iter().map(|p| s.at("b").join(p.file_name().unwrap())).collect();
    assert_eq!(s.run(&r, copy(&what, s.at("b"))), done(&new));
    eprintln!("a small copy took {:?}", now.elapsed());
    assert_eq!(s.under("a"), s.under("b"));
    assert_eq!(r.last().as_deref(), Some("Copy of 3 items"));
    // Back: into the bin.
    assert_eq!(undo(&r, &[]), done(&[]));
    assert_eq!((s.all(), s.bin()), (before.clone(), vec!["b\\Harbour".into(), "b\\boat.txt".into(), "b\\zw\u{f6}lf \u{1F6A2}.txt".to_string()]));
    assert_eq!(r.last(), None);

    // Beside itself.
    assert_eq!(s.run(&r, copy(&what[..2], s.at("a"))), done(&[s.at("a\\boat - Copy.txt"), s.at("a\\Harbour - Copy")]));
    assert_eq!(s.run(&r, copy(&what[..1], s.at("a"))), done(&[s.at("a\\boat - Copy (2).txt")]));
    assert_eq!(r.last().as_deref(), Some("Copy of \u{201c}boat.txt\u{201d}"));
    // Some from here and some from there.
    s.make(&["b\\sail.txt=5"]);
    assert_eq!(s.run(&r, copy(&[what[0].clone(), s.at("b\\sail.txt")], s.at("a"))), done(&[s.at("a\\boat - Copy (3).txt"), s.at("a\\sail.txt")]));
    (0..3).for_each(|_| assert_eq!(undo(&r, &[]), done(&[])));
    std::fs::remove_file(s.at("b\\sail.txt")).unwrap();
    assert_eq!(s.all(), before);
    // Windows drops a space at the beginning. What is reported is the name it really has, and also then nothing is replaced without a question.
    s.make(&["a\\ first=4"]);
    assert_eq!(s.run(&r, copy(&[s.at("a\\ first")], s.at("b"))), done(&[s.at("b\\first")]));
    let t = s.begin(&r, moves(&[s.at("a\\ first")], s.at("b")), 0);
    assert_eq!(wait(&*t, &["Cancel"]), State::Stopped(vec![]));
    assert_eq!((undo(&r, &[]), s.under("b")), (done(&[]), vec![]));
}

#[test]
fn work_moves() {
    if !hidden("work_moves") {
        return;
    }
    let (s, r) = (Scratch::new("work_moves"), real());
    s.make(&["a\\boat.txt=1", "a\\Harbour\\pier.txt=2", "a\\Harbour\\deep\\x=3", "b\\"]);
    let before = s.all();
    let what = [s.at("a\\boat.txt"), s.at("a\\Harbour")];
    assert_eq!(s.run(&r, moves(&what, s.at("b"))), done(&[s.at("b\\boat.txt"), s.at("b\\Harbour")]));
    assert_eq!(s.all(), ["a\\", "b\\", "b\\Harbour\\", "b\\Harbour\\deep\\", "b\\Harbour\\deep\\x=3", "b\\Harbour\\pier.txt=2", "b\\boat.txt=1"]);
    // What was written since moves back along.
    std::fs::write(s.at("b\\boat.txt"), "1").unwrap();
    assert_eq!(undo(&r, &[]), done(&[s.at("a\\Harbour"), s.at("a\\boat.txt")]));
    assert_eq!(s.all(), before);

    // Onto its own place, by whatever name, and into itself.
    assert_eq!(s.run(&r, moves(&what, s.at("a"))), done(&[]));
    assert_eq!(s.run(&r, moves(&what, s.at("A"))), done(&[]));
    junction(&s.at("way"), &s.at("a"));
    assert_eq!(s.run(&r, moves(&what, s.at("way"))), done(&[]));
    junction(&s.at("in"), &s.at("a\\Harbour\\deep"));
    for to in ["a\\Harbour", "a\\Harbour\\deep", "way\\Harbour\\deep", "in"] {
        for job in [moves(&what[1..], s.at(to)), copy(&what[1..], s.at(to))] {
            assert_eq!(failed(s.run(&r, job)), "\u{201c}Harbour\u{201d} cannot go into itself.", "{to}");
        }
    }
    std::fs::remove_dir(s.at("way")).unwrap();
    std::fs::remove_dir(s.at("in")).unwrap();
    assert_eq!((s.all(), r.last()), (before.clone(), None));

    // Not all of them are there, so nothing is begun.
    assert_eq!(failed(s.run(&r, moves(&[what[0].clone(), s.at("a\\none")], s.at("b")))), "\u{201c}none\u{201d} is not there any more.");
    assert_eq!(failed(s.run(&r, moves(&[what[0].join("")], s.at("b")))), "\u{201c}boat.txt\u{201d} is no folder any more.");
    assert_eq!(failed(s.run(&r, moves(&what, s.at("gone")))), "The folder \u{201c}gone\u{201d} is not there any more.");
    assert_eq!(failed(s.run(&r, moves(&what[1..], s.at("a\\boat.txt")))), "\u{201c}boat.txt\u{201d} is no folder.");
    assert_eq!(s.all(), before);
}

#[test]
fn work_asks_before_it_replaces() {
    if !hidden("work_asks_before_it_replaces") {
        return;
    }
    let (s, r, w) = (Scratch::new("work_asks_before_it_replaces"), real(), owner());
    s.make(&["a\\x.txt=new", "a\\y.txt=y", "a\\H\\p.txt=new p", "a\\H\\q.txt=q", "b\\x.txt=old", "b\\H\\p.txt=old p", "b\\H\\r.txt=r"]);
    let before = s.all();
    let go = |job: Job, answers: &[&str]| wait(&*s.begin(&r, job, w), answers);
    let (xy, h) = ([s.at("a\\x.txt"), s.at("a\\y.txt")], [s.at("a\\H")]);
    let (a, b) = (s.under("a"), s.under("b"));
    let with = |now: &[&str]| now.iter().map(|n| n.to_string()).collect::<Vec<_>>();

    // Not after all. What is done stays and can be taken back.
    assert_eq!(go(copy(&xy, s.at("b")), &["Cancel"]), State::Stopped(vec![s.at("b\\y.txt")]));
    assert_eq!(r.last().as_deref(), Some("Copy of \u{201c}y.txt\u{201d}"));
    assert_eq!((undo(&r, &[]), s.all()), (done(&[]), before.clone()));
    // Both.
    assert_eq!(go(copy(&xy[..1], s.at("b")), &["Copy, but"]), done(&[s.at("b\\x (2).txt")]));
    assert_eq!((undo(&r, &[]), s.all()), (done(&[]), before.clone()));
    // In place of the other one, which nobody can bring back. So there is no undo.
    assert_eq!(go(copy(&xy[..1], s.at("b")), &["Copy and Replace"]), done(&[s.at("b\\x.txt")]));
    assert_eq!((s.under("a"), s.under("b"), r.last()), (a.clone(), with(&["H\\", "H\\p.txt=old p", "H\\r.txt=r", "x.txt=new"]), None));
    s.make(&["b\\x.txt=old"]);

    // Two folders become one. Only what came into it goes again.
    assert_eq!(go(copy(&h, s.at("b")), &["Yes", "Copy and Replace"]), done(&[]));
    assert_eq!((s.under("a"), s.under("b")), (a.clone(), with(&["H\\", "H\\p.txt=new p", "H\\q.txt=q", "H\\r.txt=r", "x.txt=old"])));
    assert_eq!(failed(undo(&r, &[])), "\u{201c}p.txt\u{201d} has replaced another one, so it was left.");
    assert_eq!((s.under("a"), s.under("b")), (a.clone(), with(&["H\\", "H\\p.txt=new p", "H\\r.txt=r", "x.txt=old"])));
    s.make(&["b\\H\\p.txt=old p"]);
    assert_eq!(s.under("b"), b);

    // Moved, and one of them stays.
    assert_eq!(go(moves(&h, s.at("b")), &["Yes", "Don't"]), done(&[]));
    assert_eq!(s.under("a"), with(&["H\\", "H\\p.txt=new p", "x.txt=new", "y.txt=y"]));
    assert_eq!(s.under("b"), with(&["H\\", "H\\p.txt=old p", "H\\q.txt=q", "H\\r.txt=r", "x.txt=old"]));
    assert_eq!((undo(&r, &[]), s.all()), (done(&[s.at("a\\H\\q.txt")]), before.clone()));
    // Moved in place of the other one: ours comes back, also if its folder is gone.
    assert_eq!(go(moves(&h, s.at("b")), &["Yes", "Move and Replace"]), done(&[]));
    assert_eq!(s.under("a"), with(&["x.txt=new", "y.txt=y"]));
    assert!(matches!(undo(&r, &[]), State::Done(n) if n.len() == 2));
    assert_eq!((s.under("a"), s.under("b"), r.last()), (a, with(&["H\\", "H\\r.txt=r", "x.txt=old"]), None));
}

#[test]
fn work_renames() {
    if !hidden("work_renames") {
        return;
    }
    let (s, r) = (Scratch::new("work_renames"), real());
    s.make(&["boat.txt=1", "taken.txt=2", "Harbour\\pier.txt=3"]);
    let before = s.all();
    let go = |from: &str, to: &str| s.run(&r, rename(s.at(from), to));
    // The ending goes, comes and changes as it is written.
    for to in ["Boat.txt", "boat", "boat.md", "boat.txt.txt", "zw\u{f6}lf \u{1F6A2}", ".boat"] {
        assert_eq!(go("boat.txt", to), done(&[s.at(to)]));
        assert!(s.all().contains(&format!("{to}=1")), "{to}: {:?}", s.all());
        assert_eq!(r.last().as_deref(), Some("Rename of \u{201c}boat.txt\u{201d}"));
        assert_eq!(undo(&r, &[]), done(&[s.at("boat.txt")]));
        assert_eq!(s.all(), before);
    }
    assert_eq!(go("Harbour", "harbour"), done(&[s.at("harbour")]));
    assert_eq!(go("harbour", "Port"), done(&[s.at("Port")]));
    assert_eq!((undo(&r, &[]), undo(&r, &[])), (done(&[s.at("harbour")]), done(&[s.at("Harbour")])));
    assert_eq!(go("boat.txt", "boat.txt"), done(&[]));
    assert_eq!(failed(go("boat.txt", "TAKEN.txt")), "There is already another \u{201c}TAKEN.txt\u{201d} here.");
    assert_eq!(failed(go("boat.txt", "Harbour")), "There is already another \u{201c}Harbour\u{201d} here.");
    for no in ["", "a.", "a ", " a", "a?b", "..\\x", "x\\y", "nul.txt"] {
        failed(go("boat.txt", no));
    }
    assert_eq!((s.all(), r.last()), (before, None));
    s.make(&[" pier=4"]);
    assert_eq!(failed(go(" pier", "pier")), "Windows takes \u{201c} pier\u{201d} and \u{201c}pier\u{201d} for the same name. Give it another one first.");
    assert_eq!(go(" pier", "quay"), done(&[s.at("quay")]));
    assert_eq!(undo(&r, &[]), done(&[s.at(" pier")]));
    std::fs::remove_file(s.at(" pier")).unwrap();
    // Somebody else has taken the old name since.
    assert_eq!(go("boat.txt", "ship.txt"), done(&[s.at("ship.txt")]));
    s.make(&["boat.txt=other"]);
    assert_eq!(failed(undo(&r, &[])), "There is already another \u{201c}boat.txt\u{201d} here.");
    assert_eq!(s.all(), ["Harbour\\", "Harbour\\pier.txt=3", "boat.txt=other", "ship.txt=1", "taken.txt=2"]);
    // That can change, so it can be tried again, and it is still the last thing.
    let n = r.which();
    assert_eq!(r.last().as_deref(), Some("Rename of \u{201c}boat.txt\u{201d}"));
    failed(undo(&r, &[]));
    assert_eq!(r.which(), n);
    std::fs::remove_file(s.at("boat.txt")).unwrap();
    assert_eq!((undo(&r, &[]), s.all(), r.last()), (done(&[s.at("boat.txt")]), ["Harbour\\", "Harbour\\pier.txt=3", "boat.txt=1", "taken.txt=2"].map(String::from).to_vec(), None));
}

#[test]
fn work_makes_folders() {
    if !hidden("work_makes_folders") {
        return;
    }
    let (s, r) = (Scratch::new("work_makes_folders"), real());
    let make = |name: &str| s.run(&r, Job::Folder { inside: s.at(""), name: name.into() });
    assert_eq!(make("New folder"), done(&[s.at("New folder")]));
    assert_eq!(make("New folder"), done(&[s.at("New folder (2)")]));
    assert_eq!(make("New folder"), done(&[s.at("New folder (3)")]));
    assert_eq!(r.last().as_deref(), Some("New folder \u{201c}New folder (3)\u{201d}"));
    failed(make("a:b"));
    let n = r.which();
    assert_eq!(undo(&r, &[]), done(&[]));
    std::fs::remove_dir(s.at("New folder (2)")).unwrap();
    assert_eq!(failed(undo(&r, &[])), "\u{201c}New folder (2)\u{201d} is not there any more.");
    assert!(r.which().is_some() && r.which() < n, "what is gone for good is not in the way of what was before it");
    // There is something in it, and that was nobody's undo.
    s.make(&["New folder\\x=1"]);
    assert_eq!(failed(undo(&r, &[])), "\u{201c}New folder\u{201d} has something in it by now, so it was left.");
    assert_eq!((s.all(), s.bin(), r.last()), (vec!["New folder\\".into(), "New folder\\x=1".to_string()], vec![], None));
}

#[test]
fn work_deletes() {
    if !hidden("work_deletes") {
        return;
    }
    let (s, r) = (Scratch::new("work_deletes"), real());
    s.make(&["boat.txt=1", "Harbour\\pier.txt=2", "Harbour\\deep\\x=3", "page.htm=4", "page_files\\p.png=5", "far\\kept=6"]);
    junction(&s.at("way"), &s.at("far"));
    junction(&s.at("Harbour\\way"), &s.at("far"));
    let before = s.all();
    // A page of the web goes alone, and what is within another one only once.
    let what = [s.at("boat.txt"), s.at("Harbour"), s.at("Harbour\\pier.txt"), s.at("page.htm"), s.at("way")];
    assert_eq!(s.run(&r, Job::Recycle(what.to_vec())), done(&[]));
    assert_eq!(s.all(), ["far\\", "far\\kept=6", "page_files\\", "page_files\\p.png=5"]);
    assert_eq!((s.bin().len(), r.last().as_deref()), (4, Some("Delete of 4 items")));
    // Back, each to its place, and nothing of it is left in the bin.
    assert!(matches!(undo(&r, &[]), State::Done(n) if n.len() == 4));
    assert_eq!((s.all(), s.bin()), (before.clone(), vec![]));

    // The folder it was in is gone, too, and its name is taken.
    assert_eq!(s.run(&r, Job::Recycle(vec![s.at("Harbour\\deep\\x")])), done(&[]));
    std::fs::remove_dir(s.at("Harbour\\deep")).unwrap();
    assert_eq!(undo(&r, &[]), done(&[s.at("Harbour\\deep\\x")]));
    assert_eq!((s.all(), s.bin()), (before.clone(), vec![]));
    assert_eq!(s.run(&r, Job::Recycle(vec![s.at("boat.txt")])), done(&[]));
    s.make(&["boat.txt=other"]);
    assert_eq!(failed(undo(&r, &[])), "There is already another \u{201c}boat.txt\u{201d} here.");
    assert_eq!(s.bin(), ["boat.txt"]);
    assert!(s.all().contains(&"boat.txt=other".into()));

    // For good. What is behind a link stays, also from within a folder.
    assert_eq!(s.run(&r, Job::Erase(vec![s.at("way"), s.at("Harbour"), s.at("boat.txt")])), done(&[]));
    assert_eq!(s.all(), ["far\\", "far\\kept=6", "page.htm=4", "page_files\\", "page_files\\p.png=5"]);
    assert_eq!((s.bin(), r.last().as_deref()), (vec!["boat.txt".to_string()], Some("Delete of \u{201c}boat.txt\u{201d}")));
}

#[test]
fn work_says_how_much_was_done() {
    if !hidden("work_says_how_much_was_done") {
        return;
    }
    let (s, r) = (Scratch::new("work_says_how_much_was_done"), real());
    s.make(&["a\\x.txt=new", "a\\y.txt=y", "a\\H\\p=new p", "a\\H\\q=q", "b\\x.txt=old", "b\\H\\p=old p"]);
    let go = |job: Job, answers: &[&str]| {
        let t = s.begin(&r, job, 0);
        assert!(matches!(wait(&*t, answers), State::Done(_)));
        t.tally().unwrap()
    };
    let back = || {
        let t = r.undo(None, 0, std::sync::Arc::new(|| {})).unwrap();
        // One after the other: until this is over there is nothing else to take back.
        assert!(r.last().is_none() && r.which().is_none() && r.undo(None, 0, std::sync::Arc::new(|| {})).is_none());
        wait(&*t, &[]);
        t.tally().unwrap()
    };
    let of = |done, of, over| Tally { done, of, over };
    let xy = [s.at("a\\x.txt"), s.at("a\\y.txt")];
    assert_eq!(go(copy(&xy, s.at("b")), &["Don't"]), of(1, 2, 0));
    assert_eq!(back(), of(1, 1, 0));
    assert_eq!(go(moves(&xy[..1], s.at("b")), &["Don't"]), of(0, 1, 0));
    assert_eq!(r.last(), None);
    // Of a folder only a part went.
    assert_eq!(go(moves(&[s.at("a\\H")], s.at("b")), &["Yes", "Don't"]), of(0, 1, 0));
    assert_eq!(back(), of(1, 1, 0));
    // The other one is gone for good, and that is known.
    assert_eq!(go(moves(&xy, s.at("b")), &["Move and Replace"]), of(2, 2, 0));
    assert_eq!(back(), of(2, 2, 1));
    assert_eq!(go(Job::Recycle(xy.to_vec()), &[]), of(2, 2, 0));
    assert_eq!(back(), of(2, 2, 0));
    assert_eq!(go(rename(xy[1].clone(), "y.txt"), &[]), of(1, 1, 0));
    assert_eq!(go(Job::Folder { inside: s.at("a"), name: "New".into() }, &[]), of(1, 1, 0));
    assert_eq!(go(Job::Erase([&xy[..], &[s.at("a\\H")]].concat()), &[]), of(3, 3, 0));
}

/// While somebody reads the question, another program puts a file of the same name in its place.
#[test]
fn work_is_done_with_the_file_that_was_asked_about() {
    if !hidden("work_is_done_with_the_file_that_was_asked_about") {
        return;
    }
    let (s, r) = (Scratch::new("work_is_done_with_the_file_that_was_asked_about"), real());
    s.make(&["a\\x.txt=mine", "a\\y.txt=2", "b\\x.txt=old", "else\\"]);
    let (x, y) = (s.at("a\\x.txt"), s.at("a\\y.txt"));
    let swap = || {
        std::fs::rename(&x, s.at("else\\x.txt")).unwrap();
        s.make(&["a\\x.txt=another"]);
    };
    let both = [y.clone(), x.clone()];
    r.remember(&both);
    std::thread::sleep(Duration::from_millis(200));
    swap();
    let all = s.all();
    assert_eq!(failed(s.run(&r, Job::Erase(both.to_vec()))), "\u{201c}x.txt\u{201d} is another one by now, so nothing was done with it.");
    assert_eq!(s.all(), all, "nor with the other");
    // The question of Windows, in the middle of its work.
    let t = s.begin(&r, moves(std::slice::from_ref(&x), s.at("b")), 0);
    let end = Instant::now() + Duration::from_secs(30);
    let q = loop {
        if let Some(q) = question() {
            break q;
        }
        assert!(Instant::now() < end && matches!(t.state(), State::Going(_)), "{:?}", t.state());
    };
    std::fs::rename(&x, s.at("else\\second")).unwrap();
    s.make(&["a\\x.txt=a third"]);
    q.answer("Move and Replace");
    let says = failed(wait(&*t, &[]));
    assert!(says.contains("another one"), "{says}");
    // Whichever way it went, the third one is not lost.
    if s.under("a") != ["x.txt=a third", "y.txt=2"] {
        assert_eq!(says, "\u{201c}x.txt\u{201d} was another one by the time it was done. It can be taken back.");
        assert_eq!(undo(&r, &[]), done(&[x]));
    }
    assert_eq!((s.under("a"), s.under("else")), (vec!["x.txt=a third".into(), "y.txt=2".to_string()], vec!["second=another".into(), "x.txt=mine".to_string()]));
    // Asked about and still the same.
    r.remember(&both);
    assert_eq!((s.run(&r, Job::Erase(both.to_vec())), s.under("a")), (done(&[]), vec![]));
}

#[test]
fn work_leaves_what_has_changed() {
    if !hidden("work_leaves_what_has_changed") {
        return;
    }
    let (s, r) = (Scratch::new("work_leaves_what_has_changed"), real());
    s.make(&["a\\one=1", "a\\two=2", "a\\H\\x=3", "b\\"]);
    let what = [s.at("a\\one"), s.at("a\\two"), s.at("a\\H")];
    assert!(matches!(s.run(&r, copy(&what, s.at("b"))), State::Done(_)));
    // Another size, and another time deep in a folder.
    s.make(&["b\\one=1 and more"]);
    std::fs::File::options().write(true).open(s.at("b\\H\\x")).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(600)).unwrap();
    assert_eq!(failed(undo(&r, &[])), "\u{201c}H\u{201d} has changed since, so it was left as it is. 1 more could not be taken back either.");
    assert_eq!((s.under("b"), s.bin(), r.last()), (vec!["H\\".into(), "H\\x=3".into(), "one=1 and more".to_string()], vec!["b\\two".to_string()], None));
    // Another file of that name.
    assert!(matches!(s.run(&r, moves(&what[1..2], s.at("b"))), State::Done(_)));
    std::fs::rename(s.at("b\\two"), s.at("b\\three")).unwrap();
    s.make(&["b\\two=2"]);
    assert_eq!(failed(undo(&r, &[])), "\u{201c}two\u{201d} is another one by now, so it was left alone.");
    assert_eq!((s.under("a"), s.at("b\\two").exists()), (vec!["H\\".into(), "H\\x=3".into(), "one=1".to_string()], true));
}

/// Full of nothing, so it takes no room and still some time.
fn large(p: &Path, megabytes: u64) {
    use std::os::windows::io::AsRawHandle;
    let f = std::fs::File::create(p).unwrap();
    // SAFETY: an open file, and nothing is handed over.
    unsafe {
        windows::Win32::System::IO::DeviceIoControl(windows::Win32::Foundation::HANDLE(f.as_raw_handle()), windows::Win32::System::Ioctl::FSCTL_SET_SPARSE, None, 0, None, 0, None, None).unwrap();
    }
    f.set_len(megabytes << 20).unwrap();
}
#[test]
fn work_stops_in_the_middle() {
    if !hidden("work_stops_in_the_middle") {
        return;
    }
    let (s, r) = (Scratch::new("work_stops_in_the_middle"), real());
    s.make(&["a\\H\\1=1", "b\\"]);
    large(&s.at("a\\H\\2.bin"), 6 << 10);
    s.make(&["a\\H\\3=3"]);
    let before = s.all();
    let t = s.begin(&r, copy(&[s.at("a\\H")], s.at("b")), owner());
    let end = Instant::now() + Duration::from_secs(20);
    while !matches!(t.state(), State::Going(Some(n)) if n > 20) {
        assert!(Instant::now() < end && matches!(t.state(), State::Going(_)), "{:?}", t.state());
        std::thread::sleep(Duration::from_millis(5));
    }
    let now = Instant::now();
    // Another one at the same time.
    assert_eq!(s.run(&r, copy(&[s.at("a\\H\\1")], s.at("b"))), done(&[s.at("b\\1")]));
    assert!(matches!(t.state(), State::Going(_)), "it was to be at the same time");
    eprintln!("the other one took {:?}", now.elapsed());
    t.stop();
    let now = Instant::now();
    assert!(matches!(wait(&*t, &[]), State::Stopped(_)));
    eprintln!("stopped after {:?}", now.elapsed());
    // What was complete stays, and nothing half done.
    assert_eq!(s.under("b"), ["1=1", "H\\", "H\\1=1"]);
    assert_eq!((undo(&r, &[]), s.under("b")), (done(&[]), vec!["1=1".to_string()]));
    assert_eq!((undo(&r, &[]), s.all(), r.last()), (done(&[]), before, None));
}

#[test]
fn work_that_cannot_be() {
    if !hidden("work_that_cannot_be") {
        return;
    }
    let (s, r, w) = (Scratch::new("work_that_cannot_be"), real(), owner());
    s.make(&["a\\used=1", "a\\free=2", "a\\fixed=3", "b\\"]);
    let go = |job: Job, answers: &[&str]| wait(&*s.begin(&r, job, w), answers);
    use std::os::windows::fs::OpenOptionsExt;
    let hold = std::fs::OpenOptions::new().read(true).share_mode(1).open(s.at("a\\used")).unwrap();
    // The others are done all the same.
    assert_eq!(go(moves(&[s.at("a\\used"), s.at("a\\free")], s.at("b")), &["Skip"]), done(&[s.at("b\\free")]));
    assert_eq!((s.all(), r.last().as_deref()), (vec!["a\\".into(), "a\\fixed=3".into(), "a\\used=1".into(), "b\\".into(), "b\\free=2".to_string()], Some("Move of \u{201c}free\u{201d}")));
    let before = s.all();
    for job in [Job::Recycle(vec![s.at("a\\used")]), Job::Erase(vec![s.at("a\\used")]), rename(s.at("a\\used"), "x")] {
        assert_eq!(go(job, &["Cancel"]), State::Stopped(vec![]));
    }
    assert_eq!((s.all(), s.bin()), (before.clone(), vec![]));
    drop(hold);
    let mut p = std::fs::metadata(s.at("a\\fixed")).unwrap().permissions();
    p.set_readonly(true);
    std::fs::set_permissions(s.at("a\\fixed"), p).unwrap();
    assert_eq!(go(copy(&[s.at("a\\fixed")], s.at("b")), &[]), done(&[s.at("b\\fixed")]));
    assert_eq!(go(rename(s.at("a\\fixed"), "firm"), &[]), done(&[s.at("a\\firm")]));
    assert_eq!(go(Job::Recycle(vec![s.at("a\\firm")]), &[]), done(&[]));
    assert_eq!((s.all(), s.bin()), (vec!["a\\".into(), "a\\used=1".into(), "b\\".into(), "b\\fixed=3".into(), "b\\free=2".to_string()], vec!["a\\firm".to_string()]));
    assert_eq!((undo(&r, &[]), undo(&r, &[]), undo(&r, &[])), (done(&[s.at("a\\firm")]), done(&[s.at("a\\fixed")]), done(&[])));
    assert_eq!(s.all(), before);
    assert_eq!(go(Job::Erase(vec![s.at("a\\fixed")]), &[]), done(&[]));
    assert!(!s.at("a\\fixed").exists());
}

#[test]
fn work_on_odd_paths() {
    if !hidden("work_on_odd_paths") {
        return;
    }
    let (s, r) = (Scratch::new("work_on_odd_paths"), real());
    s.make(&["boat=right", "boat.=other", "boat =third", "b\\"]);
    let before = s.all();
    for job in [
        Job::Recycle(vec![s.at("boat.")]),
        Job::Erase(vec![s.at("boat ")]),
        rename(s.at("boat."), "x"),
        moves(&[exact(&s.at("boat."))], s.at("b")),
        copy(&[s.at("boat ")], s.at("b")),
        Job::Erase(vec![s.at("boat:x")]),
    ] {
        failed(s.run(&r, job));
    }
    assert_eq!((s.all(), r.last()), (before, None));
    let long = "a name that is quite long and goes on for a while, so that the path is soon longer than it may be";
    let deep = format!("{long}\\{long}\\{long}");
    s.make(&[&format!("{deep}\\far down=1"), &format!("{deep}\\H\\x=2")]);
    let deep = s.at(&deep);
    assert!(deep.as_os_str().len() > 300);
    assert_eq!(s.run(&r, copy(&[deep.join("far down"), deep.join("H")], s.at("b"))), done(&[s.at("b\\far down"), s.at("b\\H")]));
    assert_eq!(s.run(&r, moves(&[s.at("b\\far down")], deep.join("H"))), done(&[deep.join("H\\far down")]));
    assert_eq!(s.run(&r, rename(deep.join("H\\far down"), "farther")), done(&[deep.join("H\\farther")]));
    assert_eq!((undo(&r, &[]), undo(&r, &[]), undo(&r, &[])), (done(&[deep.join("H\\far down")]), done(&[s.at("b\\far down")]), done(&[])));
    assert_eq!(s.under("b"), [] as [String; 0]);
    // The bin does not take a path as long as this. It is asked about, and the other one goes there.
    let t = s.begin(&r, Job::Recycle(vec![deep.join("far down")]), 0);
    assert_eq!(wait(&*t, &["No"]), State::Stopped(vec![]));
    assert!(exact(&deep.join("far down")).exists());
    let t = s.begin(&r, Job::Recycle(vec![deep.join("far down"), s.at("boat")]), 0);
    assert_eq!(wait(&*t, &["Yes"]), done(&[]));
    assert_eq!((exact(&deep.join("far down")).exists(), s.bin()), (false, vec!["b\\H".into(), "b\\far down".into(), "boat".to_string()]));
    assert_eq!((undo(&r, &[]), s.bin().len()), (done(&[s.at("boat")]), 2));
    // Neither does it take a folder with such a path in it. Windows asks about that itself.
    let all = s.all();
    let t = s.begin(&r, Job::Recycle(vec![s.at(long)]), 0);
    assert_eq!(wait(&*t, &["No"]), State::Stopped(vec![]));
    assert_eq!((s.all(), s.bin().len()), (all, 2));
    // After a yes it is gone, and only that.
    s.make(&["beside=5"]);
    let t = s.begin(&r, Job::Recycle(vec![s.at(long), s.at("beside")]), 0);
    assert_eq!(wait(&*t, &["Yes"]), done(&[]));
    assert_eq!((s.at(long).exists(), s.at("beside").exists(), s.bin().len(), t.tally().unwrap().done), (false, false, 3, 2));
    assert_eq!(undo(&r, &[]), done(&[s.at("beside")]));

    // A name that is no text at all: half of a pair.
    use std::os::windows::ffi::OsStringExt;
    let half = s.0.join(std::ffi::OsString::from_wide(&[0xd83d, 97]));
    std::fs::write(&half, "half").unwrap();
    let all = s.all();
    let there = s.at("b").join(half.file_name().unwrap());
    assert_eq!(s.run(&r, moves(&[half.clone()], s.at("b"))), done(&[there.clone()]));
    assert_eq!(s.run(&r, rename(there.clone(), "whole")), done(&[s.at("b\\whole")]));
    assert_eq!((undo(&r, &[]), undo(&r, &[])), (done(&[there]), done(&[half.clone()])));
    assert_eq!(s.run(&r, Job::Recycle(vec![half.clone()])), done(&[]));
    assert_eq!((undo(&r, &[]), s.all()), (done(&[half]), all));
}

#[test]
fn work_without_a_bin() {
    if !hidden("work_without_a_bin") {
        return;
    }
    let (s, r) = (Scratch::new("work_without_a_bin"), real());
    s.make(&["x=1", "H\\y=2", "H\\z=3", "b\\"]);
    let before = s.all();
    let go = |job: Job, answers: &[&str]| wait(&*s.begin(&r, job, 0), answers);
    // Always more than fits in, so that nothing of the person is pushed out of it.
    let room = mantel_files::work::bin::room(&s.at("x")).expect("the drive of the test has a bin");
    large(&s.at("huge"), (room >> 20) + 1024);
    let with = s.all();
    assert_eq!(go(Job::Recycle(vec![s.at("huge"), s.at("x")]), &["No"]), State::Stopped(vec![]));
    assert_eq!((s.at("huge").exists(), s.bin()), (true, vec!["x".to_string()]));
    assert_eq!((undo(&r, &[]), s.all()), (done(&[s.at("x")]), with));
    // "Yes" deletes it for good, and the bin has only the other one.
    assert_eq!(go(Job::Recycle(vec![s.at("huge"), s.at("x")]), &["Yes"]), done(&[]));
    assert_eq!((s.at("huge").exists(), s.bin()), (false, vec!["x".to_string()]));
    assert_eq!((undo(&r, &[]), s.all()), (done(&[s.at("x")]), before.clone()));
    large(&s.at("half"), (room >> 21) + 1024);
    large(&s.at("half too"), (room >> 21) + 1024);
    let with = s.all();
    assert_eq!(failed(go(Job::Recycle(vec![s.at("half"), s.at("half too")]), &[])), "Together they are too large for the Recycle Bin, so nothing was deleted. Delete fewer at once, or for good.");
    assert_eq!((s.all(), s.bin()), (with, vec![]));
    for n in ["half", "half too"] {
        std::fs::remove_file(s.at(n)).unwrap();
    }

    // Another computer, which is this one by another name.
    let far = |n: &str| PathBuf::from(s.at(n).to_str().unwrap().replace("C:\\", r"\\localhost\C$\"));
    assert_eq!(go(Job::Recycle(vec![far("x"), far("H")]), &["No"]), State::Stopped(vec![]));
    assert_eq!(s.all(), before);
    assert_eq!(go(Job::Recycle(vec![far("x")]), &["Yes"]), done(&[]));
    assert_eq!((s.all(), s.bin(), r.last()), (before[..4].to_vec(), vec![], None));
    let before = s.all();
    assert_eq!(go(moves(&[s.at("H")], far("b")), &[]), done(&[far("b\\H")]));
    assert_eq!(s.all(), ["b\\", "b\\H\\", "b\\H\\y=2", "b\\H\\z=3"]);
    assert_eq!((undo(&r, &[]), s.all()), (done(&[s.at("H")]), before.clone()));
    assert_eq!(go(copy(&[far("H")], s.at("b")), &[]), done(&[s.at("b\\H")]));
    assert_eq!((undo(&r, &[]), s.all()), (done(&[]), before.clone()));
    // To take a copy back is no reason to delete it for good.
    assert_eq!(go(copy(&[s.at("H")], far("b")), &[]), done(&[far("b\\H")]));
    assert_eq!(failed(undo(&r, &[])), "\u{201c}H\u{201d} does not go into the Recycle Bin from here, so it was left.");
    assert_eq!((s.under("b"), r.last()), (vec!["H\\".into(), "H\\y=2".into(), "H\\z=3".to_string()], None));
    std::fs::remove_dir_all(s.at("b\\H")).unwrap();
    // By another name it is still itself, and still there.
    assert_eq!(failed(go(moves(&[s.at("H")], far("H")), &[])), "\u{201c}H\u{201d} cannot go into itself.");
    assert_eq!(go(moves(&[s.at("H")], far("")), &[]), done(&[]));
    assert_eq!(s.all(), before);

    // From one drive to another a folder is copied and then deleted. What is behind a link in it stays where it is.
    s.make(&["kept\\k=9"]);
    junction(&s.at("H\\way"), &s.at("kept"));
    assert_eq!(go(moves(&[s.at("H")], far("b")), &[]), done(&[far("b\\H")]));
    assert_eq!(s.all(), ["b\\", "b\\H\\", "b\\H\\way\\", "b\\H\\y=2", "b\\H\\z=3", "kept\\", "kept\\k=9"]);
}

#[test]
fn work_without_rights() {
    if !hidden("work_without_rights") {
        return;
    }
    let (s, r, w) = (Scratch::new("work_without_rights"), real(), owner());
    s.make(&["closed\\x=1", "y=2"]);
    let rights = |a: &[&str]| assert!(std::process::Command::new("icacls").arg(s.at("closed")).args(a).stdout(std::process::Stdio::null()).status().unwrap().success());
    rights(&["/deny", "*S-1-1-0:(OI)(CI)(DE,DC,WD,AD)"]);
    let before = s.all();
    let go = |job: Job, answers: &[&str]| wait(&*s.begin(&r, job, w), answers);
    for job in [copy(&[s.at("y")], s.at("closed")), rename(s.at("closed\\x"), "z"), Job::Folder { inside: s.at("closed"), name: "n".into() }] {
        assert_eq!(go(job, &["Cancel"]), State::Stopped(vec![]));
        assert_eq!((s.all(), r.last()), (before.clone(), None));
    }
    assert_eq!(go(Job::Recycle(vec![s.at("closed\\x"), s.at("y")]), &["Skip"]), done(&[]));
    assert_eq!((s.all(), s.bin()), (vec!["closed\\".into(), "closed\\x=1".to_string()], vec!["y".to_string()]));
    assert_eq!((undo(&r, &[]), s.all()), (done(&[s.at("y")]), before));
    rights(&["/reset", "/t"]);
}

#[test]
fn work_that_crashes_is_told() {
    if !hidden("work_that_crashes_is_told") {
        return;
    }
    let (s, r) = (Scratch::new("work_that_crashes_is_told"), real_but("crash"));
    s.make(&["a\\1=1", "a\\2.crash=2", "a\\3=3", "b\\"]);
    let before = s.all();
    assert_eq!(failed(s.run(&r, moves(&[s.at("a\\1"), s.at("a\\2.crash"), s.at("a\\3")], s.at("b")))), "Windows stopped in the middle of it. What was done until then stays.");
    assert_eq!((s.under("a"), s.under("b")), (vec!["2.crash=2".into(), "3=3".into()], vec!["1=1".to_string()]));
    assert_eq!(undo(&r, &[]), done(&[s.at("a\\1")]));
    assert_eq!(s.all(), before);
}

/// The window closes in the middle of it, first without and then with a question.
#[test]
fn work_goes_on_without_its_window() {
    if !hidden("work_goes_on_without_its_window") {
        return;
    }
    let (s, r) = (Scratch::new("work_goes_on_without_its_window"), real_but("slow"));
    s.make(&["a\\x=1", "b\\"]);
    large(&s.at("a\\y"), 20);
    let w = owner();
    let t = s.begin(&r, copy(&[s.at("a\\y")], s.at("b")), w);
    let now = Instant::now();
    let mut seen = None;
    while matches!(t.state(), State::Going(_)) {
        if seen.is_none() && windows_here().iter().any(|w| progress(&w.2)) {
            seen = Some(now.elapsed());
            close(w);
        }
        std::thread::sleep(Duration::from_millis(20));
        assert!(now.elapsed() < Duration::from_secs(60), "{:?} {:?}", t.state(), windows_here());
    }
    eprintln!("Windows showed how far it is after {seen:?}");
    assert!(seen.is_some_and(|s| s > Duration::from_millis(500)), "only for a long one: {seen:?}");
    assert_eq!((t.state(), s.under("b")), (done(&[s.at("b\\y")]), vec![format!("y:{}", 20 << 20)]));
    s.make(&["b\\x=old"]);
    let w = owner();
    let t = s.begin(&r, copy(&[s.at("a\\x")], s.at("b")), w);
    let end = Instant::now() + Duration::from_secs(20);
    while question().is_none() {
        assert!(Instant::now() < end && matches!(t.state(), State::Going(_)));
        std::thread::sleep(Duration::from_millis(20));
    }
    close(w);
    std::thread::sleep(Duration::from_millis(500));
    // It still asks, and does what it is told.
    assert!(matches!(t.state(), State::Going(_)) && question().is_some());
    assert_eq!(wait(&*t, &["Don't"]), done(&[]));
    assert_eq!(s.under("b"), ["x=old".to_string(), format!("y:{}", 20 << 20)]);
}

#[test]
fn work_with_the_bin_turned_off() {
    if !hidden("work_with_the_bin_turned_off") {
        return;
    }
    let s = Scratch::new("work_with_the_bin_turned_off");
    s.make(&["x=1", "y=2"]);
    let key = Settings::without_bin(&s.at("x"));
    let r = real_with(&[("MANTEL_FILES_SETTINGS", &key.0)]);
    let go = |job: Job, answers: &[&str]| wait(&*s.begin(&r, job, 0), answers);
    let all = Job::Recycle(vec![s.at("x"), s.at("y")]);
    assert_eq!(go(all.clone(), &["No"]), State::Stopped(vec![]));
    assert_eq!((s.all(), s.bin()), (vec!["x=1".into(), "y=2".to_string()], vec![]));
    assert_eq!(go(all, &["Yes"]), done(&[]));
    assert_eq!((s.all(), s.bin(), r.last()), (vec![], vec![], None));
}

/// Core ends everything that belongs to the module, in the middle of a copy. That goes on to its end.
#[test]
fn work_outlives_its_program() {
    if !hidden("work_outlives_its_program") {
        return;
    }
    use windows::Win32::System::JobObjects::*;
    const DIR: &str = "MANTEL_FILES_INNER";
    if let Some(dir) = std::env::var_os(DIR) {
        // The program that is ended. Its folder belongs to the one that has started it.
        let s = std::mem::ManuallyDrop::new(Scratch(dir.into()));
        while !s.at("go").exists() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _t = s.begin(&real_but("slow"), copy(&[s.at("a\\y"), s.at("a\\z")], s.at("b")), 0);
        std::thread::sleep(Duration::from_secs(100));
        return;
    }
    let s = Scratch::new("work_outlives_its_program");
    s.make(&["a\\z=1", "b\\"]);
    large(&s.at("a\\y"), 20);
    // SAFETY: handles of ours, and the structure lives through its call.
    unsafe {
        let job = CreateJobObjectW(None, None).unwrap();
        let mut l = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const l).cast(), size_of_val(&l) as u32).unwrap();
        let mut c = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "work_outlives_its_program", "--nocapture"]).env(DIR, &s.0).spawn().unwrap();
        use std::os::windows::io::AsRawHandle;
        AssignProcessToJobObject(job, windows::Win32::Foundation::HANDLE(c.as_raw_handle())).unwrap();
        s.make(&["go"]);
        let end = Instant::now() + Duration::from_secs(60);
        let until = |what: &dyn Fn() -> bool| {
            while !what() {
                assert!(Instant::now() < end, "{:?}", std::fs::read_dir(s.at("b")).unwrap().count());
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        until(&|| s.at("b\\y").exists());
        TerminateJobObject(job, 7).unwrap();
        assert_eq!(c.wait().unwrap().code(), Some(7));
        assert!(!s.at("b\\z").exists(), "it was over already");
        until(&|| std::fs::read(s.at("b\\z")).is_ok_and(|t| t == b"1"));
    }
    assert_eq!(s.under("b"), [format!("y:{}", 20 << 20), "z=1".to_string()]);
    // The process of the copy goes a second after it.
    std::thread::sleep(Duration::from_millis(1500));
}

static FETCHED: AtomicUsize = AtomicUsize::new(0);
/// Files of a made-up cloud that are not on this PC. Whoever wants to read one is counted, and gets nothing.
#[test]
fn work_does_not_download() {
    if !hidden("work_does_not_download") {
        return;
    }
    use windows::core::{w, HSTRING};
    use windows::Win32::Storage::CloudFilters::*;
    unsafe extern "system" fn fetch(_: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
        FETCHED.fetch_add(1, SeqCst);
    }
    let (s, r) = (Scratch::new("work_does_not_download"), real());
    s.make(&["cloud\\a\\H\\", "cloud\\b\\", "out\\"]);
    let root = HSTRING::from(s.at("cloud").as_path());
    // SAFETY: everything handed over lives through its call, and the folder is one of ours.
    let key = unsafe {
        let id = *b"made up";
        let about = CF_SYNC_REGISTRATION {
            StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
            ProviderName: w!("Mantel test"),
            ProviderVersion: w!("1"),
            SyncRootIdentity: id.as_ptr().cast(),
            SyncRootIdentityLength: 7,
            ..Default::default()
        };
        let how = CF_SYNC_POLICIES {
            StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
            Hydration: CF_HYDRATION_POLICY { Primary: CF_HYDRATION_POLICY_FULL, ..Default::default() },
            Population: CF_POPULATION_POLICY { Primary: CF_POPULATION_POLICY_ALWAYS_FULL, ..Default::default() },
            ..Default::default()
        };
        CfRegisterSyncRoot(&root, &about, &how, CF_REGISTER_FLAG_NONE).unwrap();
        let calls = [CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_FETCH_DATA, Callback: Some(fetch) }, CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NONE, Callback: None }];
        let key = CfConnectSyncRoot(&root, calls.as_ptr(), None, CF_CONNECT_FLAG_NONE).unwrap();
        for (folder, name) in [("cloud\\a", w!("far.bin")), ("cloud\\a\\H", w!("in.bin"))] {
            let mut one =
                CF_PLACEHOLDER_CREATE_INFO { RelativeFileName: name, FileIdentity: id.as_ptr().cast(), FileIdentityLength: 7, Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC, ..Default::default() };
            one.FsMetadata.FileSize = 5000;
            one.FsMetadata.BasicInfo.FileAttributes = 0x80;
            CfCreatePlaceholders(&HSTRING::from(s.at(folder).as_path()), std::slice::from_mut(&mut one), CF_CREATE_FLAG_NONE, None).unwrap();
        }
        key
    };
    let before = s.all();
    let what = [s.at("cloud\\a\\far.bin"), s.at("cloud\\a\\H")];
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_eq!(s.run(&r, moves(&what, s.at("cloud\\b"))), done(&[s.at("cloud\\b\\far.bin"), s.at("cloud\\b\\H")]));
        assert_eq!(s.run(&r, rename(s.at("cloud\\b\\far.bin"), "near.bin")), done(&[s.at("cloud\\b\\near.bin")]));
        assert_eq!(FETCHED.load(SeqCst), 0);
        // A folder goes into the bin as it is. A single file would be gone from this PC without a word.
        let both = Job::Recycle(vec![s.at("cloud\\b\\near.bin"), s.at("cloud\\b\\H")]);
        assert_eq!(wait(&*s.begin(&r, both, 0), &["No"]), State::Stopped(vec![]));
        assert_eq!((s.under("cloud\\b"), s.bin()), (vec!["near.bin:5000".to_string()], vec!["cloud\\b\\H".to_string()]));
        assert_eq!(undo(&r, &[]), done(&[s.at("cloud\\b\\H")]));
        assert!(matches!((undo(&r, &[]), undo(&r, &[])), (State::Done(_), State::Done(_))));
        assert_eq!((s.all(), FETCHED.load(SeqCst)), (before, 0));
        assert_eq!(wait(&*s.begin(&r, Job::Recycle(vec![s.at("cloud\\a\\far.bin")]), 0), &["Yes"]), done(&[]));
        assert_eq!((s.under("cloud\\a"), s.bin(), r.last(), FETCHED.load(SeqCst)), (vec!["H\\".into(), "H\\in.bin:5000".to_string()], vec![], None, 0));
    }));
    // SAFETY: what was made above.
    unsafe {
        let _ = CfDisconnectSyncRoot(key);
        let _ = CfUnregisterSyncRoot(&root);
    }
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

/// On a thread of its own, as the window has it.
fn apart<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| s.spawn(f).join().unwrap())
}
#[test]
fn work_pastes_what_was_cut_or_copied() {
    if !hidden_with_clipboard("work_pastes_what_was_cut_or_copied") {
        return;
    }
    use mantel_files::out::{cut_is_done, pasted, put_cut};
    use mantel_kit::window::Handle;
    let window = Handle::of(windows::Win32::Foundation::HWND(owner() as _));
    // The test before may have left files there: all of them share one clipboard.
    let words = || mantel_kit::out::put(window, windows::Win32::System::Ole::CF_UNICODETEXT, &[65, 0, 0, 0]).unwrap();
    words();
    assert_eq!(apart(pasted), None);
    // Nobody looks for them, so they need not be there.
    let files = [PathBuf::from("C:\\made up\\zw\u{f6}lf \u{1F6A2}.txt"), PathBuf::from("C:\\made up\\Harbour")];
    mantel_kit::out::put(window, windows::Win32::System::Ole::CF_HDROP, &mantel_kit::out::dropped(&files)).unwrap();
    let p = apart(pasted).unwrap();
    assert_eq!((&p.paths[..], p.cut), (&files[..], false));
    assert!(!apart(|| cut_is_done(window, &p)), "a copy can be pasted again");
    put_cut(window, &files).unwrap();
    let p = apart(pasted).unwrap();
    assert_eq!((&p.paths[..], p.cut), (&files[..], true));
    // Something else has come there in the meantime, even if it looks the same.
    put_cut(window, &files).unwrap();
    assert!(!apart(|| cut_is_done(window, &p)));
    let p = apart(pasted).unwrap();
    assert!(p.cut && apart(|| cut_is_done(window, &p)));
    assert_eq!((apart(pasted), apart(|| cut_is_done(window, &p))), (None, false));
    words();
    assert_eq!(apart(pasted), None);
}

/// Another program has cut them, with an object that wants to know how it went.
#[test]
fn work_tells_who_has_cut_them() {
    if !hidden_with_clipboard("work_tells_who_has_cut_them") {
        return;
    }
    use mantel_files::out::{cut_is_done, pasted, pasted_from, tell_moved};
    use mantel_kit::window::Handle;
    use std::sync::mpsc::channel;
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::{Com::*, DataExchange::RegisterClipboardFormatW, Memory::*, Ole::*};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let s = Scratch::new("work_tells_who_has_cut_them");
    s.make(&["a\\x=1"]);
    let form = |n: PCWSTR| FORMATETC { cfFormat: unsafe { RegisterClipboardFormatW(n) } as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    let said = |d: &IDataObject, n: PCWSTR| unsafe {
        let mut m = d.GetData(&form(n)).ok()?;
        let v = (GlobalLock(m.u.hGlobal) as *const u32).read_unaligned();
        let _ = GlobalUnlock(m.u.hGlobal);
        ReleaseStgMedium(&mut m);
        Some(v)
    };
    let ((ready, is_ready), (over, is_over)) = (channel(), channel::<()>());
    let window = Handle::of(windows::Win32::Foundation::HWND(owner() as _));
    std::thread::scope(|t| {
        let (s, said, form) = (&s, &said, &form);
        let other = t.spawn(move || unsafe {
            OleInitialize(None).unwrap();
            let shell: windows::Win32::UI::Shell::IShellItem = windows::Win32::UI::Shell::SHCreateItemFromParsingName(&windows::core::HSTRING::from(s.at("a\\x").as_path()), None).unwrap();
            let d: IDataObject = shell.BindToHandler(None, &windows::Win32::UI::Shell::BHID_DataObject).unwrap();
            assert!(pasted_from(&d).is_some_and(|p| !p.cut && p.paths == [s.at("a\\x")]));
            let h = mantel_kit::out::global(&DROPEFFECT_MOVE.0.to_le_bytes()).unwrap();
            d.SetData(&form(w!("Preferred DropEffect")), &STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, ..Default::default() }, true).unwrap();
            assert!(pasted_from(&d).is_some_and(|p| p.cut));
            // Whatever is at the old place by then stays there.
            tell_moved(&d);
            assert!(s.at("a\\x").exists());
            OleSetClipboard(&d).unwrap();
            ready.send(()).unwrap();
            while is_over.try_recv().is_err() {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                MsgWaitForMultipleObjects(None, false, 20, QS_ALLINPUT);
            }
            // It has done all of it, so nothing is left for the other one to delete.
            assert_eq!((said(&d, w!("Paste Succeeded")), said(&d, w!("Performed DropEffect"))), (Some(DROPEFFECT_NONE.0), Some(DROPEFFECT_NONE.0)));
        });
        is_ready.recv().unwrap();
        let p = apart(pasted).unwrap();
        assert!(p.cut && p.paths == [s.at("a\\x")]);
        // It has not been moved yet.
        assert!(!apart(|| cut_is_done(window, &p)) && apart(pasted).is_some());
        std::fs::rename(s.at("a\\x"), s.at("x")).unwrap();
        let taken = apart(|| cut_is_done(window, &p));
        let after = apart(pasted);
        over.send(()).unwrap();
        other.join().unwrap();
        assert_eq!((taken, after), (true, None));
    });
    assert_eq!(s.all(), ["a\\", "x=1"]);
}
