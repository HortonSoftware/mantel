//! A window that may not have the keyboard still comes above the others. On a desktop of its own that nobody sees: there Windows gives
//! the keyboard to nobody, and nothing of it reaches the person.

use mantel_kit::compose::Gfx;
use mantel_kit::shapes::Rect;
use mantel_kit::window::{self, App, Handle, Options, Window};
use mantel_kit::{system, *};
use std::panic::AssertUnwindSafe;
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PWSTR};
use windows::Win32::Foundation::{GENERIC_ALL, HWND, WAIT_OBJECT_0};
use windows::Win32::System::StationsAndDesktops::CreateDesktopW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PART: &str = "MANTEL_FRONT_PART";
const TEST: &str = "one_that_may_not_have_the_keyboard_comes_above_the_others";

struct Empty;
impl App for Empty {
    type Action = ();
    fn view(&mut self, ui: &mut Ui<()>, area: Rect) {
        ui.progress("p", area, "Busy", Level::Busy);
    }
    fn act(&mut self, _: Act<()>, _: &mut State, _: Handle) {}
}

fn window(gfx: &std::rc::Rc<Gfx>, title: &str) -> Window<Empty> {
    Window::new(gfx, Options { title: title.into(), size: (300.0, 200.0), ..Options::default() }, Empty).unwrap()
}

/// The window of somebody else, in a program of its own: among its own windows, a program may do what it likes.
fn other() {
    let _drawing = system::prepare_thread().unwrap();
    let w = window(&Gfx::new().unwrap(), "Other");
    w.show();
    window::run().unwrap();
}

fn there() {
    window::prepare_process();
    let _drawing = system::prepare_thread().unwrap();
    let gfx = Gfx::new().unwrap();
    let ours = window(&gfx, "Ours");
    ours.show();
    let mut program = Command::new(std::env::current_exe().unwrap()).args(["--exact", TEST]).env(PART, "other").spawn().unwrap();
    // SAFETY: handles of windows may be old, and then nothing happens.
    let went = std::panic::catch_unwind(AssertUnwindSafe(|| unsafe {
        let until = Instant::now() + Duration::from_secs(20);
        let other = loop {
            if let Some(w) = FindWindowW(None, w!("Other")).ok().filter(|w| IsWindowVisible(*w).as_bool()) {
                break w;
            }
            assert!(Instant::now() < until, "the other window does not come");
            std::thread::sleep(Duration::from_millis(20));
        };
        let above = |a: HWND, b: HWND| std::iter::successors(GetWindow(a, GW_HWNDNEXT).ok(), |w| GetWindow(*w, GW_HWNDNEXT).ok()).any(|w| w == b);
        let pinned = |w: HWND| GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let me = ours.handle().hwnd();
        SetWindowPos(other, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).unwrap();
        assert!(above(other, me));
        ours.handle().front();
        assert_ne!(GetForegroundWindow(), me, "nobody gave it the keyboard");
        assert!(above(me, other));
        assert!(!pinned(me), "it does not stay there");
        // One that lies above all others by itself goes on doing so.
        SetWindowPos(me, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).unwrap();
        ours.handle().front();
        assert!(pinned(me));
    }));
    let _ = program.kill();
    went.unwrap();
}

#[test]
fn one_that_may_not_have_the_keyboard_comes_above_the_others() {
    match std::env::var(PART).as_deref() {
        Ok("other") => return other(),
        Ok(_) => return there(),
        Err(_) => {}
    }
    // SAFETY: every structure lives through its call, and the desktop until the process on it has ended.
    unsafe {
        let name = format!("mantel-front-{}", std::process::id());
        let _desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
        std::env::set_var(PART, "1");
        let mut desk: Vec<u16> = format!("winsta0\\{name}\0").encode_utf16().collect();
        let mut line: Vec<u16> = format!("\"{}\" --exact {TEST}\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
        let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desk.as_mut_ptr()), ..Default::default() };
        let mut p = PROCESS_INFORMATION::default();
        CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_NO_WINDOW, None, None, &start, &mut p).unwrap();
        let ended = WaitForSingleObject(p.hProcess, 60_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        let _ = TerminateProcess(p.hProcess, 1);
        assert!(ended == WAIT_OBJECT_0 && code == 0, "it failed over there, with {code}");
    }
}
