//! A thread that had a window ends without taking the program with it. The windows are made, but never shown.

use mantel_kit::compose::Gfx;
use mantel_kit::shapes::Rect;
use mantel_kit::window::{self, App, Options, Window};
use mantel_kit::{system, *};

struct Empty;
impl App for Empty {
    type Action = ();
    fn view(&mut self, ui: &mut Ui<()>, area: Rect) {
        ui.progress("p", area, "Busy", Level::Busy);
    }
    fn act(&mut self, _: Act<()>, _: &mut State, _: window::Handle) {}
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread.
        unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0) };
    }
}

fn one() {
    let _drawing = system::prepare_thread().unwrap();
    let gfx = Gfx::new().unwrap();
    let w = Window::new(&gfx, Options { title: "Closing".into(), size: (300.0, 200.0), ..Options::default() }, Empty).unwrap();
    w.handle().close();
    window::run().unwrap();
}

#[test]
fn a_thread_that_had_a_window_ends_quietly() {
    // What goes wrong ends the whole program at once, so it happens in one of its own.
    if std::env::var_os("MANTEL_CLOSING").is_some() {
        for _ in 0..15 {
            std::thread::spawn(one).join().unwrap();
        }
        // The first thread as well, whose end is the end of the program.
        return;
    }
    let me = std::env::current_exe().unwrap();
    let out = std::process::Command::new(me).arg("a_thread_that_had_a_window_ends_quietly").env("MANTEL_CLOSING", "1").output().unwrap();
    assert!(out.status.success(), "{:?}\n{}", out.status, String::from_utf8_lossy(&out.stderr));
}
