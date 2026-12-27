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
