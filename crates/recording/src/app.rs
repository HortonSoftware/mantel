//! Everything of recording that has a window: choosing what is recorded, trimming, and the clipboard. One thread has all of it, and
//! sleeps until somebody knocks on its [`Door`]. Recording itself happens elsewhere, see [`crate::live`].
use crate::footage::Footage;
use crate::grab::Source;
use crate::live::{self, add, lock, Answer, Pick, Shelf};
use crate::peek::Card;
use crate::play::Speaker;
use crate::sound::Speak;
use crate::store::{Room, Store};
use crate::tape::Hear;
use crate::timeline;
use crate::trim::trim;
use crate::trimmer::{Page, Saving, LEAST, SIZE};
use mantel_capture::geom::{desktop, Area};
use mantel_capture::overlay::{self, End};
use mantel_capture::session::{self, Mode};
use mantel_capture::shots::Shots;
use mantel_capture::{clip, freeze};
use mantel_kit::compose::Gfx;
use mantel_kit::system::{prepare_thread, Drawing, Looks, System};
use mantel_kit::window::{Options, Window};
use mantel_protocol::look::Look;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

type Windows = Vec<(isize, Area)>;

pub enum Ask {
    /// Let the person choose, and then record that. Answered as soon as one can choose.
    Choose(Pick, Hear, Answer),
    Frozen(Result<Shots>, Windows, (Pick, Hear), Answer),
    /// How choosing ended. Its windows may still be fading.
    Ended(End),
    /// A recording to the clipboard, as a file.
    Copy(PathBuf, Answer),
    /// Opens the window for trimming.
    Trim(u64, Answer),
    /// It was closed.
    Trimmed(u64),
    /// Opens the window with the footage of background recording, which may become another one while it is open.
    Timeline(Footage, Shelf, Answer),
    /// It was closed.
    Lined,
    Look(Option<Look>),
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
                let _ = PostMessageW(Some(HWND(self.window as _)), WM_APP + 1, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub struct App {
    door: Door,
    asks: Receiver<Ask>,
    store: Arc<Mutex<Store>>,
    live: Sender<live::Ask>,
    /// Only there while something is shown, because most of the memory hangs on it.
    gfx: Option<Rc<Gfx>>,
    system: System,
    look: Option<Look>,
    /// From the call until the frozen screens are gone again.
    choosing: bool,
    windows: Windows,
    /// Recorded as soon as nothing of the choosing is left on the screen.
    chosen: Option<(Source, Hear)>,
    trims: Vec<(u64, Window<Page>)>,
    timeline: Option<Window<timeline::Page>>,
    /// The last one, because all the others may draw.
    _drawing: Drawing,
}

impl App {
    /// On the thread that will have the windows.
    pub fn new(store: Arc<Mutex<Store>>, live: Sender<live::Ask>) -> Result<App> {
        let drawing = prepare_thread()?;
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { lpfnWndProc: Some(knocked), hInstance: instance, lpszClassName: w!("Mantel.Recording.Door"), ..Default::default() };
            RegisterClassW(&class);
            // Only for messages: it is not on the desktop and can never be seen.
            let w = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None)?;
            let (to, asks) = channel();
            let door = Door { to, window: w.0 as isize };
            Ok(App { door, asks, store, live, gfx: None, system: System::new()?, look: None, choosing: false, windows: vec![], chosen: None, trims: vec![], timeline: None, _drawing: drawing })
        }
    }
    pub fn door(&self) -> Door {
        self.door.clone()
    }
    fn window(&self) -> HWND {
        HWND(self.door.window as _)
    }
    fn looks(&self) -> Looks {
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
                while let Ok(a) = self.asks.try_recv() {
                    self.handle(a);
                }
                self.rest();
            }
            overlay::close();
            self.trims.clear();
            self.timeline = None;
            let _ = DestroyWindow(self.window());
        }
        Ok(())
    }
    fn rest(&mut self) {
        if overlay::open() {
            return;
        }
        if let Some((source, hear)) = self.chosen.take() {
            // If it fails, the bar says why.
            let _ = self.live.send(live::Ask::Start(source, hear, Box::new(|_| {})));
        }
        if !self.choosing && self.trims.is_empty() && self.timeline.is_none() {
            self.gfx = None;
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
            Ask::Choose(pick, hear, answer) => {
                if self.choosing || overlay::open() {
                    return answer(Err("Something is being chosen already.".into()));
                }
                self.choosing = true;
                let door = self.door();
                std::thread::spawn(move || {
                    let windows = freeze::handles();
                    let shots = freeze::freeze(&freeze::monitors());
                    door.ask(Ask::Frozen(shots, windows, (pick, hear), answer));
                });
                // Meanwhile this thread gets ready. If it fails, it is tried again and reported then.
                let _ = self.gfx();
            }
            Ask::Frozen(shots, windows, (pick, hear), answer) => {
                let looks = self.looks();
                let door = self.door();
                let areas = windows.iter().map(|w| w.1).collect();
                self.windows = windows;
                let mode = [Mode::Area, Mode::Window, Mode::Screen][pick as usize];
                let hear = session::Hear { system: hear.system, microphone: hear.microphone };
                let shown = shots.and_then(|s| {
                    let gfx = self.gfx()?;
                    overlay::choose(&gfx, s, areas, &looks, (mode, hear), Rc::new(move |end| door.ask(Ask::Ended(end))))
                });
                if shown.is_err() {
                    self.choosing = false;
                }
                answer(shown.map_err(|e| format!("The screen could not be captured: {}", e.message())));
            }
            Ask::Ended(end) => {
                self.choosing = false;
                if let End::Record { area, mode, hear } = end {
                    let all = desktop(&freeze::monitors().iter().map(|m| m.screen).collect::<Vec<_>>());
                    self.chosen = Some((source(area, mode, &self.windows, all), Hear { system: hear.system, microphone: hear.microphone }));
                }
                self.windows.clear();
            }
            Ask::Copy(path, answer) => answer(clip::files(self.window(), &[&path]).map_err(|e| e.message())),
            Ask::Trim(id, answer) => {
                let r = self.trim(id).map_err(|e| format!("The recording could not be opened: {}", e.message()));
                answer(r);
            }
            Ask::Trimmed(id) => self.trims.retain(|t| t.0 != id),
            Ask::Timeline(f, shelf, answer) => {
                let r = self.line(f, shelf).map_err(|e| format!("The timeline could not be opened: {}", e.message()));
                answer(r);
            }
            // It can be open again by now.
            Ask::Lined => drop(self.timeline.take_if(|t| !there(t))),
            Ask::Look(l) => {
                self.look = l;
                self.timeline.iter().for_each(|t| t.handle().look(l));
                self.trims.iter().for_each(|t| t.1.handle().look(l));
            }
            Ask::Quit => unsafe { PostQuitMessage(0) },
        }
    }

    fn line(&mut self, f: Footage, shelf: Shelf) -> Result<()> {
        // One that was closed this very moment does not come back.
        if let Some(t) = self.timeline.as_ref().filter(|t| there(t)) {
            t.show();
            return Ok(());
        }
        let gfx = self.gfx()?;
        let (store, live, door) = (self.store.clone(), self.live.clone(), self.door());
        let forget = live.clone();
        let world = timeline::World {
            shelf,
            cards: Box::new(Card::default),
            speakers: Arc::new(|| Speak::new().ok().map(|s| Box::new(s) as Box<dyn Speaker>)),
            clip: Box::new(move |from, to, done| drop(live.send(live::Ask::Clip(from, to, done)))),
            forget: Box::new(move |answer| drop(forget.send(live::Ask::Forget(answer)))),
            show: Box::new(move |id| {
                let path = {
                    let s = lock(&store);
                    s.get(id).map(|e| s.path(e))
                };
                let _ = path.map(|p| crate::module::show(&p));
            }),
            closed: Box::new(move || door.ask(Ask::Lined)),
        };
        let page = timeline::Page::new(world, f);
        let news = page.news.clone();
        let window = Window::new(&gfx, Options { title: "Timeline".into(), size: timeline::SIZE, least: timeline::LEAST, look: self.look, ..Options::default() }, page)?;
        news.is(window.handle());
        // What was recorded in the last seconds is not on the disk yet.
        let _ = self.live.send(live::Ask::Fresh(Box::new(move || news.ring())));
        window.show();
        self.timeline = Some(window);
        Ok(())
    }

    fn trim(&mut self, id: u64) -> Result<()> {
        if let Some(t) = self.trims.iter().find(|t| t.0 == id) {
            t.1.show();
            return Ok(());
        }
        let (path, name, size, seconds, folder) = {
            let s = lock(&self.store);
            let e = s.get(id).ok_or_else(|| Error::new(E_FAIL, "it is not there any more"))?;
            (s.path(e), e.file.strip_suffix(".mp4").unwrap_or(&e.file).to_string(), (e.w, e.h), e.seconds, s.folder().to_path_buf())
        };
        let gfx = self.gfx()?;
        let (store, live, from, title) = (self.store.clone(), self.live.clone(), path.clone(), name.clone());
        let save = Box::new(move |cut, brought: Arc<crate::trimmer::Brought>, window: mantel_kit::window::Handle| {
            let (store, live, from, folder, name) = (store.clone(), live.clone(), from.clone(), folder.clone(), name.clone());
            std::thread::spawn(move || {
                let made = Room::new(&folder, &format!("{name} cut")).and_then(|room| {
                    let to = room.to.clone();
                    trim(&from, room, cut).map(|_| to)
                });
                match made.map_err(|e| e.to_string()).and_then(|to| add(&store, &to)) {
                    Ok(id) => {
                        let _ = live.send(live::Ask::New(id));
                        window.close();
                    }
                    Err(e) => {
                        brought.tell(Saving::Failed(format!("It could not be saved: {e}")));
                        window.repaint();
                    }
                }
            });
        });
        let door = self.door();
        let page = Page::new(&path, size, seconds, save, Box::new(move || door.ask(Ask::Trimmed(id))));
        let brought = page.brought.clone();
        let window = Window::new(&gfx, Options { title, size: SIZE, least: LEAST, look: self.look, ..Options::default() }, page)?;
        let handle = window.handle();
        std::thread::spawn(move || {
            // Without small pictures it can be trimmed as well.
            let _ = Page::read(&path, seconds, &brought, || handle.repaint());
        });
        window.show();
        self.trims.push((id, window));
        Ok(())
    }
}

/// What was meant with an area: a window if one was chosen and its edges were not pulled after that.
fn source(area: Area, mode: Mode, windows: &Windows, all: Area) -> Source {
    let window = windows.iter().find(|w| w.1.common(all) == Some(area)).filter(|_| mode == Mode::Window);
    window.map_or(Source::Area(area), |w| Source::Window(w.0))
}
fn there(w: &Window<timeline::Page>) -> bool {
    unsafe { IsWindow(Some(w.handle().hwnd())) }.as_bool()
}
/// The screen of the pointer.
pub fn here() -> Option<Source> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).ok()? };
    let all = freeze::monitors();
    let at = all.iter().position(|m| m.screen.area.contains(p.x, p.y)).unwrap_or(0);
    // The first one is the main one, which the replay looks at.
    all.get(at).map(|m| if at == 0 { Source::Main } else { Source::Area(m.screen.area) })
}

unsafe extern "system" fn knocked(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // It only wakes the loop.
    unsafe { DefWindowProcW(w, m, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_capture::geom::area;

    #[test]
    fn a_window_is_recorded_as_one_only_if_it_was_chosen_as_one() {
        let all = area(0, 0, 1000, 800);
        // The second one sticks out of the screen, and what is chosen does not.
        let w = vec![(7, area(10, 10, 300, 200)), (8, area(800, 100, 400, 300))];
        assert_eq!(source(area(10, 10, 300, 200), Mode::Window, &w, all), Source::Window(7));
        assert_eq!(source(area(800, 100, 200, 300), Mode::Window, &w, all), Source::Window(8));
        assert_eq!(source(area(10, 10, 300, 200), Mode::Area, &w, all), Source::Area(area(10, 10, 300, 200)));
        assert_eq!(source(area(10, 10, 301, 200), Mode::Window, &w, all), Source::Area(area(10, 10, 301, 200)));
    }

    /// True on a desktop that nobody sees. Called from elsewhere, it runs the test there in a process of its own, and is false once that
    /// went well.
    fn hidden(test: &str) -> bool {
        use windows::Win32::Foundation::{CloseHandle, SetHandleInformation, GENERIC_ALL, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0};
        use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
        use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW};
        use windows::Win32::System::Threading::*;
        const HIDDEN: &str = "MANTEL_RECORDING_HIDDEN";
        if std::env::var_os(HIDDEN).is_some() {
            return true;
        }
        let name = format!("mantel-recording-{}", std::process::id());
        let mut desk: Vec<u16> = format!("winsta0\\{name}\0").encode_utf16().collect();
        let mut line: Vec<u16> = format!("\"{}\" --exact {test} --nocapture\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
        let mut all: Vec<u16> = std::env::vars().chain([(HIDDEN.into(), "1".into())]).flat_map(|(k, v)| format!("{k}={v}\0").encode_utf16().collect::<Vec<_>>()).collect();
        all.push(0);
        // SAFETY: every structure lives through its call, and the desktop until the process has ended.
        unsafe {
            let desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
            // What goes wrong there is read here.
            let out = GetStdHandle(STD_ERROR_HANDLE).unwrap();
            let _ = SetHandleInformation(out, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
            let start =
                STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desk.as_mut_ptr()), dwFlags: STARTF_USESTDHANDLES, hStdOutput: out, hStdError: out, ..Default::default() };
            let mut p = PROCESS_INFORMATION::default();
            CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT, Some(all.as_ptr().cast()), None, &start, &mut p).unwrap();
            let ended = WaitForSingleObject(p.hProcess, 60_000);
            if ended != WAIT_OBJECT_0 {
                let _ = TerminateProcess(p.hProcess, 1);
            }
            let mut code = 1;
            let _ = GetExitCodeProcess(p.hProcess, &mut code);
            let _ = (CloseHandle(p.hThread), CloseHandle(p.hProcess), CloseDesktop(desktop));
            assert!(ended == WAIT_OBJECT_0 && code == 0, "it failed over there: {ended:?}, {code}");
        }
        false
    }
    #[test]
    fn the_timeline_opens_once_and_again_after_it_was_closed() {
        if !hidden("app::tests::the_timeline_opens_once_and_again_after_it_was_closed") {
            return;
        }
        let (footage, dir) = crate::clips::tests::made("app-timeline", &[(3, 320)], crate::footage::tests::ROOM);
        let store = Arc::new(Mutex::new(Store::open(&dir.0.join("videos")).unwrap()));
        let (live, asked) = channel();
        let app = App::new(store, live).unwrap();
        let door = app.door();
        let hand = std::thread::spawn(move || {
            let until = |what: &str, is: &dyn Fn() -> bool| {
                let t = std::time::Instant::now();
                while !is() {
                    assert!(t.elapsed() < std::time::Duration::from_secs(15), "{what}");
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            };
            let shelf: Shelf = Arc::new(Mutex::new(Some(footage.clone())));
            let open = || {
                let (tx, rx) = channel();
                door.ask(Ask::Timeline(footage.clone(), shelf.clone(), Box::new(move |r| tx.send(r).unwrap())));
                rx.recv_timeout(std::time::Duration::from_secs(15)).unwrap().unwrap();
                unsafe { FindWindowW(None, w!("Timeline")) }.unwrap()
            };
            let seen = |w: HWND| unsafe { IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() };
            let first = open();
            assert!(seen(first));
            assert!(matches!(asked.try_recv(), Ok(live::Ask::Fresh(_))), "it wants the last seconds as well");
            unsafe { PostMessageW(Some(first), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)) }.unwrap();
            until("it is minimised", &|| !seen(first));
            assert_eq!(open(), first, "the same one comes back");
            assert!(seen(first) && asked.try_recv().is_err());
            unsafe { PostMessageW(Some(first), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
            until("it is closed", &|| unsafe { FindWindowW(None, w!("Timeline")) }.is_err());
            assert!(seen(open()));
            door.ask(Ask::Quit);
        });
        // Whatever goes wrong there ends this process as well.
        let end = std::thread::spawn(move || {
            if hand.join().is_err() {
                std::process::exit(3);
            }
        });
        app.run().unwrap();
        end.join().unwrap();
    }
}
