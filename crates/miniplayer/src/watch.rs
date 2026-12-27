//! Hears from Windows that something has happened to a window of the browser: moved, shaped, framed anew. So its frame is cut away again
//! at once, whoever has brought it back, and nobody has to ask for it at short intervals.
use std::cell::RefCell;
use std::sync::mpsc::{channel, Sender};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

type Tell = Box<dyn Fn(isize) + Send>;
thread_local!(static TELL: RefCell<Option<Tell>> = const { RefCell::new(None) });

/// Ends listening when it is dropped.
pub struct Watch(u32);
impl Watch {
    /// `tell` gets the top window. None: Windows does not let us, or there is no such browser.
    pub fn start(browser: u32, tell: Tell) -> Option<Watch> {
        if browser == 0 {
            return None;
        }
        let (to, from) = channel();
        std::thread::spawn(move || listen(browser, tell, to));
        from.recv().ok().map(Watch)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: no pointers. The thread has had its queue since before we knew its number.
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

fn listen(browser: u32, tell: Tell, to: Sender<u32>) {
    TELL.set(Some(tell));
    let mut m = MSG::default();
    // SAFETY: the message lives through the calls, and the hook belongs to this thread, which takes it down.
    unsafe {
        // Makes the queue, so that the end cannot be missed.
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        // This one also comes for a new shape and a new frame.
        let hook = SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(heard), browser, 0, WINEVENT_OUTOFCONTEXT);
        if hook.is_invalid() || to.send(GetCurrentThreadId()).is_err() {
            return;
        }
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        let _ = UnhookWinEvent(hook);
    }
}
unsafe extern "system" fn heard(_: HWINEVENTHOOK, _: u32, w: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Not the pointer and the text cursor.
    if object == OBJID_WINDOW.0 && child == 0 {
        // SAFETY: any number may be asked about.
        let top = unsafe { GetAncestor(w, GA_ROOT) };
        TELL.with_borrow(|t| {
            if let Some(tell) = t {
                tell(top.0 as isize);
            }
        });
    }
}
