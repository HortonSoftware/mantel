//! Listening to the right button and to the key for the menu, on a thread that does nothing else, because everything the mouse does
//! waits for it. The rule of what is held back is in [`crate::gate`]; here it meets Windows. Nothing of ours is in another process.
use crate::explorer::{self, away, class_of, files_in, files_with_focus, has_menu, windows_menu, Files, View};
use crate::gate::{Do, Gate, In};
use crate::pidl::What;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// On everything we play back, so that we know it again.
const MARK: usize = 0x4d4e_5531;
const WM_WORD: u32 = WM_APP + 1;
const GATE: usize = 1;
const LOOK: usize = 2;
/// Windows was needed so often in a row before we leave it alone for a while.
const MISSES: u32 = 3;
const REST: Duration = Duration::from_secs(60);

/// A menu that was asked for, with all that is known about it.
pub struct Found {
    pub menu: u64,
    pub place: Arc<View>,
    pub what: What,
    pub at: (i32, i32),
    pub extended: bool,
    /// By a key, so the first line gets the focus.
    pub keys: bool,
}
/// What the one who shows the menus hears.
pub trait Hears: Send + Sync {
    fn found(&self, f: Found);
    /// Ours may go onto the screen now.
    fn show(&self, menu: u64);
    /// It has become the menu of Windows.
    fn given(&self, menu: u64);
    /// Take the keyboard: the key is still down, and going up it would open the menu of Windows.
    fn catch(&self);
    /// A button went down while a menu is open.
    fn pressed(&self, at: (i32, i32));
}
/// What is done to the real computer.
pub trait Hands: Send {
    fn play(&self, at: (i32, i32), up: bool);
    fn key(&self, files: Files);
}
pub struct Real;
impl Hands for Real {
    fn play(&self, at: (i32, i32), up: bool) {
        // SAFETY: plain numbers, and the size is that of one of them.
        unsafe {
            let mut now = POINT::default();
            let _ = GetCursorPos(&mut now);
            let left = GetSystemMetrics(SM_SWAPBUTTON) != 0;
            let (down, rise) = if left { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) } else { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) };
            let screen = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|i| GetSystemMetrics(i));
            let go = |p: (i32, i32)| {
                let (x, y) = absolute(p, screen);
                (MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, x, y)
            };
            let mut all = vec![(down, 0, 0)];
            if up {
                all.push((rise, 0, 0));
            }
            if (now.x, now.y) != at {
                all.insert(0, go(at));
                all.push(go((now.x, now.y)));
            }
            let all: Vec<INPUT> =
                all.into_iter().map(|(f, dx, dy)| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, dwFlags: f, dwExtraInfo: MARK, ..Default::default() } } }).collect();
            SendInput(&all, size_of::<INPUT>() as i32);
        }
    }
    fn key(&self, files: Files) {
        // SAFETY: a window that is gone is no harm.
        unsafe {
            let _ = SetForegroundWindow(files.root());
        }
        windows_menu(files.list(), None);
    }
}
/// A pixel of all screens together in the units of SendInput, in the middle of the pixel.
fn absolute((x, y): (i32, i32), [left, top, w, h]: [i32; 4]) -> (i32, i32) {
    let one = |v: i32, from: i32, size: i32| (((v - from) as i64 * 65536 + 32768) / size.max(1) as i64) as i32;
    (one(x, left, w), one(y, top, h))
}

/// Which menus are settled. Whoever takes one first shows it: us or Windows, but never both and never none.
#[derive(Clone, Default)]
pub struct Ticket(Arc<AtomicU64>);
impl Ticket {
    pub fn take(&self, menu: u64) -> bool {
        self.0.fetch_max(menu, AcqRel) < menu
    }
    pub fn settled(&self, menu: u64) -> bool {
        self.0.load(Acquire) >= menu
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mouse {
    Down((i32, i32)),
    Up((i32, i32)),
    Move((i32, i32)),
    /// Any other button, down.
    Other((i32, i32)),
}
pub enum Word {
    /// From the one who shows: ready, shown, or not possible.
    Gate(In),
    /// A menu of ours is on the screen.
    Open(bool),
    /// The tests play the mouse.
    Mouse(Mouse),
    Key(Files),
    Quit,
}
/// How the others talk to the thread.
#[derive(Clone)]
pub struct Line {
    to: Sender<Word>,
    window: isize,
}
impl Line {
    pub fn say(&self, w: Word) {
        let _ = self.to.send(w);
        // SAFETY: a message without anything in it.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.window as _)), WM_WORD, WPARAM(0), LPARAM(0));
        }
    }
}

struct Job {
    menu: u64,
    files: Files,
    /// `None`: by a key.
    at: Option<(i32, i32)>,
    extended: bool,
}
struct Front {
    gate: Gate,
    hears: Arc<dyn Hears>,
    hands: Box<dyn Hands>,
    ticket: Ticket,
    eyes: Sender<Job>,
    /// Explorer was asked and has not answered.
    busy: Arc<AtomicBool>,
    files: Option<Files>,
    /// The same for the key. Apart, because a click elsewhere may come before the key is settled.
    keyed: Option<Files>,
    shift: bool,
    open: bool,
    misses: u32,
    rest: Option<Instant>,
    window: HWND,
    words: Receiver<Word>,
    /// Off in tests: nothing is listened to.
    real: bool,
    hook: HHOOK,
    hooked: Option<Instant>,
    keys: bool,
    /// Whose changes of focus we hear of: the process of Explorer that was last in front. There may be several, and each may start anew.
    focus: Option<(u32, HWINEVENTHOOK)>,
}
thread_local! {
    static FRONT: RefCell<Option<Front>> = const { RefCell::new(None) };
    /// Moves are of interest. Beside the rest, because it is asked for every single one.
    static HOLDS: Cell<bool> = const { Cell::new(false) };
}
fn with<T>(f: impl FnOnce(&mut Front) -> T) -> Option<T> {
    FRONT.with(|x| x.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Something else is going on that wants the button for itself: an open menu, or something that is being pulled.
fn others_have_it(files: &Files) -> bool {
    // SAFETY: the structure knows its size.
    unsafe {
        let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let front = GetGUIThreadInfo(0, &mut i).is_ok() && (i.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0 | GUI_INMOVESIZE.0) != 0 || !i.hwndCapture.is_invalid());
        front || has_menu(files.list())
    }
}
fn put(i: In) -> bool {
    let (mut does, mut kept) = (vec![], false);
    with(|f| {
        kept = f.gate.put(i, &mut does);
        HOLDS.set(f.gate.holds());
    });
    // Played input comes back to us while it is being played, so nothing may be held on to here.
    does.into_iter().for_each(carry_out);
    kept
}
fn carry_out(d: Do) {
    let play = with(|f| {
        match d {
            Do::Ask { menu, at } => f.look(menu, Some(at)),
            Do::AskKey { menu } => {
                f.hears.catch();
                f.look(menu, None);
            }
            Do::Show(menu) => f.hears.show(menu),
            Do::Timer(ms) => {
                // SAFETY: a timer of our own window.
                unsafe { SetTimer(Some(f.window), GATE, ms, None) };
            }
            Do::NoTimer => drop(unsafe { KillTimer(Some(f.window), GATE) }),
            Do::Play { menu, .. } | Do::PlayKey { menu } => {
                let mine = f.ticket.take(menu);
                if mine {
                    f.hears.given(menu);
                }
                return mine;
            }
        }
        false
    });
    if play != Some(true) {
        return;
    }
    // Taken out for the time, as playing calls us again.
    let Some((hands, files)) = with(|f| (std::mem::replace(&mut f.hands, Box::new(Still)), f.keyed)) else { return };
    match (d, files) {
        (Do::Play { at, up, .. }, _) => hands.play(at, up),
        (Do::PlayKey { .. }, Some(files)) => hands.key(files),
        _ => {}
    }
    with(|f| f.hands = hands);
}
struct Still;
impl Hands for Still {
    fn play(&self, _: (i32, i32), _: bool) {}
    fn key(&self, _: Files) {}
}

/// True: nobody else gets it.
fn mouse(m: Mouse) -> bool {
    match m {
        Mouse::Move(at) => HOLDS.get() && put(In::Move { at }),
        Mouse::Up(_) => put(In::Up),
        Mouse::Other(at) => {
            tell_open(at);
            put(In::Other)
        }
        Mouse::Down(at) => {
            tell_open(at);
            let ours = with(|f| f.ours(at)).unwrap_or(false);
            put(In::Down { at, ours })
        }
    }
}
fn tell_open(at: (i32, i32)) {
    with(|f| {
        // It may be coming up at this very moment.
        if f.open || f.gate.shows() {
            f.hears.pressed(at);
        }
    });
}
fn late() {
    // A button that is held for long is no fault of ours.
    with(|f| {
        if f.gate.holds() {
            return;
        }
        f.misses += 1;
        if f.misses >= MISSES {
            (f.misses, f.rest) = (0, Some(Instant::now() + REST));
        }
    });
    put(In::Late);
}
/// Look anew at what has to be listened to.
fn listen(again: bool) {
    // SAFETY: no pointers.
    let going = HOLDS.get() && with(|f| f.real && fills_its_screen(unsafe { GetForegroundWindow() })) == Some(true);
    if going {
        // The button going up would not reach us any more. As long as it is down, Explorer can have the press.
        put(In::Other);
    }
    with(|f| f.listen(again));
}
/// What is missing of a key that we took for nothing, with whether it goes down. What the hand still holds is not let go of for it.
fn missing(hot: usize, held: impl Fn(VIRTUAL_KEY) -> bool) -> Vec<(VIRTUAL_KEY, bool)> {
    let key = if hot == 3 { VK_F10 } else { VK_APPS };
    let shift = hot != 1 && !held(VK_SHIFT);
    let all = [(VK_SHIFT, true, shift), (key, true, true), (key, false, !held(key)), (VK_SHIFT, false, shift)];
    all.into_iter().filter(|a| a.2).map(|a| (a.0, a.1)).collect()
}
/// The key was pressed where no files have the keyboard, such as in the address bar or in a name being written. Whoever has it gets it.
fn give_key_back(hot: usize) {
    // SAFETY: plain numbers, and the size is that of one of them.
    unsafe {
        let all: Vec<INPUT> = missing(hot, |k| GetAsyncKeyState(k.0 as i32) < 0)
            .into_iter()
            .map(|(k, down)| {
                let up = if down { Default::default() } else { KEYEVENTF_KEYUP };
                let far = if k == VK_APPS { KEYEVENTF_EXTENDEDKEY } else { Default::default() };
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: k, wScan: MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_VSC) as u16, dwFlags: up | far, dwExtraInfo: MARK, ..Default::default() } },
                }
            })
            .collect();
        SendInput(&all, size_of::<INPUT>() as i32);
    }
}
/// `extended`: with the Shift of Shift+menu key. That of Shift+F10 only makes it the key for the menu.
fn key(files: Files, extended: bool) {
    let free = with(|f| {
        (f.keyed, f.shift) = (Some(files), extended);
        // While Explorer does not answer it is best left alone, also by us.
        !f.busy.load(Acquire) && !f.resting()
    });
    if free == Some(true) {
        put(In::Key);
    } else if let Some(hands) = with(|f| std::mem::replace(&mut f.hands, Box::new(Still))) {
        hands.key(files);
        with(|f| f.hands = hands);
    }
}

impl Front {
    fn resting(&mut self) -> bool {
        self.rest = self.rest.filter(|r| Instant::now() < *r);
        self.rest.is_some()
    }
    fn ours(&mut self, at: (i32, i32)) -> bool {
        // SAFETY: no pointers.
        let down = |k: VIRTUAL_KEY| self.real && unsafe { GetAsyncKeyState(k.0 as i32) } < 0;
        let shift = down(VK_SHIFT);
        if down(VK_CONTROL) || down(VK_MENU) || self.busy.load(Acquire) || self.resting() {
            return false;
        }
        // SAFETY: no pointers.
        let found = files_in(unsafe { WindowFromPoint(POINT { x: at.0, y: at.1 }) }).filter(|f| !others_have_it(f));
        let Some(files) = found else { return false };
        self.files = Some(files);
        self.shift = shift;
        true
    }
    fn look(&mut self, menu: u64, at: Option<(i32, i32)>) {
        let Some(files) = (if at.is_some() { self.files } else { self.keyed }) else { return };
        self.busy.store(true, Release);
        let _ = self.eyes.send(Job { menu, files, at, extended: self.shift });
    }
    /// Listen to what is needed now. A game that fills its screen gets the mouse without us in between.
    fn listen(&mut self, again: bool) {
        if !self.real {
            return;
        }
        // SAFETY: the hook and the keys belong to this thread.
        unsafe {
            let front = GetForegroundWindow();
            let full = fills_its_screen(front);
            // Windows takes a hook away that was too slow once too often, and tells nobody. So it is put up anew now and then.
            let old = again && self.hooked.is_some_and(|h| h.elapsed() > Duration::from_secs(60)) && !HOLDS.get();
            if self.hooked.is_some() && (full || old) {
                let _ = UnhookWindowsHookEx(self.hook);
                self.hooked = None;
            }
            if self.hooked.is_none() && !full {
                if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), GetModuleHandleW(None).ok().map(Into::into), 0) {
                    (self.hook, self.hooked) = (h, Some(Instant::now()));
                }
            }
            if let Some(p) = explorer::explorer_of(front).filter(|p| self.focus.is_none_or(|f| f.0 != *p)) {
                self.deaf();
                let h = SetWinEventHook(EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS, None, Some(on_event), p, 0, WINEVENT_OUTOFCONTEXT);
                self.focus = (!h.is_invalid()).then_some((p, h));
            }
        }
        self.want_keys(files_with_focus().is_some());
    }
    /// No more changes of focus.
    fn deaf(&mut self) {
        if let Some((_, h)) = self.focus.take() {
            // SAFETY: it was set on this thread. If its process is gone, so is it.
            let _ = unsafe { UnhookWinEvent(h) };
        }
    }
    fn want_keys(&mut self, keys: bool) {
        if std::mem::replace(&mut self.keys, keys) == keys {
            return;
        }
        for (i, (m, k)) in [(MOD_NOREPEAT, VK_APPS), (MOD_SHIFT | MOD_NOREPEAT, VK_APPS), (MOD_SHIFT | MOD_NOREPEAT, VK_F10)].into_iter().enumerate() {
            // If somebody else has them, Windows' menu comes as ever.
            // SAFETY: the keys belong to this thread.
            let _ = unsafe {
                if keys {
                    RegisterHotKey(Some(self.window), i as i32 + 1, m, k.0 as u32)
                } else {
                    UnregisterHotKey(Some(self.window), i as i32 + 1)
                }
            };
        }
    }
}
fn fills_its_screen(w: HWND) -> bool {
    // SAFETY: the structures know their sizes.
    unsafe {
        if w.is_invalid() || matches!(class_of(w).as_str(), "Progman" | "WorkerW" | "CabinetWClass") || GetWindowLongW(w, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        let (mut r, mut i) = (RECT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
        let known = GetWindowRect(w, &mut r).is_ok() && GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut i).as_bool();
        let m = i.rcMonitor;
        known && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the structure is the one that belongs to this hook.
    unsafe {
        let m = w.0 as u32;
        if code == HC_ACTION as i32 && (m != WM_MOUSEMOVE || HOLDS.get()) {
            let i = &*(l.0 as *const MSLLHOOKSTRUCT);
            // What Windows makes of a finger or a pen is left to Windows, and what we play back is not heard twice.
            let foreign = i.dwExtraInfo == MARK || i.dwExtraInfo & 0xffff_ff00 == 0xff51_5700;
            let at = (i.pt.x, i.pt.y);
            let what = match m {
                WM_MOUSEMOVE => Some(Mouse::Move(at)),
                WM_RBUTTONDOWN => Some(Mouse::Down(at)),
                WM_RBUTTONUP => Some(Mouse::Up(at)),
                WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => Some(Mouse::Other(at)),
                _ => None,
            };
            if !foreign && what.is_some_and(mouse) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
fn look_later() {
    // SAFETY: a timer of our own window.
    with(|f| unsafe { SetTimer(Some(f.window), LOOK, 3000, None) });
}
unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    listen(event == EVENT_SYSTEM_FOREGROUND);
    if event == EVENT_SYSTEM_FOREGROUND {
        // A game may take the whole screen only a while after it came to the front.
        look_later();
    }
}
unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_WORD => {
            while let Some(Some(word)) = with(|f| f.words.try_recv().ok()) {
                match word {
                    Word::Gate(i) => {
                        if matches!(i, In::Shown(_)) {
                            with(|f| f.misses = 0);
                        }
                        put(i);
                    }
                    Word::Open(o) => drop(with(|f| f.open = o)),
                    Word::Mouse(m) => drop(mouse(m)),
                    Word::Key(files) => key(files, false),
                    // SAFETY: ends the loop of this thread.
                    Word::Quit => unsafe { PostQuitMessage(0) },
                }
            }
        }
        WM_TIMER if a.0 == GATE => {
            // SAFETY: our own timer.
            let _ = unsafe { KillTimer(Some(w), GATE) };
            late();
        }
        WM_TIMER if a.0 == LOOK => {
            // SAFETY: our own timer.
            let _ = unsafe { KillTimer(Some(w), LOOK) };
            listen(false);
        }
        WM_HOTKEY => match files_with_focus() {
            Some(files) => key(files, a.0 == 2),
            None => {
                // Not ours any more, or it would come back to us.
                with(|f| f.want_keys(false));
                give_key_back(a.0);
                look_later();
            }
        },
        // SAFETY: as Windows calls it.
        _ => return unsafe { DefWindowProcW(w, m, a, l) },
    }
    LRESULT(0)
}

/// Listens for as long as it is there.
pub struct Hook {
    pub line: Line,
    pub ticket: Ticket,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Hook {
    /// `real`: with the mouse and the keys of the person. Otherwise only what it is told counts.
    pub fn start(hears: Arc<dyn Hears>, hands: Box<dyn Hands>, real: bool) -> Result<Hook> {
        let (to, words) = channel();
        let (tell, told) = channel();
        let ticket = Ticket::default();
        let t = ticket.clone();
        let thread = std::thread::spawn(move || {
            // SAFETY: windows, hooks and timers all belong to this thread and are taken down on it.
            unsafe {
                let made = (|| {
                    let c = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: GetModuleHandleW(None)?.into(), lpszClassName: w!("Mantel.Menu.Hook"), ..Default::default() };
                    RegisterClassW(&c);
                    CreateWindowExW(Default::default(), c.lpszClassName, w!(""), Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(c.hInstance), None)
                })();
                let window = match made {
                    Ok(w) => w,
                    Err(e) => return drop(tell.send(Err(e))),
                };
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                let busy = Arc::new(AtomicBool::new(false));
                let slack = (GetSystemMetrics(SM_CXDRAG).max(1), GetSystemMetrics(SM_CYDRAG).max(1));
                let mut f = Front {
                    gate: Gate::new(slack),
                    eyes: eyes(hears.clone(), busy.clone(), t.clone(), Line { to: to.clone(), window: window.0 as isize }),
                    hears,
                    hands,
                    ticket: t,
                    busy,
                    files: None,
                    keyed: None,
                    shift: false,
                    open: false,
                    misses: 0,
                    rest: None,
                    window,
                    words,
                    real,
                    hook: HHOOK::default(),
                    hooked: None,
                    keys: false,
                    focus: None,
                };
                f.listen(false);
                FRONT.set(Some(f));
                let front = real.then(|| SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT));
                let _ = tell.send(Ok(Line { to, window: window.0 as isize }));
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
                // Whatever is still held back goes to Explorer.
                put(In::Other);
                late();
                if let Some(e) = front {
                    let _ = UnhookWinEvent(e);
                }
                if let Some(mut f) = FRONT.take() {
                    f.deaf();
                    if f.hooked.is_some() {
                        let _ = UnhookWindowsHookEx(f.hook);
                    }
                }
                // With the window its keys and timers are gone.
                let _ = DestroyWindow(window);
            }
        });
        let line = told.recv().map_err(|_| Error::from(E_FAIL))??;
        Ok(Hook { line, ticket, thread: Some(thread) })
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        self.line.say(Word::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Finds what lies under the pointer and chooses it, but only while the menu is still wanted: finding may take long, and once Windows has
/// been given the click, the person may have chosen something else.
fn pick<T>(ticket: &Ticket, menu: u64, find: impl FnOnce() -> Option<T>, choose: impl FnOnce(&T) -> Option<()>) -> Option<T> {
    let found = find().filter(|_| !ticket.settled(menu))?;
    choose(&found)?;
    Some(found)
}
/// The thread that asks Explorer. If Explorer hangs, only this one does, and until it is back all clicks pass.
fn eyes(hears: Arc<dyn Hears>, busy: Arc<AtomicBool>, ticket: Ticket, line: Line) -> Sender<Job> {
    let (to, jobs) = channel::<Job>();
    away(move || {
        let Some(a) = explorer::automation() else { return };
        // The first question of all takes the longest.
        // SAFETY: an ordinary call.
        let _ = unsafe { a.GetRootElement() };
        let mut last: Option<Arc<View>> = None;
        for j in jobs {
            if ticket.settled(j.menu) {
                busy.store(false, Release);
                continue;
            }
            // The folder in a window changes, and so does its view. The same one is only asked whether it is still there.
            let known = last.take().filter(|v| v.files == j.files && v.still_there());
            let found = known.or_else(|| View::find(j.files).map(Arc::new)).and_then(|v| {
                last = Some(v.clone());
                let (at, what) = match j.at {
                    Some(at) => {
                        let hit = pick(&ticket, j.menu, || v.hit(&a, at), |h| v.choose(h).ok())?;
                        // Somebody may have chosen something else since.
                        (at, v.what().filter(|w| v.is_for(&hit, w))?)
                    }
                    None => (v.focused()?, v.what()?),
                };
                Some(Found { menu: j.menu, what, place: v, at, extended: j.extended, keys: j.at.is_none() })
            });
            match found {
                Some(f) => hears.found(f),
                None => line.say(Word::Gate(In::No(j.menu))),
            }
            busy.store(false, Release);
        }
    });
    to
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_is_taken_once() {
        let t = Ticket::default();
        assert!(t.take(1) && !t.take(1));
        assert!(t.take(3) && !t.take(2), "an older one is over");
        let all: Vec<_> = (0..8).map(|_| t.clone()).map(|t| std::thread::spawn(move || (4..2000).filter(|m| t.take(*m)).count())).collect();
        assert!(all.into_iter().map(|t| t.join().unwrap()).sum::<usize>() <= 1996);
    }
    #[test]
    fn nothing_is_chosen_for_a_click_that_was_given_back() {
        let t = Ticket::default();
        let chosen = Cell::new(0);
        let choose = |n: &i32| {
            chosen.set(*n);
            Some(())
        };
        assert_eq!((pick(&t, 1, || Some(7), choose), chosen.get()), (Some(7), 7));
        // Explorer answers only after the menu of Windows was asked for.
        let slow = || {
            t.take(2);
            Some(8)
        };
        assert_eq!((pick(&t, 2, slow, choose), chosen.get()), (None, 7));
        assert!(t.settled(1) && t.settled(2) && !t.settled(3));
    }
    #[test]
    fn a_key_taken_for_nothing_is_given_back_once() {
        let all = |hot, held: &[VIRTUAL_KEY]| missing(hot, |k| held.contains(&k));
        assert_eq!(all(1, &[VK_APPS]), [(VK_APPS, true)], "the hand lets go of it");
        assert_eq!(all(1, &[]), [(VK_APPS, true), (VK_APPS, false)]);
        assert_eq!(all(3, &[VK_SHIFT, VK_F10]), [(VK_F10, true)]);
        assert_eq!(all(3, &[]), [(VK_SHIFT, true), (VK_F10, true), (VK_F10, false), (VK_SHIFT, false)]);
        assert_eq!(all(2, &[VK_SHIFT]), [(VK_APPS, true), (VK_APPS, false)]);
    }
    #[test]
    fn a_point_of_the_screens_keeps_its_place() {
        // What Windows makes of it again, on screens to the left of and above the first one.
        let screens = [-1920, -300, 1920 + 3840, 2160 + 300];
        for p in [(-1920, -300), (-1, 5), (0, 0), (1234, 999), (3839, 2159)] {
            let (x, y) = absolute(p, screens);
            let back = |v: i32, from: i32, size: i32| (v as i64 * size as i64 / 65536) as i32 + from;
            assert_eq!((back(x, screens[0], screens[2]), back(y, screens[1], screens[3])), p);
        }
    }
}
