//! From the press of a button to what comes of it, on a desktop that nobody sees: `cargo test -p mantel-menu --test menu -- --ignored`.
//! The view of files is the one Explorer has, and the entries are those of this computer. The mouse is played, and what would be done
//! to the real computer is only written down.
#![cfg(debug_assertions)]
mod lab;
use lab::*;
use mantel_menu::explorer::{files_in, Files, Hit, Place, View};
use mantel_menu::hook::{Mouse, Word};
use mantel_menu::order::Own;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[test]
#[ignore = "the window of the lab, started by the others"]
fn host() {
    lab::host();
}
fn nap(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
fn click(door: &mantel_menu::desk::Door, at: (i32, i32)) {
    door.play(Word::Mouse(Mouse::Down(at)));
    nap(90);
    door.play(Word::Mouse(Mouse::Up(at)));
}
fn first() -> HWND {
    wait("our menu", || {
        // It is one or the other. If Windows was given the click, waiting is of no use.
        assert!(!DONE.lock().unwrap().iter().any(|d| d.starts_with("play")), "the click was given back");
        ours().first().copied()
    })
}
fn key(w: HWND, k: u32) {
    // SAFETY: a message to our own window.
    unsafe { PostMessageW(Some(w), WM_KEYDOWN, WPARAM(k as usize), LPARAM(0)) }.unwrap();
}
fn gone() {
    wait("the menu is gone", || ours().is_empty().then_some(()));
}

#[test]
#[ignore = "opens a view of files on a hidden desktop"]
fn a_right_click_on_a_file_shows_our_menu_and_does_what_is_chosen() {
    if !hidden("a_right_click_on_a_file_shows_our_menu_and_does_what_is_chosen", false) {
        return;
    }
    let l = Lab::open("file");
    assert_eq!(files_in(l.files.list()), Some(l.files), "a window like that of Explorer");
    assert_eq!(files_in(l.files.root()), None);
    let (door, thread) = desk(&[]);
    // The helper loads what is on this computer.
    nap(4000);
    let sail = l.item("sail.txt");
    let started = Instant::now();
    click(&door, sail);
    let w = first();
    println!("from the press to the menu: {:?}, with 90 ms of button", started.elapsed());
    assert_eq!(l.selected(), 1);
    let names: Vec<String> = wait("its lines", || Some(l.lines(w)).filter(|n| n.len() > 5)).into_iter().map(|n| n.0).collect();
    assert_eq!(names.last().map(String::as_str), Some("More options"));
    assert!(took().is_empty(), "Explorer has heard nothing");

    // Rename: the third icon, whatever it is called here.
    let mut keys = names.iter().position(|n| n == "Rename").expect("an English Windows");
    key(w, 0x28);
    while keys > 0 {
        key(w, 0x27);
        keys -= 1;
    }
    key(w, 0x0d);
    assert!(wait("the name can be written", || l.editing()).starts_with("sail"));
    gone();
    l.stop_editing();

    // Beside the files: the folder has its menu, and a new folder wants a name.
    click(&door, l.back());
    let w = first();
    wait("its lines", || Some(l.lines(w)).filter(|n| n.iter().any(|n| n.0 == "View")));
    assert_eq!(l.selected(), 0);
    l.press(w, "New folder");
    let asked = Instant::now();
    let name = wait("the name of the new folder", || l.editing().filter(|n| !n.starts_with("sail")));
    println!("until the name can be written: {:?}", asked.elapsed());
    assert!(l.dir.join(&name).is_dir(), "{name}");
    gone();

    // A menu out of a menu, by the keys.
    click(&door, l.back());
    let w = first();
    l.press(w, "View");
    let next = wait("the menu of the view", || ours().get(1).copied());
    assert_eq!(l.lines(next).len(), 8);
    let state = |name: &str| {
        let e = l.lines(w).into_iter().find(|n| n.0 == name).unwrap().1;
        // SAFETY: calls into our own menu.
        unsafe { e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId).unwrap().CurrentExpandCollapseState().unwrap() }
    };
    assert_eq!((state("View"), state("Sort by")), (ExpandCollapseState_Expanded, ExpandCollapseState_Collapsed));
    key(w, 0x25);
    wait("back in the first one", || (ours().len() == 1).then_some(()));
    l.press(w, "View");
    let next = wait("the menu of the view", || ours().get(1).copied());
    l.press(next, "Large icons");
    let v = View::find(l.files).unwrap();
    wait("large icons", || (v.looks()?.look == Some(1)).then_some(()));
    gone();

    // Several stay chosen when one of them is clicked.
    let (a, b) = (l.index("anchor.txt"), l.index("harbour.txt"));
    // SAFETY: calls into the view of the lab.
    unsafe {
        use windows::Win32::UI::Shell::*;
        l.folder.SelectItem(a, (SVSI_SELECT.0 | SVSI_DESELECTOTHERS.0) as u32).unwrap();
        l.folder.SelectItem(b, SVSI_SELECT.0 as u32).unwrap();
    }
    click(&door, l.item("harbour.txt"));
    let w = first();
    assert_eq!(l.selected(), 2);
    let copy = wait("the line for the path", || l.lines(w).into_iter().map(|n| n.0).find(|n| n == "Copy path" || n == "Copy as path"));
    println!("{copy}");
    // Esc: nothing happens.
    key(w, 0x1b);
    gone();
    // A press elsewhere closes it, too.
    click(&door, l.back());
    first();
    door.play(Word::Mouse(Mouse::Other((5, 5))));
    gone();
    assert!(took().is_empty());
    door.quit();
    thread.join().unwrap();
}

#[test]
#[ignore = "opens a view of files on a hidden desktop"]
fn what_is_not_ours_goes_to_windows() {
    if !hidden("what_is_not_ours_goes_to_windows", false) {
        return;
    }
    let l = Lab::open("else");
    let (door, thread) = desk(&[]);
    nap(4000);
    // More options: the menu of Windows for the same file.
    click(&door, l.item("sail.txt"));
    let w = first();
    wait("its lines", || Some(l.lines(w)).filter(|n| n.len() > 5));
    l.press(w, "More options");
    wait("the menu of Windows", || l.windows_menu());
    assert_eq!(l.selected(), 1);
    // While it is open a right click is not for us: it closes that menu.
    door.play(Word::Mouse(Mouse::Down(l.item("harbour.txt"))));
    door.play(Word::Mouse(Mouse::Up((0, 0))));
    nap(500);
    assert!(ours().is_empty() && took().is_empty());
    l.close_windows_menu();

    // The headings of the columns have a menu of their own.
    click(&door, l.heading());
    let was = wait("the click is given back", || Some(took()).filter(|t| !t.is_empty()));
    assert!(was == ["play"] || was == ["play and up"], "{was:?}");
    // Pulling with the right button.
    let (x, y) = l.item("sail.txt");
    door.play(Word::Mouse(Mouse::Down((x, y))));
    door.play(Word::Mouse(Mouse::Move((x + 30, y))));
    assert_eq!(wait("the press is given back", || Some(took()).filter(|t| !t.is_empty())), ["play"]);
    door.play(Word::Mouse(Mouse::Up((x + 30, y))));
    // The key.
    door.play(Word::Key(l.files));
    let w = first();
    key(w, 0x1b);
    gone();
    assert!(took().is_empty() && l.windows_menu().is_none());
    // Without the setting nothing is looked at.
    door.settings(Default::default());
    nap(300);
    click(&door, (x, y));
    nap(700);
    assert!(ours().is_empty() && took().is_empty());
    door.quit();
    thread.join().unwrap();
}

/// The line that a screen reader is on.
fn on(l: &Lab, w: HWND) -> String {
    // SAFETY: calls into our own menu.
    l.lines(w).into_iter().find(|n| unsafe { n.1.CurrentHasKeyboardFocus() }.is_ok_and(|b| b.as_bool())).map(|n| n.0).unwrap_or_default()
}
#[test]
#[ignore = "opens a view of files on a hidden desktop"]
fn enter_does_what_the_pointer_or_the_keys_were_on_last() {
    if !hidden("enter_does_what_the_pointer_or_the_keys_were_on_last", false) {
        return;
    }
    let l = Lab::open("enter");
    let (door, thread) = desk(&[]);
    nap(4000);
    click(&door, l.back());
    let w = first();
    let sort = wait("its lines", || l.lines(w).into_iter().find(|n| n.0 == "Sort by")).1;
    // SAFETY: calls into our own menu, and a message to it.
    let rest = || unsafe {
        let (r, mut p) = (sort.CurrentBoundingRectangle().unwrap(), RECT::default());
        GetWindowRect(w, &mut p).unwrap();
        let at = ((r.left + r.right) / 2 - p.left) | ((r.top + r.bottom) / 2 - p.top) << 16;
        PostMessageW(Some(w), WM_MOUSEMOVE, WPARAM(0), LPARAM(at as isize)).unwrap();
    };
    rest();
    wait("the focus is where the pointer is", || (on(&l, w) == "Sort by").then_some(()));
    // There is no real pointer here, so Windows says at once that it has left. The arrows begin at the end then.
    while on(&l, w) != "View" {
        let was = on(&l, w);
        key(w, 0x26);
        wait("the next line", || (on(&l, w) != was).then_some(()));
    }
    // Windows says so once more, although no hand has moved.
    rest();
    nap(400);
    assert_eq!((on(&l, w), ours().len()), ("View".to_string(), 1));
    key(w, 0x0d);
    let next = wait("the menu of the view", || ours().get(1).copied());
    assert_eq!(l.lines(next).len(), 8);
    key(w, 0x1b);
    wait("back in the first one", || (ours().len() == 1).then_some(()));
    key(w, 0x1b);
    gone();
    assert!(took().is_empty());
    door.quit();
    thread.join().unwrap();
}

#[test]
#[ignore = "opens a view of files on a hidden desktop"]
fn a_click_elsewhere_while_ours_is_awaited_goes_to_windows() {
    if !hidden("a_click_elsewhere_while_ours_is_awaited_goes_to_windows", false) {
        return;
    }
    let l = Lab::open("other");
    std::fs::write(l.dir.join("slow.txt"), "").unwrap();
    let (door, thread) = desk(&[("MANTEL_MENU_MADE", "1")]);
    nap(2500);
    let at = wait("the new file", || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l.item("slow.txt"))).ok());
    // It takes 700 ms, so ours cannot be there yet.
    click(&door, at);
    let up = Instant::now();
    door.play(Word::Mouse(Mouse::Other(l.item("anchor.txt"))));
    assert_eq!(wait("the click is given back", || Some(took()).filter(|t| !t.is_empty())), ["play and up"]);
    assert!(up.elapsed() < Duration::from_millis(400), "at once, and not when the time is over");
    nap(1200);
    assert!(ours().is_empty() && took().is_empty());
    door.quit();
    thread.join().unwrap();
}

#[test]
#[ignore = "opens a view of files on a hidden desktop"]
fn several_are_renamed_together() {
    if !hidden("several_are_renamed_together", false) {
        return;
    }
    let l = Lab::open("names");
    let v = View::find(l.files).unwrap();
    v.choose(&Hit::Item(l.index("anchor.txt"))).unwrap();
    // SAFETY: a call into the view of the lab.
    unsafe { l.folder.SelectItem(l.index("harbour.txt"), windows::Win32::UI::Shell::SVSI_SELECT.0 as u32) }.unwrap();
    let what = v.what().unwrap();
    assert_eq!(what.items.len(), 2);
    assert!(v.is_for(&Hit::Item(l.index("harbour.txt")), &what));
    assert!(!v.is_for(&Hit::Item(l.index("sail.txt")), &what) && !v.is_for(&Hit::Back, &what));
    assert!(v.rename(&what.items));
    let was = wait("a name can be written", || l.editing());
    assert_eq!(l.selected(), 2, "both stay chosen");
    l.write(&was.replace("anchor", "boat").replace("harbour", "boat"));
    let names = || std::fs::read_dir(&l.dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("boat")).count();
    wait("both have the new name", || (names() == 2).then_some(()));
    assert!(l.dir.join("sail.txt").exists());
}

#[test]
#[ignore = "opens menus on a hidden desktop"]
fn another_program_gets_its_menus_without_waiting_for_a_helper() {
    if !hidden("another_program_gets_its_menus_without_waiting_for_a_helper", false) {
        return;
    }
    use mantel_menu::{
        desk::Wanted,
        explorer::Nowhere,
        pidl::{Pidl, What},
    };
    let l = Lab::open("show");
    let (door, thread) = desk_for(&[], false);
    nap(4000);
    let mut quick = Duration::MAX;
    for _ in 0..3 {
        let what = What::items(&[Pidl::parse(l.dir.join("sail.txt").to_str().unwrap()).unwrap()]).unwrap();
        let (to, shown) = std::sync::mpsc::channel();
        let asked = Instant::now();
        door.show(Wanted { what, at: (200, 200), extended: false, place: std::sync::Arc::new(Nowhere), done: Box::new(move |s| to.send(s).unwrap()) });
        assert!(shown.recv_timeout(Duration::from_secs(10)).unwrap());
        println!("until the menu: {:?}", asked.elapsed());
        quick = quick.min(asked.elapsed());
        key(first(), 0x1b);
        gone();
    }
    assert!(quick < Duration::from_millis(700), "{quick:?}");
    // With a phone, and only for files.
    door.can_phone(true);
    std::fs::create_dir_all(l.dir.join("fleet")).unwrap();
    for (names, offered) in [(&["sail.txt", "fleet"][..], false), (&["sail.txt", "anchor.txt"], true)] {
        let all: Vec<_> = names.iter().map(|n| Pidl::parse(l.dir.join(n).to_str().unwrap()).unwrap()).collect();
        let what = What::items(&all).unwrap();
        door.show(Wanted { what, at: (200, 200), extended: false, place: std::sync::Arc::new(Nowhere), done: Box::new(|_| {}) });
        let w = first();
        let lines = wait("its lines", || Some(l.lines(w)).filter(|n| n.len() > 5));
        assert_eq!(lines.iter().any(|n| n.0 == "Send to phone"), offered, "{names:?}");
        if offered {
            l.press(w, "Send to phone");
            assert_eq!(wait("it is sent", || Some(took()).filter(|t| !t.is_empty())), ["to phone 2"]);
        } else {
            key(w, 0x1b);
        }
        gone();
    }
    door.quit();
    thread.join().unwrap();
}

#[test]
#[ignore = "opens a view of files on a hidden desktop"]
fn a_program_that_hangs_in_the_menu_costs_a_moment_and_no_menu() {
    if !hidden("a_program_that_hangs_in_the_menu_costs_a_moment_and_no_menu", false) {
        return;
    }
    let l = Lab::open("hang");
    std::fs::write(l.dir.join("hang.txt"), "").unwrap();
    std::fs::write(l.dir.join("crash.txt"), "").unwrap();
    let (door, thread) = desk(&[("MANTEL_MENU_MADE", "1")]);
    nap(2500);
    for (file, most) in [("crash.txt", 400), ("hang.txt", 900)] {
        let at = wait("the new file", || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l.item(file))).ok());
        click(&door, at);
        let up = Instant::now();
        assert_eq!(wait("the click is given back", || Some(took()).filter(|t| !t.is_empty())), ["play and up"], "{file}");
        println!("{file}: Windows' menu after {:?}", up.elapsed());
        assert!(up.elapsed() < Duration::from_millis(most));
        assert!(ours().is_empty());
        // Until there is a new one.
        nap(2000);
    }
    // The one that hung is ended, and after that ours is back.
    nap(4500);
    click(&door, l.item("sail.txt"));
    let w = first();
    let names: Vec<_> = wait("its lines", || Some(l.lines(w)).filter(|n| n.len() > 3)).into_iter().map(|n| n.0).collect();
    println!("{names:?}");
    l.press(w, "Open");
    wait("it was carried out", || std::fs::read_to_string(l.dir.join("invoked.log")).ok().filter(|t| t == "open"));
    door.quit();
    thread.join().unwrap();
}

#[test]
#[ignore = "opens a view of files on a hidden desktop with a clipboard of its own"]
fn copying_and_pasting_is_done_by_the_window_of_the_files() {
    if !hidden("copying_and_pasting_is_done_by_the_window_of_the_files", true) {
        return;
    }
    let l = Lab::open("paste");
    let v = View::find(l.files).unwrap();
    v.choose(&Hit::Item(l.index("sail.txt"))).unwrap();
    let what = v.what().unwrap();
    assert_eq!(what.paths(), [l.dir.join("sail.txt")]);
    assert!(!v.verb("print", &what), "that is for the helper");
    assert!(v.verb("copy", &what));
    v.choose(&Hit::Back).unwrap();
    assert!(!v.verb("cut", &what), "something else is chosen by now");
    let back = v.what().unwrap();
    assert!(back.items.is_empty() && v.verb("paste", &back));
    wait("the copy", || std::fs::read_dir(&l.dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("sail -")));
    assert_eq!(v.looks().unwrap().sort, Some((0, false)));
    assert!(v.own(&Own::Sort(3)));
    wait("the largest first", || (v.looks()?.sort == Some((3, true))).then_some(()));
    assert!(v.own(&Own::Descending(false)));
    wait("the smallest first", || (v.looks()?.sort == Some((3, false))).then_some(()));
    let Files { desktop, .. } = v.files;
    assert!(!desktop);
}
