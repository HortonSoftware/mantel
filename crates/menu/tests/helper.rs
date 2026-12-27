//! The helper with a handler that is made up, and that does what handlers do at their worst. Nothing is on the screen.
#![cfg(debug_assertions)]
use mantel_menu::entry::{Ask, Entry, Say};
use mantel_menu::keeper::{Keeper, ANSWER};
use mantel_menu::pidl::{Pidl, What};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

struct Lab {
    dir: PathBuf,
    keeper: Keeper,
    heard: Receiver<(u64, Option<Say>)>,
}
impl Lab {
    fn new(name: &str) -> Lab {
        // SAFETY: for the names of the files, which the shell knows.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let dir = std::env::temp_dir().join(format!("mantel-menu-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["invoked.log", "boat.txt", "hang.txt", "crash.txt", "slow.txt", "stuck.txt", "late.txt"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let (to, heard) = channel();
        let to = Mutex::new(to);
        let env = vec![("MANTEL_MENU_MADE".into(), "1".into())];
        let keeper = Keeper::new(env!("CARGO_BIN_EXE_mantel-menu").into(), env, vec![], Arc::new(move |id, s| drop(to.lock().unwrap().send((id, s)))));
        Lab { dir, keeper, heard }
    }
    fn what(&self, file: &str) -> What {
        What::items(&[Pidl::parse(self.dir.join(file).to_str().unwrap()).unwrap()]).unwrap()
    }
    /// The next word that counts, or none if there is none in time.
    fn next(&mut self, wait: Duration) -> Option<(u64, Option<Say>)> {
        let until = Instant::now() + wait;
        loop {
            let (id, say) = self.heard.recv_timeout(until.saturating_duration_since(Instant::now())).ok()?;
            self.keeper.heard(id, &say);
            if say != Some(Say::Warm) {
                return Some((id, say));
            }
        }
    }
    fn load(&mut self, menu: u64, what: What, extended: bool) -> Vec<Entry> {
        assert!(self.keeper.ask(Ask::Load { menu, what, extended, view: None }));
        match self.next(Duration::from_secs(20)) {
            Some((_, Some(Say::Menu { menu: m, node: None, entries }))) if m == menu => entries,
            other => panic!("{other:?}"),
        }
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        self.keeper.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn everything_an_entry_has_arrives_and_a_new_folder_is_found() {
    let mut l = Lab::new("entries");
    let what = l.what("boat.txt");
    let e = l.load(1, what, false);
    let short: Vec<_> = e.iter().map(|e| (e.text.as_str(), e.verb.as_str(), e.main, e.apart, e.opens, e.off)).collect();
    assert_eq!(
        short,
        [
            ("Open", "open", true, false, false, false),
            ("Cut", "cut", false, false, false, false),
            ("New", "new", false, true, true, false),
            ("drawn", "drawn", false, false, false, false),
            ("Off", "off", false, false, false, true),
            ("Painted words", "words", false, false, false, false)
        ]
    );
    assert_eq!((e[0].keys.as_str(), e[0].letter, e[1].letter), ("Enter", Some('o'), Some('t')));
    let p = e[3].picture.as_ref().expect("it paints itself");
    assert_eq!((p.w, p.h, &p.bgra[(10 * 90 + 10) * 4..][..4]), (90, 20, &[0x40, 0xa0, 0xff, 0xff][..]));
    assert_eq!(e[5].picture, None, "with words of its own it is a line like the others");
    assert_eq!(p.bgra[3], 0, "around it there is nothing");

    assert!(l.keeper.ask(Ask::Under { menu: 1, node: e[2].node }));
    let Some((_, Some(Say::Menu { node: Some(n), entries, .. }))) = l.next(Duration::from_secs(5)) else { panic!("no answer") };
    assert_eq!((n, entries.len(), entries[0].text.as_str(), entries[0].verb.as_str()), (e[2].node, 1, "Folder", "newfolder"));

    let folder = What::background(Pidl::parse(l.dir.to_str().unwrap()).unwrap());
    let e = l.load(2, folder.clone(), true);
    assert_eq!(e.last().unwrap().text, "Only with Shift");
    let old = l.keeper.process();
    let kid = l.keeper.act(Ask::NewFolder { menu: 2, at: (0, 0) }).unwrap();
    assert_ne!(l.keeper.process(), old, "the next menu gets a fresh one");
    let made = loop {
        match l.next(Duration::from_secs(10)).expect("it is done") {
            (id, Some(Say::Done { made, .. })) if id == kid => break made,
            _ => {}
        }
    };
    assert_eq!(folder.folder.join(&made.expect("the new one is known")).path().unwrap(), l.dir.join("New folder"));
    assert_eq!(std::fs::read_to_string(l.dir.join("invoked.log")).unwrap(), "newfolder");
}
#[test]
fn a_handler_that_crashes_or_hangs_takes_only_its_helper_along() {
    let mut l = Lab::new("worst");
    let what = l.what("crash.txt");
    assert!(l.keeper.ask(Ask::Load { menu: 1, what, extended: false, view: None }));
    assert!(matches!(l.next(Duration::from_secs(20)), Some((1, None))), "its end is heard");
    let what = l.what("boat.txt");
    assert_eq!(l.load(2, what.clone(), false).len(), 6, "and the next one is there");

    let hung = l.keeper.process();
    let bad = l.what("hang.txt");
    assert!(l.keeper.ask(Ask::Load { menu: 3, what: bad, extended: false, view: None }));
    assert!(l.next(Duration::from_millis(300)).is_none());
    let now = Instant::now();
    assert!(l.keeper.tick(now).is_some_and(|t| t > now), "not yet");
    assert_eq!(l.keeper.process(), hung);
    l.keeper.tick(now + ANSWER);
    assert_ne!(l.keeper.process(), hung);
    let e = loop {
        l.keeper.ask(Ask::Load { menu: 4, what: what.clone(), extended: false, view: None });
        match l.next(Duration::from_secs(20)).expect("there is a new one") {
            (_, Some(Say::Menu { menu: 4, entries, .. })) => break entries,
            // The end of the one that hung.
            (_, None) => {}
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(e.len(), 6);
}
#[test]
fn a_helper_that_never_works_is_left_alone_for_a_while() {
    let mut l = Lab::new("never");
    let mut ends = 0;
    for menu in 1..20 {
        let what = l.what("crash.txt");
        if !l.keeper.ask(Ask::Load { menu, what, extended: false, view: None }) {
            break;
        }
        assert!(matches!(l.next(Duration::from_secs(20)), Some((_, None))));
        ends += 1;
    }
    assert_eq!(ends, 3);
}
#[test]
fn what_is_chosen_while_a_submenu_hangs_is_done_soon_or_never() {
    let mut l = Lab::new("owing");
    let log = l.dir.join("invoked.log");
    let what = l.what("stuck.txt");
    let e = l.load(1, what, false);
    assert!(l.keeper.ask(Ask::Under { menu: 1, node: e[2].node }));
    let act = |menu| Ask::Do { menu, node: 0, at: (0, 0), shift: false, ctrl: false };
    let old = l.keeper.process();
    let kid = l.keeper.act(act(1)).unwrap();
    assert!(l.keeper.owes(kid));
    assert_ne!(l.keeper.process(), old, "the next menu does not wait for it");
    assert!(l.next(Duration::from_millis(300)).is_none());
    l.keeper.tick(Instant::now() + ANSWER);
    assert_eq!(l.next(Duration::from_secs(10)), Some((kid, None)), "it is ended");
    assert!(!l.keeper.owes(kid));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "", "and nothing was done");

    // One that is only slow gets to it.
    let what = l.what("late.txt");
    let e = l.load(2, what, false);
    assert!(l.keeper.ask(Ask::Under { menu: 2, node: e[2].node }));
    let kid = l.keeper.act(act(2)).unwrap();
    assert!(matches!(l.next(Duration::from_secs(5)), Some((id, Some(Say::Menu { node: Some(_), .. }))) if id == kid));
    assert!(!l.keeper.owes(kid));
    assert!(matches!(l.next(Duration::from_secs(5)), Some((id, Some(Say::Done { .. }))) if id == kid));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "open");
}
