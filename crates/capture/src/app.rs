//! The program around the captures. One thread has everything with a window: the frozen screens, the pins and the clipboard. It
//! sleeps until somebody knocks on its [`Door`]. Freezing the screens and writing files is done on threads of their own.
use crate::geom::{Area, Screen};
use crate::overlay::{self, End};
use crate::shots::{Picture, Shots};
use crate::store::{self, Made, Store};
use crate::{clip, freeze, pin, png};
use mantel_kit::compose::Gfx;
use mantel_kit::system::{prepare_thread, Drawing, Looks, System};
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
    /// Draw on a saved picture. The file stays as it is. Answered as soon as one can draw.
    Draw(PathBuf, Answer),
    Loaded(Result<Picture>, Vec<Screen>, Answer),
    /// A saved picture to the clipboard.
    Copy(PathBuf, Answer),
    CopyRead(std::result::Result<(Picture, Vec<u8>), String>, Answer),
    /// A capture that ended with Copy, ready for the clipboard and the store.
    Take(std::result::Result<(Picture, Made), String>),
    /// How the bar looks. Without it the settings of Windows count.
    Look(Option<Look>),
    /// How a capture ended. Its windows may still be fading.
    Ended(End),
    /// What was asked for at the end of a capture is done, or could not be.
    Done(std::result::Result<(), String>),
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
    /// Asked for while the last capture was still being saved.
    next: Option<Answer>,
    /// End as soon as nothing is being written.
    quitting: bool,
    /// End with the last capture, pin and file.
    once: bool,
    /// The last one, because all the others may draw.
    _drawing: Drawing,
}

impl App {
    /// On the thread that will have the windows.
    pub fn new(store: Arc<Mutex<Store>>, ear: Arc<dyn Ear + Send + Sync>, once: bool) -> Result<App> {
        let drawing = prepare_thread()?;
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
            Ok(App { door, asks, store, ear, gfx: None, system: System::new()?, look: None, capturing: false, writing: 0, next: None, quitting: false, once, _drawing: drawing })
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
        if !self.capturing && !overlay::open() {
            if let Some(a) = self.next.take() {
                self.handle(Ask::Shoot(a));
            }
        }
        if self.quitting && self.writing == 0 {
            unsafe { PostQuitMessage(0) }
        }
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
                if self.quitting {
                    return answer(Err("Capture is ending.".into()));
                }
                if overlay::leaving() && self.next.is_none() {
                    self.next = Some(answer);
                    return;
                }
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
            Ask::Draw(path, answer) => {
                if self.quitting {
                    return answer(Err("Capture is ending.".into()));
                }
                if self.capturing || overlay::open() {
                    return answer(Err("A capture is already open.".into()));
                }
                self.capturing = true;
                let door = self.door();
                std::thread::spawn(move || {
                    let screens = freeze::monitors().iter().map(|m| m.screen).collect();
                    door.ask(Ask::Loaded(png::load(&path), screens, answer));
                });
                let _ = self.gfx();
            }
            Ask::Frozen(_, _, answer) | Ask::Loaded(_, _, answer) if self.quitting => answer(Err("Capture is ending.".into())),
            Ask::Frozen(shots, windows, answer) => {
                let looks = self.looks();
                let door = self.door();
                let shown = shots.and_then(|s| {
                    let gfx = self.gfx()?;
                    overlay::show(&gfx, s, windows, &looks, Rc::new(move |end| door.ask(Ask::Ended(end))))
                });
                self.shown(shown, "The screen could not be captured", answer);
            }
            Ask::Loaded(picture, screens, answer) => {
                let looks = self.looks();
                let door = self.door();
                let shown = picture.and_then(|p| {
                    let gfx = self.gfx()?;
                    overlay::draw_on(&gfx, p, &screens, &looks, Rc::new(move |end| door.ask(Ask::Ended(end))))
                });
                self.shown(shown, "The picture could not be opened", answer);
            }
            Ask::Ended(end) => self.end(end),
            Ask::Done(r) => {
                self.writing -= 1;
                self.settled(r);
            }
            Ask::Unpinned => {}
            Ask::Copy(path, answer) => {
                let door = self.door();
                std::thread::spawn(move || {
                    let read = png::load(&path).map_err(|e| e.message()).and_then(|p| Ok((p, std::fs::read(&path).map_err(|e| e.to_string())?)));
                    door.ask(Ask::CopyRead(read, answer));
                });
            }
            Ask::CopyRead(read, answer) => answer(read.and_then(|(p, file)| clip::picture(self.window(), &p, &file).map_err(|e| e.message()))),
            Ask::Take(made) => {
                let copied = made.and_then(|(p, made)| clip::picture(self.window(), &p, made.file()).map(|()| made).map_err(|e| e.message()));
                self.copied(copied);
            }
            Ask::Look(l) => {
                self.look = l;
                pin::round(self.looks().corners);
            }
            Ask::Quit => {
                self.quitting = true;
                pin::close_all();
                // A picture that is being saved is out of it already.
                overlay::close();
            }
        }
    }

    fn shown(&mut self, r: Result<()>, what: &str, answer: Answer) {
        self.capturing = r.is_ok();
        answer(r.map_err(|e| {
            let why = format!("{what}: {}", e.message());
            self.ear.failed(&why);
            why
        }));
    }
    /// If it failed, the capture is open again.
    fn settled(&mut self, r: std::result::Result<(), String>) {
        self.capturing = r.is_err() && !self.quitting;
        if let Some(a) = self.next.take_if(|_| r.is_err()) {
            a(Err("A capture is already open.".into()));
        }
        overlay::settled(r);
    }
    fn end(&mut self, end: End) {
        match end {
            // Only choosers, for recordings and for places, end like the other two.
            End::Discarded | End::Record { .. } | End::Places(_) => self.capturing = false,
            End::Copy(p) => {
                // Not here, or the screens would stay in the way for as long as it takes.
                self.writing += 1;
                let door = self.door();
                std::thread::spawn(move || door.ask(Ask::Take(aside(|| Made::of(&p).map(|made| (p, made)).map_err(|e| e.to_string())))));
            }
            End::Save(p) => {
                let store = self.store.clone();
                self.write("The picture could not be saved", move || {
                    // Others look into the store meanwhile, so it is not held while the files are made.
                    let made = Made::of(&p)?;
                    keep(&store, &made)
                });
            }
            End::SaveAs(p, path) => self.write("The picture could not be saved", move || {
                let file = png::encode(&p).map_err(std::io::Error::other)?;
                store::write(&path, &file).map(|()| path)
            }),
            End::Pin(p, at, scale) => {
                let corners = self.looks().corners;
                let r = self.gfx().and_then(|g| pin::show(&g, &p, at, scale, corners)).map_err(|e| format!("The picture could not be pinned: {}", e.message()));
                if let Err(why) = &r {
                    self.ear.failed(why);
                }
                self.settled(r);
            }
        }
    }
    /// What was copied is saved as well, so that it is in the library. Only after it was copied: whoever tries again after a failure
    /// should not have it twice.
    fn copied(&mut self, r: std::result::Result<Made, String>) {
        self.writing -= 1;
        self.ear.copied(r.is_ok());
        match r {
            Ok(made) => {
                let store = self.store.clone();
                self.write("The picture was copied, but could not be saved", move || keep(&store, &made));
            }
            Err(e) => self.settled(Err(format!("The picture could not be copied: {e}"))),
        }
    }
    fn write(&mut self, trouble: &'static str, f: impl FnOnce() -> std::io::Result<PathBuf> + Send + 'static) {
        self.writing += 1;
        let (door, ear) = (self.door(), self.ear.clone());
        std::thread::spawn(move || {
            let r = aside(|| f().map_err(|e| e.to_string()));
            let done = r.as_ref().map(drop).map_err(|e| format!("{trouble}: {e}"));
            ear.saved(r);
            door.ask(Ask::Done(done));
        });
    }
}
fn keep(store: &Mutex<Store>, made: &Made) -> std::io::Result<PathBuf> {
    let mut s = store.lock().unwrap_or_else(|e| e.into_inner());
    s.add(made).map(|e| s.path(&e))
}
/// Somebody waits for the outcome, so there is one in any case.
fn aside<T>(f: impl FnOnce() -> std::result::Result<T, String>) -> std::result::Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("Something is wrong in the program.".into()))
}

unsafe extern "system" fn knocked(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // It only wakes the loop.
    unsafe { DefWindowProcW(w, m, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::front::Front;
    use crate::geom::{area, Screen};
    use crate::overlay::bare;
    use crate::session::{Out, Tool};
    use crate::shots::Shot;
    use mantel_kit::shapes::color::rgb;
    use mantel_kit::{Key, Mods, Tokens};
    use std::time::Duration;

    struct Quiet;
    impl Ear for Quiet {}

    fn app(name: &str) -> (App, PathBuf) {
        let folder = std::env::temp_dir().join(format!("mantel-capture-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let store = Arc::new(Mutex::new(Store::open(&folder).unwrap()));
        (App::new(store, Arc::new(Quiet), false).unwrap(), folder)
    }
    /// A capture with one line on it, and no window.
    fn drawn(app: &mut App) {
        let gfx = app.gfx().unwrap();
        let shots = Shots::new(vec![Shot { screen: Screen { area: area(0, 0, 400, 300), scale: 1.0 }, bgra: vec![200; 400 * 300 * 4] }]);
        let mut f = Front::new(&gfx, overlay::session(&gfx, shots, vec![], (5, 5)), Tokens::new(true, rgb(0x8b7cff)), true).unwrap();
        let s = &mut f.session;
        for (tool, from, to) in [(Tool::Cursor, (10, 10), (200, 200)), (Tool::Line, (30, 30), (90, 90))] {
            s.tool = tool;
            s.down(from.0, from.1, Mods::default());
            s.up(to.0, to.1, Mods::default());
        }
        s.tool = Tool::Cursor;
        let door = app.door();
        bare::open(&gfx, f, Rc::new(move |end| door.ask(Ask::Ended(end))));
        app.capturing = true;
    }
    /// The end of the capture, and what becomes of the picture.
    fn two_asks(app: &mut App) {
        for _ in 0..2 {
            let a = app.asks.recv_timeout(Duration::from_secs(20)).unwrap();
            app.handle(a);
        }
    }

    #[test]
    fn what_was_drawn_is_kept_until_the_picture_is_saved() {
        let (mut app, folder) = app("kept");
        drawn(&mut app);
        // As if the disk were gone.
        std::fs::remove_dir_all(&folder).unwrap();
        bare::press(Out::Save);
        bare::faded();
        two_asks(&mut app);
        let (marks, trouble) = bare::state().expect("it is open again");
        assert_eq!(marks, 1);
        assert!(trouble.is_some_and(|t| t.starts_with("The picture could not be saved: ")));
        assert!(app.capturing && !overlay::leaving());
        std::fs::create_dir_all(&folder).unwrap();
        bare::press(Out::Save);
        assert!(overlay::leaving());
        bare::faded();
        assert!(overlay::open(), "nobody knows yet whether it is saved");
        two_asks(&mut app);
        assert!(!overlay::open() && !app.capturing);
        assert!(app.store.lock().unwrap().last().is_some());
        std::fs::remove_dir_all(&folder).unwrap();
    }
    /// The clipboard itself is left alone here: what it said is made up.
    #[test]
    fn what_is_copied_is_saved_once_and_only_then() {
        let (mut app, folder) = app("copied");
        let count = |app: &App| app.store.lock().unwrap().latest().files.len();
        let take = |app: &mut App| {
            bare::press(Out::Copy);
            bare::faded();
            let a = app.asks.recv_timeout(Duration::from_secs(20)).unwrap();
            app.handle(a);
            let Ask::Take(made) = app.asks.recv_timeout(Duration::from_secs(20)).unwrap() else { panic!("not to be copied") };
            made.unwrap().1
        };
        drawn(&mut app);
        take(&mut app);
        app.copied(Err("busy".into()));
        assert_eq!((count(&app), bare::state()), (0, Some((1, Some("The picture could not be copied: busy".into())))));
        let made = take(&mut app);
        app.copied(Ok(made));
        assert_eq!(app.writing, 1);
        let a = app.asks.recv_timeout(Duration::from_secs(20)).unwrap();
        app.handle(a);
        assert!(!overlay::open() && !app.capturing && app.writing == 0);
        assert_eq!(count(&app), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn nothing_is_discarded_beside_the_open_dialog_for_a_file() {
        let (mut app, folder) = app("dialog");
        drawn(&mut app);
        bare::key_while_asking(Key::Escape);
        assert!(overlay::open() && !overlay::leaving());
        assert_eq!(bare::state(), Some((1, None)));
        overlay::close();
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn it_does_not_end_before_the_picture_is_written() {
        let (mut app, folder) = app("quit");
        let file = folder.join("late");
        let to = file.clone();
        app.write("Not written", move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(&to, b"all of it").map(|()| to)
        });
        app.door().ask(Ask::Quit);
        app.run().unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"all of it");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
