//! The windows that show what a drag would do, on a desktop that nobody sees.
#[allow(dead_code)]
mod lab;
use lab::*;
use mantel_tiling::bubble::{Bubble, ABOVE, CLASS};
use mantel_tiling::geom::{rect, Rect};
use mantel_tiling::icons;
use mantel_tiling::scene::{Arrival, On, Out, Role, Scene, Spot};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::*;

fn ex(w: Win) -> WINDOW_EX_STYLE {
    // SAFETY: no pointers.
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(w.h(), GWL_EXSTYLE) } as u32)
}
fn quiet(w: Win) -> bool {
    // SAFETY: no pointers.
    ex(w).contains(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) && unsafe { GetForegroundWindow() } != w.h()
}
fn on(work: Rect, spots: Vec<Spot>, out: Option<Out>) -> On {
    On { work, scale: 1.0, spots, hints: vec![], out }
}

#[test]
fn hidden_the_scene_of_a_drag_lies_below_the_window_in_hand() {
    if !hidden("hidden_the_scene_of_a_drag_lies_below_the_window_in_hand") {
        return;
    }
    let mut p = Program::start();
    let (a, hand) = (p.window("plain", 60, 90, 500, 400), p.window("plain", 300, 200, 500, 400));
    // Two halves of the screen here stand for two screens.
    let all = main_screen().work;
    let (left, right) = (Rect { w: all.w / 2, ..all }, Rect { x: all.x + all.w / 2, w: all.w / 2, ..all });
    let spot = |w: Win, r: Rect, role| Spot { id: w.0, place: r.inset(8), role };
    let place = rect(all.x + 300, all.bottom() - 72, 220, 48);
    let scene = |hot| Scene { below: hand.0, on: vec![on(left, vec![spot(hand, left, Role::Hand)], Some(Out { place, hot })), on(right, vec![spot(a, right, Role::Moves)], None)] };
    let b = Bubble::start();
    b.look(Some(look(true)));
    b.scene(Some(scene(false)));
    wait("both screens and the pill", || seen(CLASS).len() == 2 && seen(ABOVE).len() == 1);
    let mut places: Vec<Rect> = seen(CLASS).into_iter().map(Win::outer).collect();
    places.sort_by_key(|r| r.x);
    assert_eq!(places, [left, right].map(|r| Rect { h: r.h - 1, ..r }), "less than the screen, so that nobody takes it for a game");
    let pill = seen(ABOVE)[0];
    assert!(pill.outer().covers(&place) && pill.outer().inset(20).covers(&place.inset(20)));
    assert!(ex(pill).contains(WS_EX_TOPMOST), "the window in hand would hide it");
    assert!(seen(CLASS).into_iter().chain([pill]).all(quiet));
    // From the top: the one in hand, then ours, then the rest.
    // SAFETY: no pointers.
    let below = |w: Win| Win(unsafe { GetWindow(w.h(), GW_HWNDNEXT) }.map_or(0, |h| h.0 as isize));
    let next = below(hand);
    assert!(seen(CLASS).contains(&next) && seen(CLASS).contains(&below(next)), "right below the one in hand");

    // The other screen has nothing to say any more. The pill gets hot where it is.
    b.scene(Some(Scene { on: scene(true).on[..1].to_vec(), ..scene(true) }));
    wait("one screen", || seen(CLASS).len() == 1);
    assert_eq!((seen(CLASS)[0].outer().x, seen(ABOVE)), (left.x, vec![pill]));
    // It comes back before it has faded, and then all are over.
    b.scene(None);
    b.scene(Some(scene(false)));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((seen(CLASS).len(), seen(ABOVE).len()), (2, 1));
    b.scene(None);
    wait("all have faded", || seen(CLASS).is_empty() && seen(ABOVE).is_empty());
    // A program that hangs costs its icon and nothing else.
    a.hang(1_500);
    b.scene(Some(scene(false)));
    let since = Instant::now();
    wait("both all the same", || seen(CLASS).len() == 2);
    assert!(since.elapsed() < Duration::from_millis(1_000), "{:?}", since.elapsed());
}

#[test]
fn hidden_a_window_that_arrives_is_shown_for_half_a_second() {
    if !hidden("hidden_a_window_that_arrives_is_shown_for_half_a_second") {
        return;
    }
    let mut p = Program::start();
    let w = p.window("plain", 60, 90, 500, 400);
    let work = main_screen().work;
    let arrival = |i: i32| Arrival { id: w.0, from: w.outer(), to: rect(work.x + 400 + 20 * i, work.y + 8, 600, 500), work, scale: 1.0 };
    let b = Bubble::start();
    b.look(Some(look(true)));
    (0..6).for_each(|i| b.arrive(arrival(i)));
    wait("they are there", || !seen(ABOVE).is_empty());
    let since = Instant::now();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(seen(ABOVE).len(), 4, "no more at once");
    assert!(seen(ABOVE).into_iter().all(|w| quiet(w) && ex(w).contains(WS_EX_TOPMOST)));
    wait("they are gone", || seen(ABOVE).is_empty());
    assert!(since.elapsed() < Duration::from_millis(900), "{:?}", since.elapsed());
    // Nothing to tell, or nobody who wants it to move.
    b.arrive(Arrival { from: arrival(0).to, ..arrival(0) });
    b.look(Some(look(false)));
    b.arrive(arrival(0));
    std::thread::sleep(Duration::from_millis(200));
    assert!(seen(ABOVE).is_empty());
}

#[test]
fn hidden_the_icon_of_a_window_is_found_unless_it_hangs() {
    if !hidden("hidden_the_icon_of_a_window_is_found_unless_it_hangs") {
        return;
    }
    let mut p = Program::start();
    let (w, frame) = (p.window("plain", 60, 90, 500, 400), p.window("frame", 60, 90, 500, 400));
    assert!(icons::find(w.0, 56).is_none(), "neither it nor its program has one");
    assert!(icons::find(frame.0, 56).is_none(), "it does not say which app is in it");
    // SAFETY: an icon of Windows, which stays for good.
    let i = unsafe { LoadIconW(None, IDI_INFORMATION) }.unwrap();
    // SAFETY: numbers only.
    unsafe { SendMessageW(w.h(), WM_SETICON, Some(windows::Win32::Foundation::WPARAM(ICON_BIG as usize)), Some(windows::Win32::Foundation::LPARAM(i.0 as isize))) };
    let b = icons::find(w.0, 56).expect("now it has one");
    assert!(b.w >= 32 && b.bgra.chunks_exact(4).any(|c| c[3] == 255) && b.bgra.chunks_exact(4).any(|c| c[3] == 0));
    w.hang(1_000);
    std::thread::sleep(Duration::from_millis(50));
    let since = Instant::now();
    let _ = icons::find(w.0, 56);
    assert!(since.elapsed() < Duration::from_millis(300), "{:?}", since.elapsed());
}

#[test]
fn hidden_icons_are_looked_for_while_others_draw() {
    if !hidden("hidden_icons_are_looked_for_while_others_draw") {
        return;
    }
    let mut p = Program::start();
    let (none, w) = (p.window("plain", 60, 90, 500, 400), p.window("plain", 90, 120, 500, 400));
    // SAFETY: an icon of Windows, which stays for good, and numbers only.
    unsafe {
        let i = LoadIconW(None, IDI_INFORMATION).unwrap();
        SendMessageW(w.h(), WM_SETICON, Some(windows::Win32::Foundation::WPARAM(ICON_BIG as usize)), Some(windows::Win32::Foundation::LPARAM(i.0 as isize)));
    }
    // SAFETY: no pointers.
    let f = icons::Finder::start(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() });
    let since = Instant::now();
    [none, w].iter().for_each(|w| f.ask(w.0, 56));
    assert!(since.elapsed() < Duration::from_millis(20), "nobody waits for it");
    let mut all = vec![];
    wait("both were looked for", || {
        all.extend(f.found().map(|(id, b)| (id, b.is_some_and(|b| b.w >= 32))));
        all.len() == 2
    });
    assert_eq!(all, [(none.0, false), (w.0, true)]);
}
