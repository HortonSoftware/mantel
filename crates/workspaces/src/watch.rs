//! Hears from Windows that windows come, move or go. Nothing asks at intervals. For the day before only what is rare is listened to:
//! another window in front, one that was moved, and one that was minimised. The rest is listened to only while a set is being opened.
use crate::work::Work;
use std::cell::RefCell;
use std::sync::mpsc::channel;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

const KEEP: usize = 1;
const OFFER: usize = 2;
const BUSY: u32 = WM_APP + 1;
const QUIT: u32 = WM_APP + 2;

/// In milliseconds. Tests are not that patient.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// From the first change until it is written down with all that came after it.
    pub keep: u32,
    /// From the start until the day before is offered: programs that start with Windows come back by themselves.
    pub offer: u32,
    /// Whether somebody is there. While the lock screen is up there is no window in front, and screens that sleep may have pushed
    /// everything together.
    pub awake: fn() -> bool,
}
fn front() -> bool {
    // SAFETY: no pointers.
    !unsafe { GetForegroundWindow() }.is_invalid()
}
impl Default for Pace {
    fn default() -> Self {
        Pace { keep: 180_000, offer: 25_000, awake: front }
    }
}

struct Ears {
    work: Arc<Work>,
    signed: i64,
    pace: Pace,
    window: isize,
    /// A change has been heard and not been written down.
    due: bool,
    /// Windows is being shut down: what closes now was open.
    ending: bool,
    hooks: Vec<HWINEVENTHOOK>,
}
thread_local!(static EARS: RefCell<Option<Ears>> = const { RefCell::new(None) });

/// Ends listening when it is dropped.
pub struct Watch(isize);
impl Drop for Watch {
    fn drop(&mut self) {
        post(self.0, QUIT, 0);
    }
}
fn post(w: isize, m: u32, v: usize) {
    // SAFETY: no pointers. If the window is gone, nobody listens any more anyway.
    let _ = unsafe { PostMessageW(Some(HWND(w as _)), m, WPARAM(v), LPARAM(0)) };
}

/// `signed`: which sign-in this is. Without it nothing is kept, because nobody could tell the days apart.
pub fn start(work: Arc<Work>, signed: Option<i64>, pace: Pace) -> Option<Watch> {
    let (to, from) = channel();
    let w = work.clone();
    std::thread::spawn(move || drop(listen(w, signed, pace, to)));
    let window = from.recv().ok()?;
    work.on_busy(move |on| post(window, BUSY, on as usize));
    Some(Watch(window))
}

fn listen(work: Arc<Work>, signed: Option<i64>, pace: Pace, to: std::sync::mpsc::Sender<isize>) -> Result<()> {
    // SAFETY: the window and the hooks belong to this thread, which takes them down at the end.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("Mantel.Workspaces.Watch"), ..Default::default() };
        RegisterClassW(&class);
        // Never shown. It is not one for messages only, because those do not hear that Windows is being shut down.
        let w = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.lpszClassName, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
        let hooks = if signed.is_some() { [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MINIMIZESTART].map(hook).to_vec() } else { vec![] };
        EARS.set(Some(Ears { work, signed: signed.unwrap_or(0), pace, window: w.0 as isize, due: false, ending: false, hooks: vec![] }));
        if signed.is_some() {
            SetTimer(Some(w), OFFER, pace.offer, None);
        }
        let _ = to.send(w.0 as isize);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        let ears = EARS.take();
        for h in hooks.into_iter().chain(ears.into_iter().flat_map(|e| e.hooks)) {
            let _ = UnhookWinEvent(h);
        }
    }
    Ok(())
}
fn hook(event: u32) -> HWINEVENTHOOK {
    // SAFETY: the function lives as long as the program. Outside of the other program, so nothing of ours is loaded into it.
    unsafe { SetWinEventHook(event, event, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) }
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, w: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || w.is_invalid() {
        return;
    }
    // SAFETY: a question about a window; if it is gone, the answer is none.
    let top = unsafe { GetAncestor(w, GA_ROOT) } == w;
    EARS.with_borrow_mut(|e| {
        let Some(e) = e else { return };
        match event {
            EVENT_OBJECT_SHOW | EVENT_OBJECT_NAMECHANGE | EVENT_OBJECT_UNCLOAKED => {
                if top {
                    e.work.moved();
                }
            }
            _ if !e.due && !e.ending => {
                e.due = true;
                // SAFETY: the window is ours.
                unsafe { SetTimer(Some(HWND(e.window as _)), KEEP, e.pace.keep, None) };
            }
            _ => {}
        }
    });
}

unsafe extern "system" fn procedure(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_TIMER => {
            // SAFETY: the timer is ours.
            let _ = unsafe { KillTimer(Some(w), wp.0) };
            let work = EARS.with_borrow_mut(|e| {
                let e = e.as_mut()?;
                if wp.0 == KEEP {
                    e.due = false;
                }
                let seen = wp.0 != KEEP || (e.pace.awake)();
                (!e.ending && seen).then(|| (e.work.clone(), e.signed))
            });
            if let Some((work, signed)) = work {
                if wp.0 == KEEP {
                    work.keep(signed);
                } else {
                    work.consider();
                    work.keep(signed);
                }
            }
            LRESULT(0)
        }
        BUSY => {
            EARS.with_borrow_mut(|e| {
                let Some(e) = e else { return };
                for h in e.hooks.drain(..) {
                    // SAFETY: set by this thread, taken down once.
                    let _ = unsafe { UnhookWinEvent(h) };
                }
                if wp.0 != 0 {
                    e.hooks = [EVENT_OBJECT_SHOW, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_UNCLOAKED].map(hook).to_vec();
                }
            });
            LRESULT(0)
        }
        WM_QUERYENDSESSION => {
            EARS.with_borrow_mut(|e| e.iter_mut().for_each(|e| e.ending = true));
            LRESULT(1)
        }
        WM_ENDSESSION => {
            // Somebody was against it, and it goes on.
            EARS.with_borrow_mut(|e| e.iter_mut().for_each(|e| e.ending = wp.0 != 0));
            LRESULT(0)
        }
        QUIT => {
            // SAFETY: the window is ours, and so is the loop that ends.
            unsafe {
                let _ = DestroyWindow(w);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        // SAFETY: as it came.
        _ => unsafe { DefWindowProcW(w, m, wp, lp) },
    }
}
