//! Hears the pointer go over an edge that has another screen behind it. No window is told about that: it would have to
//! lie on both sides of the edge, and take the clicks there. The mouse is only listened to while there is such an edge
//! and the bar is hidden behind it, on a thread of its own, since some mice report thousands of times a second.
use crate::Post;
use smooth_core::brink::{Brink, Follow};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// There are others to listen for.
const OTHERS: u32 = WM_APP + 1;
type Wanted = Arc<Mutex<Vec<Brink>>>;

pub struct Edges {
    wanted: Wanted,
    on: Post<(isize, i32)>,
    window: Option<isize>,
}
impl Edges {
    /// Says which screen was left, and where along its edge.
    pub fn new(on: Post<(isize, i32)>) -> Edges {
        Edges { wanted: Default::default(), on, window: None }
    }
    /// Listen for these from now on. With none, the mouse is not listened to.
    pub fn listen(&mut self, to: Vec<Brink>) {
        if *self.wanted.lock().unwrap() == to {
            return;
        }
        *self.wanted.lock().unwrap() = to;
        if self.window.is_none() {
            let (tell, told) = std::sync::mpsc::channel();
            let (wanted, on) = (self.wanted.clone(), self.on.clone());
            crate::util::thread("edges", move || run(wanted, on, tell));
            self.window = told.recv().ok();
        }
        if let Some(w) = self.window {
            // SAFETY: no pointers.
            let _ = unsafe { PostMessageW(Some(HWND(w as _)), OTHERS, WPARAM(0), LPARAM(0)) };
        }
    }
}
impl Drop for Edges {
    fn drop(&mut self) {
        if let Some(w) = self.window {
            // SAFETY: no pointers.
            let _ = unsafe { PostMessageW(Some(HWND(w as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}

struct Ear {
    wanted: Wanted,
    follow: Follow,
    on: Post<(isize, i32)>,
}
thread_local! {
    static EAR: RefCell<Option<Ear>> = const { RefCell::new(None) };
}
fn hear(w: HWND, on: bool) {
    let d = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE }, hwndTarget: if on { w } else { HWND::default() } };
    // SAFETY: one whole structure.
    if let Err(e) = unsafe { RegisterRawInputDevices(&[d], size_of::<RAWINPUTDEVICE>() as u32) } {
        eprintln!("cannot listen to the mouse: {e}");
    }
}
/// Whether a button is down, so that something may be on its way to somewhere else.
pub fn held() -> bool {
    // SAFETY: no pointers.
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}
unsafe extern "system" fn proc(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        OTHERS => EAR.with_borrow_mut(|e| {
            if let Some(e) = e {
                let to = e.wanted.lock().unwrap().clone();
                hear(w, !to.is_empty());
                e.follow = Follow::over(to);
            }
        }),
        WM_INPUT => EAR.with_borrow_mut(|e| {
            if let Some(e) = e {
                // The message says how far the mouse went. Where the pointer got to is known only to Windows.
                if let Some(over) = e.follow.at(crate::util::cursor(), held()) {
                    (e.on)(over);
                }
            }
        }),
        // SAFETY: our own window, on its own thread.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => {}
    }
    // SAFETY: hands on what came. WM_INPUT wants that as well, and WM_CLOSE ends the window.
    unsafe { DefWindowProcW(w, m, wp, lp) }
}
fn run(wanted: Wanted, on: Post<(isize, i32)>, tell: std::sync::mpsc::Sender<isize>) {
    EAR.set(Some(Ear { wanted, follow: Follow::default(), on }));
    // SAFETY: the class and its name live as long as the program, and the window belongs to this thread.
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("Mantel.Edges"), ..Default::default() };
        RegisterClassW(&class);
        let Ok(w) = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance.into()), None) else { return };
        let _ = tell.send(w.0 as isize);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    }
}
