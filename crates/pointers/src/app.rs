//! The one thread that has the pointers and the window with the settings. It sleeps until somebody asks for something or [`watch`] hears
//! something.
use crate::desk::Desk;
use crate::keeper::Keeper;
use crate::page::{Page, SIZE};
use crate::plan::{decide, look, offered, Look as Set, Settings, State};
use crate::watch::{self, Heard, Watch};
use mantel_kit::compose::Gfx;
use mantel_kit::system::{prepare_thread, Drawing};
use mantel_kit::window::{Options, Window};
use mantel_protocol::look::Look;
use mantel_protocol::Value;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::WindowsAndMessaging::*;

pub type Answer = Box<dyn FnOnce(std::result::Result<(), String>) + Send>;
/// Has Core keep a setting.
pub type Keep = Arc<dyn Fn(&str, Value) + Send + Sync>;

pub enum Ask {
    Open(Answer),
    /// The window was closed.
    Closed,
    Set(Settings),
    Look(Option<Look>),
    Keep(Keep),
    /// For the person, in the window.
    Trouble(String),
    Quit,
}
/// Reaches the thread from any other.
#[derive(Clone)]
pub struct Door {
    to: Arc<Mutex<Sender<Ask>>>,
    window: isize,
}
impl Door {
    pub fn ask(&self, a: Ask) {
        // If it is gone, the program is ending, and nobody waits for the answer any more.
        if self.to.lock().unwrap_or_else(|e| e.into_inner()).send(a).is_ok() {
            // SAFETY: no pointers.
            let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_NULL, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub settings: Settings,
    pub state: State,
    /// Whether to replace the style that is set in Windows is asked.
    pub offered: bool,
    /// How they would look, also while they are not shown.
    pub look: Set,
    pub trouble: Option<String>,
}

/// Several things often change at once, and a slider in the settings of Windows changes something with every step.
const DUE: usize = 1;
const DUE_MS: u32 = 250;
/// While the mouse moves over screens with different scaling, this is how often it is looked at.
const STEP: usize = 2;
const STEP_MS: u32 = 200;

pub struct App {
    door: Door,
    asks: Receiver<Ask>,
    window: HWND,
    desk: Box<dyn Desk>,
    keeper: Keeper,
    /// None if it is to hear nothing from Windows.
    watch: Option<Watch>,
    alone: bool,
    bar: Option<Look>,
    settings: Settings,
    /// Windows may put its own pointers back until [`DUE`], so nothing before that uses this up.
    again: bool,
    keep: Option<Keep>,
    face: Rc<RefCell<Face>>,
    page: Option<Window<Page>>,
    gfx: Option<Rc<Gfx>>,
    /// The last one, because all the others may draw.
    _drawing: Drawing,
}

impl App {
    /// On the thread that will have the pointers. `alone`: hear nothing from Windows.
    pub fn new(desk: impl FnOnce() -> Result<Box<dyn Desk>>, keeper: Keeper, alone: bool) -> Result<App> {
        let drawing = prepare_thread()?;
        let window = watch::window(alone)?;
        let (to, asks) = channel();
        let door = Door { to: Arc::new(Mutex::new(to)), window: window.0 as isize };
        let desk = desk()?;
        let settings = Settings::default();
        let face = Face { settings, state: State::Off, offered: false, look: look(&settings, &Default::default()), trouble: None };
        let mut app =
            App { door, asks, window, desk, keeper, watch: None, alone, bar: None, settings, again: false, keep: None, face: Rc::new(RefCell::new(face)), page: None, gfx: None, _drawing: drawing };
        // If the last one was ended by force and its helper as well, this puts the pointers back.
        app.settle(false);
        Ok(app)
    }
    pub fn door(&self) -> Door {
        self.door.clone()
    }

    /// Until somebody asks it to quit. Then the pointers are those of the person again.
    pub fn run(mut self) -> Result<()> {
        'all: loop {
            // SAFETY: the message lives through every call.
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            let mut busy = false;
            for h in watch::heard() {
                busy = true;
                self.hear(h);
            }
            while let Ok(a) = self.asks.try_recv() {
                busy = true;
                if matches!(a, Ask::Quit) {
                    break 'all;
                }
                self.handle(a);
            }
            if !busy {
                self.sleep();
            }
        }
        self.settings.on = false;
        self.settle(false);
        self.page = None;
        // SAFETY: ours, and nobody uses it any more.
        let _ = unsafe { DestroyWindow(self.window) };
        Ok(())
    }
    fn sleep(&mut self) {
        let places = self.watch.as_ref().map(|w| w.events()).unwrap_or_default();
        let helper = self.keeper.helper();
        let all: Vec<HANDLE> = places.iter().copied().chain(helper).collect();
        // SAFETY: the handles are open until something is changed below.
        let woke = unsafe { MsgWaitForMultipleObjectsEx(Some(&all), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        let i = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if i < places.len() {
            self.watch.iter_mut().for_each(|w| w.written(i));
            self.hear(Heard::Again);
        } else if i < all.len() {
            match self.keeper.helper_lost(&*self.desk) {
                Ok(()) => self.settle(true),
                Err(why) => {
                    // Or the next move of the mouse would try it again, and the one after that.
                    self.watch.iter_mut().for_each(|w| w.follow(false));
                    self.handle(Ask::Trouble(why));
                }
            }
        }
    }

    fn hear(&mut self, h: Heard) {
        match h {
            Heard::Time(DUE) => {
                watch::done(self.window, DUE);
                let again = std::mem::take(&mut self.again);
                self.settle(again);
            }
            Heard::Time(id) => {
                watch::done(self.window, id);
                // Hears the next move, if there is one.
                self.settle(false);
            }
            _ if !self.settings.on && self.page.is_none() => {}
            Heard::Moved => {
                // A mouse tells us of each of up to a thousand steps a second. The first is enough.
                self.watch.iter_mut().for_each(|w| w.follow(false));
                watch::later(self.window, STEP, STEP_MS);
            }
            Heard::Looks | Heard::Again => {
                self.again |= h == Heard::Again;
                watch::later(self.window, DUE, DUE_MS);
            }
        }
    }
    /// Shows what is to be shown now. `again`: also if nothing is different.
    fn settle(&mut self, again: bool) {
        let on = self.settings.on;
        if on != self.watch.is_some() && !self.alone {
            self.watch = on.then(|| Watch::new(self.window));
        }
        // Nobody needs to know anything about Windows for pointers that are off and not looked at.
        let facts = if on || self.page.is_some() { self.desk.facts(self.bar.as_ref()) } else { Default::default() };
        let state = decide(&self.settings, &facts);
        let done = self.keeper.settle(&*self.desk, state, again);
        let shown = matches!(state, State::On(_)) && done.is_ok();
        self.watch.iter_mut().for_each(|w| w.follow(shown && facts.mixed));
        let face = Face { settings: self.settings, state, offered: offered(&self.settings, &facts), look: look(&self.settings, &facts), trouble: done.err() };
        if *self.face.borrow() != face {
            self.face.replace(face);
            self.page.iter().for_each(|p| p.handle().repaint());
        }
    }

    fn handle(&mut self, a: Ask) {
        match a {
            Ask::Open(answer) => answer(self.open().map_err(|e| format!("The window could not be opened: {}", e.message()))),
            Ask::Closed => {
                self.page = None;
                self.gfx = None;
            }
            Ask::Set(s) => {
                self.settings = s;
                self.settle(false);
            }
            Ask::Look(l) => {
                self.bar = l;
                self.page.iter().for_each(|p| p.handle().look(l));
                self.settle(false);
            }
            Ask::Keep(k) => self.keep = Some(k),
            Ask::Trouble(t) => {
                self.face.borrow_mut().trouble = Some(t);
                self.page.iter().for_each(|p| p.handle().repaint());
            }
            Ask::Quit => {}
        }
    }
    fn open(&mut self) -> Result<()> {
        if let Some(p) = &self.page {
            p.show();
            return Ok(());
        }
        if self.gfx.is_none() {
            self.gfx = Some(Gfx::new()?);
        }
        let gfx = self.gfx.clone().ok_or_else(Error::empty)?;
        let (door, keep) = (self.door(), self.keep.clone());
        let page = Page::new(self.face.clone(), Box::new(move |key, v| keep.iter().for_each(|k| k(key, v.clone()))), Box::new(move || door.ask(Ask::Closed)));
        let k = 1.0 + (mantel_kit::system::System::new()?.looks().text_scale - 1.0) * 0.6;
        let size = (SIZE.0 * k, SIZE.1 * k);
        let window = Window::new(&gfx, Options { title: "Mouse pointers".into(), size, least: SIZE, resizable: false, look: self.bar, ..Options::default() }, page)?;
        window.show();
        self.page = Some(window);
        self.settle(false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::{Dry, Minder};
    use crate::draw::Image;
    use crate::plan::Facts;
    use crate::shapes::{Shape, ALL};

    /// With what it did, and whether a style is set in Windows.
    struct Counted(Arc<Mutex<Vec<&'static str>>>, bool);
    impl Desk for Counted {
        fn facts(&self, bar: Option<&Look>) -> Facts {
            Facts { own: self.1, ..Dry.facts(bar) }
        }
        fn set(&self, _: Shape, _: &[Image], _: u32) -> bool {
            self.0.lock().unwrap().push("set");
            true
        }
        fn back(&self) -> bool {
            self.0.lock().unwrap().push("back");
            true
        }
        fn helper(&self) -> std::result::Result<Box<dyn Minder>, String> {
            Dry.helper()
        }
    }
    /// Its window is only for messages, and its desk is made up.
    #[test]
    fn it_puts_the_pointers_back_when_it_is_asked_to_end() {
        let dir = std::env::temp_dir().join(format!("mantel-pointers-app-{}", std::process::id()));
        let did: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let app = App::new(|| Ok(Box::new(Counted(did.clone(), false))), Keeper::new(&dir).unwrap(), true).unwrap();
        let door = app.door();
        let other = std::thread::spawn(move || {
            let on = Settings { on: true, ..Settings::default() };
            door.ask(Ask::Set(on));
            door.ask(Ask::Set(on));
            std::thread::sleep(std::time::Duration::from_millis(50));
            door.ask(Ask::Quit);
        });
        app.run().unwrap();
        other.join().unwrap();
        let did = did.lock().unwrap();
        assert_eq!((did.len(), did.iter().filter(|d| **d == "back").count(), did.last()), (ALL.len() + 1, 1, Some(&"back")));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn the_style_of_windows_comes_back_when_the_choice_is_taken_back() {
        let dir = std::env::temp_dir().join(format!("mantel-pointers-instead-{}", std::process::id()));
        let did: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let mut app = App::new(|| Ok(Box::new(Counted(did.clone(), true))), Keeper::new(&dir).unwrap(), true).unwrap();
        let took = || std::mem::take(&mut *did.lock().unwrap());
        let on = Settings { on: true, ..Settings::default() };
        app.handle(Ask::Set(on));
        assert!(took().is_empty(), "what is set in Windows wins until the person says otherwise");
        assert!(app.face.borrow().offered);
        app.handle(Ask::Set(Settings { instead: true, ..on }));
        assert_eq!(took(), ["set"; ALL.len()]);
        // Another colour is chosen in Windows, which shows it.
        app.hear(Heard::Again);
        app.hear(Heard::Time(DUE));
        assert_eq!(took(), ["set"; ALL.len()], "ours stay");
        assert!(app.face.borrow().offered, "it can be taken back where it was given");
        app.handle(Ask::Set(on));
        assert_eq!(took(), ["back"]);
        app.handle(Ask::Set(Settings { instead: true, ..on }));
        took();
        app.door().ask(Ask::Quit);
        app.run().unwrap();
        assert_eq!(took(), ["back"]);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn nothing_in_between_uses_up_that_they_are_to_be_set_again() {
        let dir = std::env::temp_dir().join(format!("mantel-pointers-again-{}", std::process::id()));
        let did: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let mut app = App::new(|| Ok(Box::new(Counted(did.clone(), true))), Keeper::new(&dir).unwrap(), true).unwrap();
        let took = || std::mem::take(&mut *did.lock().unwrap());
        let on = Settings { on: true, instead: true, ..Settings::default() };
        app.handle(Ask::Set(on));
        took();
        // Another colour is chosen in Windows, which has not put its pointers there yet.
        app.hear(Heard::Again);
        app.hear(Heard::Time(STEP));
        app.handle(Ask::Set(on));
        app.handle(Ask::Look(None));
        assert!(took().is_empty(), "nothing is different");
        app.hear(Heard::Time(DUE));
        assert_eq!(took(), ["set"; ALL.len()]);
        app.hear(Heard::Time(DUE));
        assert!(took().is_empty(), "once");
        app.door().ask(Ask::Quit);
        app.run().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
