//! Everything of the clicker that has a window: its options, and choosing places. One thread has all of it, and sleeps until somebody
//! knocks on its [`Door`]. The clicking happens elsewhere, see [`crate::clicker`].
use crate::lock;
use crate::model::Model;
use crate::page::{Page, LEAST, SIZE};
use mantel_capture::freeze;
use mantel_capture::overlay::{self, End};
use mantel_capture::shots::Shots;
use mantel_kit::compose::Gfx;
use mantel_kit::system::{prepare_thread, Drawing, System};
use mantel_kit::window::{Options, Window};
use mantel_protocol::look::Look;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub type Answer = Box<dyn FnOnce(std::result::Result<(), String>) + Send>;

pub enum Ask {
    /// The window with the options.
    Open(Answer),
    /// It was closed.
    Closed,
    /// Let the person choose places. Answered as soon as one can.
    Choose(Answer),
    Frozen(Result<Shots>, Answer),
    /// How choosing ended. Its windows may still be fading.
    Ended(End),
    /// Something may look different.
    Repaint,
    Look(Option<Look>),
    Quit,
}

/// Reaches the thread with the windows from any other.
#[derive(Clone)]
pub struct Door {
    to: Arc<Mutex<Sender<Ask>>>,
    window: isize,
    /// Nothing is painted again for a window that is not there.
    shown: Arc<AtomicBool>,
}
impl Door {
    pub fn ask(&self, a: Ask) {
        if matches!(a, Ask::Repaint) && !self.shown.load(Ordering::SeqCst) {
            return;
        }
        // If it is gone, the program is ending, and nobody waits for the answer any more.
        if lock(&self.to).send(a).is_ok() {
            // SAFETY: no pointers.
            let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_APP + 1, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub struct App {
    door: Door,
    asks: Receiver<Ask>,
    model: Arc<Model>,
    /// Only there while something is shown, because most of the memory hangs on it.
    gfx: Option<Rc<Gfx>>,
    system: System,
    look: Option<Look>,
    /// From the call until the frozen screens are gone again.
    choosing: bool,
    page: Option<Window<Page>>,
    /// The last one, because all the others may draw.
    _drawing: Drawing,
}

impl App {
    /// On the thread that will have the windows.
    pub fn new(model: Arc<Model>) -> Result<App> {
        let drawing = prepare_thread()?;
        // SAFETY: the window belongs to this thread, and is gone when `run` returns.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { lpfnWndProc: Some(knocked), hInstance: instance, lpszClassName: w!("Mantel.Clicker.Door"), ..Default::default() };
            RegisterClassW(&class);
            // Only for messages: it is not on the desktop and can never be seen.
            let w = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None)?;
            let (to, asks) = channel();
            let door = Door { to: Arc::new(Mutex::new(to)), window: w.0 as isize, shown: Arc::default() };
            Ok(App { door, asks, model, gfx: None, system: System::new()?, look: None, choosing: false, page: None, _drawing: drawing })
        }
    }
    pub fn door(&self) -> Door {
        self.door.clone()
    }

    /// Until somebody asks it to quit.
    pub fn run(mut self) -> Result<()> {
        // SAFETY: the message lives through every call.
        unsafe {
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
                while let Ok(a) = self.asks.try_recv() {
                    self.handle(a);
                }
                if !self.choosing && !overlay::open() && self.page.is_none() {
                    self.gfx = None;
                }
            }
            overlay::close();
            self.page = None;
            let _ = DestroyWindow(HWND(self.door.window as _));
        }
        Ok(())
    }
    fn gfx(&mut self) -> Result<Rc<Gfx>> {
        if self.gfx.is_none() {
            self.gfx = Some(Gfx::new()?);
        }
        self.gfx.clone().ok_or_else(Error::empty)
    }

    fn handle(&mut self, a: Ask) {
        match a {
            Ask::Open(answer) => answer(self.open().map_err(|e| format!("The window could not be opened: {}", e.message()))),
            Ask::Closed => {
                self.door.shown.store(false, Ordering::SeqCst);
                self.page = None;
            }
            Ask::Choose(answer) => {
                if self.model.face().on() {
                    return answer(Err("Stop it first.".into()));
                }
                if self.choosing || overlay::open() {
                    return answer(Err("Places are being chosen already.".into()));
                }
                self.choosing = true;
                self.model.choosing.store(true, Ordering::SeqCst);
                // Our own window would lie over what is to be clicked on.
                let own = self.page.as_ref().map(|p| p.handle().hwnd().0 as isize);
                if let Some(w) = own {
                    // SAFETY: no pointers.
                    let _ = unsafe { ShowWindow(HWND(w as _), SW_HIDE) };
                }
                let door = self.door();
                std::thread::spawn(move || {
                    if own.is_some() {
                        // Until the screen has been drawn without it.
                        std::thread::sleep(std::time::Duration::from_millis(120));
                    }
                    door.ask(Ask::Frozen(freeze::freeze(&freeze::monitors()), answer));
                });
                // Meanwhile this thread gets ready. If it fails, it is tried again and reported then.
                let _ = self.gfx();
            }
            Ask::Frozen(shots, answer) => {
                let (looks, door, have) = (self.system.looks_with(self.look.as_ref()), self.door(), self.model.plan().places);
                let shown = shots.and_then(|s| overlay::places(&self.gfx()?, s, &looks, &have, Rc::new(move |end| door.ask(Ask::Ended(end)))));
                if shown.is_err() {
                    self.chosen(None);
                }
                answer(shown.map_err(|e| format!("The screen could not be captured: {}", e.message())));
            }
            Ask::Ended(end) => self.chosen(if let End::Places(all) = end { Some(all) } else { None }),
            Ask::Repaint => self.page.iter().for_each(|p| p.handle().repaint()),
            Ask::Look(l) => {
                self.look = l;
                self.page.iter().for_each(|p| p.handle().look(l));
            }
            // SAFETY: ends the loop of this thread.
            Ask::Quit => unsafe { PostQuitMessage(0) },
        }
    }
    fn chosen(&mut self, all: Option<Vec<(i32, i32)>>) {
        self.choosing = false;
        self.model.choosing.store(false, Ordering::SeqCst);
        if let Some(all) = all {
            // If the disk is full they still count until the end of the program.
            let _ = self.model.places(all);
        }
        if let Some(p) = &self.page {
            p.show();
        }
    }
    fn open(&mut self) -> Result<()> {
        if let Some(p) = &self.page {
            p.show();
            return Ok(());
        }
        let gfx = self.gfx()?;
        let (choose, closed) = (self.door(), self.door());
        let page = Page::new(self.model.clone(), Box::new(move || choose.ask(Ask::Choose(Box::new(|_| {})))), Box::new(move || closed.ask(Ask::Closed)));
        // Larger text needs more room.
        let k = 1.0 + (self.system.looks().text_scale - 1.0) * 0.6;
        let window = Window::new(&gfx, Options { title: "Auto clicker".into(), size: (SIZE.0 * k, SIZE.1), least: LEAST, look: self.look, ..Options::default() }, page)?;
        window.show();
        self.door.shown.store(true, Ordering::SeqCst);
        self.page = Some(window);
        Ok(())
    }
}

unsafe extern "system" fn knocked(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // It only wakes the loop.
    unsafe { DefWindowProcW(w, m, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::model;
    use crate::store::tests::Folder;

    /// Opens nothing: the only window is the one for messages.
    #[test]
    fn the_thread_can_draw_long_after_it_was_made_ready() {
        let f = Folder::new();
        let mut app = App::new(Arc::new(model(&f).0)).unwrap();
        app.gfx().expect("for the window and the choosing of places");
        app.gfx = None;
        app.gfx().expect("and again, after everything was closed");
    }
}
