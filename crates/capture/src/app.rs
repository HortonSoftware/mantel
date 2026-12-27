//! The program around the captures. One thread has everything with a window: the frozen screens, the pins and the clipboard. It
//! sleeps until somebody knocks on its [`Door`]. Freezing the screens and writing files is done on threads of their own.
use crate::geom::Area;
use crate::overlay::{self, End};
use crate::shots::{Picture, Shots};
use crate::store::{self, Store};
use crate::{clip, freeze, pin, png};
use mantel_kit::compose::Gfx;
use mantel_kit::system::{prepare_thread, Looks, System};
use mantel_protocol::look::Look;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Hears how something went that was asked for.
pub type Answer = Box<dyn FnOnce(std::result::Result<(), String>) + Send>;

pub enum Ask {
    /// Answered as soon as one can choose.
    Shoot(Answer),
    Frozen(Result<Shots>, Vec<Area>, Answer),
    /// A saved picture to the clipboard.
    Copy(PathBuf, Answer),
    CopyRead(std::result::Result<(Picture, Vec<u8>), String>, Answer),
    /// How the bar looks. Without it the settings of Windows count.
    Look(Option<Look>),
    /// How a capture ended. Its windows may still be fading.
    Ended(End),
    /// A file is there, or could not be written.
    Written,
    /// A pin was closed.
    Unpinned,
    Quit,
}

/// Reaches the thread with the windows from any other.
#[derive(Clone)]
pub struct Door {
    to: Sender<Ask>,
    window: isize,
}
impl Door {
    pub fn ask(&self, a: Ask) {
        // If it is gone, the program is ending, and nobody waits for the answer any more.
        if self.to.send(a).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.window as _)), WM_KNOCK, WPARAM(0), LPARAM(0));
            }
        }
    }
}
const WM_KNOCK: u32 = WM_APP + 1;

/// Hears what became of the captures.
pub trait Ear {
    /// There is a new picture in the store, or it could not be put there.
    fn saved(&self, _path: std::result::Result<PathBuf, String>) {}
    fn copied(&self, _ok: bool) {}
    fn failed(&self, _why: &str) {}
}

pub struct App {
    door: Door,
    asks: Receiver<Ask>,
    store: Arc<Mutex<Store>>,
    ear: Arc<dyn Ear + Send + Sync>,
    /// Made for a capture and gone when nothing is shown, because most of the memory hangs on it.
    gfx: Option<Rc<Gfx>>,
    system: System,
    look: Option<Look>,
    /// From the call until the frozen screens are gone again.
    capturing: bool,
    /// Files that are being written, and copies that are being made.
    writing: usize,
    /// End with the last capture, pin and file.
    once: bool,
}

impl App {
    /// On the thread that will have the windows.
    pub fn new(store: Arc<Mutex<Store>>, ear: Arc<dyn Ear + Send + Sync>, once: bool) -> Result<App> {
        prepare_thread()?;
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { lpfnWndProc: Some(knocked), hInstance: instance, lpszClassName: w!("Mantel.Capture.Door"), ..Default::default() };
            RegisterClassW(&class);
            // Only for messages: it is not on the desktop and can never be seen.
            let w = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None)?;
            let (to, asks) = channel();
            let door = Door { to, window: w.0 as isize };
            let bell = door.clone();
            pin::on_gone(Rc::new(move || bell.ask(Ask::Unpinned)));
            Ok(App { door, asks, store, ear, gfx: None, system: System::new()?, look: None, capturing: false, writing: 0, once })
        }
    }
    pub fn door(&self) -> Door {
        self.door.clone()
    }
    fn window(&self) -> HWND {
        HWND(self.door.window as _)
    }
    pub fn looks(&self) -> Looks {
        let own = self.system.looks();
        self.look.map_or(own, |l| own.like(&l))
    }

    /// Until somebody asks it to quit.
    pub fn run(mut self) -> Result<()> {
        unsafe {
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
                // Not in the window procedure: the dialog for a file also delivers messages, in the middle of something else.
                while let Ok(a) = self.asks.try_recv() {
                    self.handle(a);
                }
                self.rest();
            }
            pin::close_all();
            overlay::close();
            let _ = DestroyWindow(self.window());
        }
        Ok(())
    }
    /// Let go of what is not needed while nothing is shown.
    fn rest(&mut self) {
        if !self.capturing && !overlay::open() && !pin::any() {
            self.gfx = None;
            if self.once && self.writing == 0 {
                unsafe { PostQuitMessage(0) }
            }
        }
    }
    fn gfx(&mut self) -> Result<Rc<Gfx>> {
        if self.gfx.is_none() {
            self.gfx = Some(Gfx::new()?);
        }
        self.gfx.clone().ok_or_else(Error::empty)
    }

    fn handle(&mut self, a: Ask) {
        match a {
            Ask::Shoot(answer) => {
                if self.capturing || overlay::open() {
                    return answer(Err("A capture is already open.".into()));
                }
                self.capturing = true;
                let door = self.door();
                std::thread::spawn(move || {
                    let windows = freeze::windows();
                    let shots = freeze::freeze(&freeze::monitors());
                    door.ask(Ask::Frozen(shots, windows, answer));
                });
                // Meanwhile this thread gets ready. If it fails, it is tried again and reported then.
                let _ = self.gfx();
            }
            Ask::Frozen(shots, windows, answer) => {
                let looks = self.looks();
                let door = self.door();
                let shown = shots.and_then(|s| {
                    let gfx = self.gfx()?;
                    overlay::show(&gfx, s, windows, &looks, Box::new(move |end| door.ask(Ask::Ended(end))))
                });
                match shown {
                    Ok(()) => answer(Ok(())),
                    Err(e) => {
                        self.capturing = false;
                        let why = format!("The screen could not be captured: {}", e.message());
                        self.ear.failed(&why);
                        answer(Err(why));
                    }
                }
            }
            Ask::Ended(end) => {
                self.end(end);
                self.capturing = false;
            }
            Ask::Written => self.writing -= 1,
            Ask::Unpinned => {}
            Ask::Copy(path, answer) => {
                let door = self.door();
                std::thread::spawn(move || {
                    let read = png::load(&path).map_err(|e| e.message()).and_then(|p| Ok((p, std::fs::read(&path).map_err(|e| e.to_string())?)));
                    door.ask(Ask::CopyRead(read, answer));
                });
            }
            Ask::CopyRead(read, answer) => answer(read.and_then(|(p, file)| clip::picture(self.window(), &p, &file).map_err(|e| e.message()))),
            Ask::Look(l) => self.look = l,
            Ask::Quit => unsafe { PostQuitMessage(0) },
        }
    }

    fn end(&mut self, end: End) {
        match end {
            End::Discarded => {}
            End::Copy(p) => {
                // Not here, or the screens would stay in the way for as long as it takes.
                self.writing += 1;
                let (door, ear) = (self.door(), self.ear.clone());
                std::thread::spawn(move || {
                    let made = png::encode(&p).map_err(|e| e.message()).map(|file| (p, file));
                    door.ask(Ask::CopyRead(made, Box::new(move |r| ear.copied(r.is_ok()))));
                    door.ask(Ask::Written);
                });
            }
            End::Save(p) => {
                let store = self.store.clone();
                self.write(move || {
                    let mut s = store.lock().unwrap_or_else(|e| e.into_inner());
                    s.add(&p).map(|e| s.path(&e))
                });
            }
            End::SaveAs(p, path) => self.write(move || {
                let file = png::encode(&p).map_err(std::io::Error::other)?;
                store::write(&path, &file).map(|()| path)
            }),
            End::Pin(p, at, scale) => {
                if let Err(e) = self.gfx().and_then(|g| pin::show(&g, &p, at, scale)) {
                    self.ear.failed(&format!("The picture could not be pinned: {}", e.message()));
                }
            }
        }
    }
    fn write(&mut self, f: impl FnOnce() -> std::io::Result<PathBuf> + Send + 'static) {
        self.writing += 1;
        let (door, ear) = (self.door(), self.ear.clone());
        std::thread::spawn(move || {
            ear.saved(f().map_err(|e| e.to_string()));
            door.ask(Ask::Written);
        });
    }
}

unsafe extern "system" fn knocked(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // It only wakes the loop.
    unsafe { DefWindowProcW(w, m, wp, lp) }
}
