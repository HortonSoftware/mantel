//! A window hears of drives that come and go. It is made, but never shown.
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::Rect;
use mantel_kit::window::{self, App, Options, Window};
use mantel_kit::{system, *};
use std::cell::Cell;
use std::rc::Rc;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostQuitMessage, SendMessageW, WM_DEVICECHANGE};

struct Counts(Rc<Cell<usize>>);
impl App for Counts {
    type Action = ();
    fn view(&mut self, _: &mut Ui<()>, _: Rect) {}
    fn act(&mut self, _: Act<()>, _: &mut State, _: window::Handle) {}
    fn devices(&mut self) {
        self.0.set(self.0.get() + 1);
    }
    fn closed(&mut self) {
        // SAFETY: ends the loop of this thread.
        unsafe { PostQuitMessage(0) };
    }
}

#[test]
fn a_window_hears_of_drives_that_come_and_go() {
    let _drawing = system::prepare_thread().unwrap();
    let (gfx, n) = (Gfx::new().unwrap(), Rc::new(Cell::new(0)));
    let w = Window::new(&gfx, Options { title: "Devices".into(), ..Options::default() }, Counts(n.clone())).unwrap();
    // One came, one went, and one only asks whether it may.
    for what in [0x8000, 0x8004, 0x8001] {
        // SAFETY: a window of this thread, and without a structure nothing is read.
        unsafe { SendMessageW(w.handle().hwnd(), WM_DEVICECHANGE, Some(WPARAM(what)), Some(LPARAM(0))) };
    }
    w.handle().close();
    window::run().unwrap();
    assert_eq!(n.get(), 2);
}
