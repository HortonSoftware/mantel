//! The thread with the window. It sleeps until somebody knocks on its [`Door`].
use crate::desk::pick;
use crate::lock;
use crate::page::{others, Came, Do, Page, LEAST, SIZE};
use crate::set::{Set, KEYS};
use crate::work::Work;
use mantel_kit::compose::Gfx;
use mantel_kit::system::{prepare_thread, Drawing, System};
use mantel_kit::window::{Handle, Options, Window};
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
/// The keys of each shortcut, as far as they work.
pub type Keys = Arc<Mutex<[Option<String>; KEYS as usize]>>;

pub enum Ask {
    /// The window, with this to do in it at once.
    Open(Option<Do>, Answer),
    Closed,
    /// Something may look different.
    Repaint,
    Look(Option<Look>),
    Quit,
}

/// Reaches the thread with the window from any other.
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
    work: Arc<Work>,
    keys: Keys,
    /// What the window should do next, because only it can.
    wanted: Arc<Mutex<Vec<Do>>>,
    /// Only there while something is shown, because most of the memory hangs on it.
    gfx: Option<Rc<Gfx>>,
    system: System,
    look: Option<Look>,
    page: Option<Window<Shown>>,
    /// The last one, because all the others may draw.
    _drawing: Drawing,
}

/// The page, and what is asked of it from outside.
struct Shown {
    page: Page,
    wanted: Arc<Mutex<Vec<Do>>>,
}
impl mantel_kit::window::App for Shown {
    type Action = Do;
    fn view(&mut self, ui: &mut mantel_kit::Ui<Do>, area: mantel_kit::shapes::Rect) {
        for d in std::mem::take(&mut *lock(&self.wanted)) {
            self.page.done(d, None, Handle::default());
        }
        self.page.draw(ui, area);
    }
    fn act(&mut self, act: mantel_kit::Act<Do>, st: &mut mantel_kit::State, window: Handle) {
        self.page.act(act, st, window)
    }
    fn key(&mut self, key: mantel_kit::Key, m: mantel_kit::Mods, st: &mut mantel_kit::State, window: Handle) -> bool {
        self.page.key(key, m, st, window)
    }
    fn closed(&mut self) {
        self.page.closed()
    }
}

impl App {
    /// On the thread that will have the window.
    pub fn new(work: Arc<Work>, keys: Keys) -> Result<App> {
        let drawing = prepare_thread()?;
        // SAFETY: the window belongs to this thread, and is gone when `run` returns.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { lpfnWndProc: Some(knocked), hInstance: instance, lpszClassName: w!("Mantel.Workspaces.Door"), ..Default::default() };
            RegisterClassW(&class);
            // Only for messages: it is not on the desktop and can never be seen.
            let w = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None)?;
            let (to, asks) = channel();
            let door = Door { to: Arc::new(Mutex::new(to)), window: w.0 as isize, shown: Arc::default() };
            Ok(App { door, asks, work, keys, wanted: Arc::default(), gfx: None, system: System::new()?, look: None, page: None, _drawing: drawing })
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
                if self.page.is_none() {
                    self.gfx = None;
                }
            }
            self.page = None;
            let _ = DestroyWindow(HWND(self.door.window as _));
        }
        Ok(())
    }
    fn handle(&mut self, a: Ask) {
        match a {
            Ask::Open(what, answer) => {
                lock(&self.wanted).extend(what);
                answer(self.open().map_err(|e| format!("The window could not be opened: {}", e.message())))
            }
            Ask::Closed => {
                self.door.shown.store(false, Ordering::SeqCst);
                self.page = None;
            }
            Ask::Repaint => self.page.iter().for_each(|p| p.handle().repaint()),
            Ask::Look(l) => {
                self.look = l;
                self.page.iter().for_each(|p| p.handle().look(l));
            }
            // SAFETY: ends the loop of this thread.
            Ask::Quit => unsafe { PostQuitMessage(0) },
        }
    }
    fn open(&mut self) -> Result<()> {
        if let Some(p) = &self.page {
            p.handle().repaint();
            p.show();
            return Ok(());
        }
        let gfx = match &self.gfx {
            Some(g) => g.clone(),
            None => self.gfx.insert(Gfx::new()?).clone(),
        };
        let mut page = Page::new(self.work.clone());
        page.keys = self.keys.clone();
        let (work, slot, door) = (self.work.clone(), page.slot.clone(), self.door());
        page.fetch = Box::new(move |set: Set| {
            let (work, slot, door) = (work.clone(), slot.clone(), door.clone());
            std::thread::spawn(move || {
                let (screens, items) = others(&work, &set);
                lock(&slot).push(Came::Windows(set.id, screens, items));
                door.ask(Ask::Repaint);
            });
        });
        let (slot, door) = (page.slot.clone(), self.door());
        page.pick = Box::new(move |folder, owner| {
            let (slot, door) = (slot.clone(), door.clone());
            std::thread::spawn(move || {
                if let Some(p) = pick(owner, folder) {
                    lock(&slot).push(Came::Picked(p));
                    door.ask(Ask::Repaint);
                }
            });
        });
        let door = self.door();
        page.closed = Box::new(move || door.ask(Ask::Closed));
        // Larger text needs more room.
        let k = 1.0 + (self.system.looks().text_scale - 1.0) * 0.6;
        let options = Options { title: "Workspaces".into(), size: (SIZE.0 * k, SIZE.1), least: LEAST, look: self.look, ..Options::default() };
        // Before the first picture, because what comes from other threads repaints it.
        self.door.shown.store(true, Ordering::SeqCst);
        let window = Window::new(&gfx, options, Shown { page, wanted: self.wanted.clone() }).inspect_err(|_| self.door.shown.store(false, Ordering::SeqCst))?;
        window.show();
        self.page = Some(window);
        Ok(())
    }
}

unsafe extern "system" fn knocked(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // It only wakes the loop.
    unsafe { DefWindowProcW(w, m, wp, lp) }
}
