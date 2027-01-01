//! One ordinary window: it can be moved, resized, snapped and minimised like any other, but is made of the same glass as the bar.
//!
//! The window procedure only writes down what happened and posts one message. Its handling comes later, in one place, so nothing
//! re-enters the program halfway through a change. That message is also delivered while Windows runs a loop of its own, as it does
//! as long as somebody resizes the window.
use crate::corners;
use crate::dropped::{self, Answer, Held};
use crate::record::*;
use crate::stage::Stage;
use crate::state::*;
use crate::system::System;
use crate::tokens::{Height, Ink, Space, Tokens, Type};
use crate::ui::Ui;
use crate::uia::{Ask, Shared, Tree};
use mantel_protocol::look::{Accent, Look, Theme};
use smooth_compose::Gfx;
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Accessibility::{UiaReturnRawElementProvider, UiaRootObjectId};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

/// What a program has to say about its window.
pub trait App: 'static {
    type Action: Clone + 'static;
    /// Draw into `area`, which lies below the title. Called again whenever something may look different, so it changes nothing.
    fn view(&mut self, ui: &mut Ui<Self::Action>, area: Rect);
    fn act(&mut self, act: Act<Self::Action>, st: &mut State, window: Handle);
    /// Once before each painting. Here a program takes in what is new, and moves scrolling and focus along with it.
    fn before(&mut self, _st: &mut State, _window: Handle) {}
    /// What the window is called now, if that changes. Asked after [`App::before`].
    fn title(&self) -> Option<String> {
        None
    }
    /// A key that no control had a use for, such as a letter for the field with the focus. True if it changed something.
    fn key(&mut self, _key: Key, _mods: Mods, _st: &mut State, _window: Handle) -> bool {
        false
    }
    /// The wheel was turned at a point where nothing scrolls, or with Shift or sideways anywhere. `by` is in units of the view, and positive
    /// is down, or to the right if `mods` say Shift. True if it changed something; if not, Shift with the wheel scrolls like the wheel.
    fn wheel(&mut self, _x: f32, _y: f32, _by: f32, _mods: Mods, _st: &mut State) -> bool {
        false
    }
    /// The window can be seen now, or not any more because it was minimised or hidden. While it cannot, the view is not called.
    fn seen(&mut self, _yes: bool) {}
    /// A drive or a device has come or gone.
    fn devices(&mut self) {}
    /// Put what paints itself, such as a video, into this visual, in pixels, with `scale` of them to a unit. Called after each view.
    fn guests(&mut self, _gfx: &Rc<Gfx>, _place: &ContainerVisual, _scale: f32) {}
    /// A context menu is wanted for something, at this point. Show it with [`Ui::popup`].
    fn menu(&mut self, _id: Id, _action: Self::Action, _x: f32, _y: f32) {}
    /// Something is being pulled out of the window. Whoever wants to give it to other programs does all of it here, until it is let go.
    fn drag(&mut self, _id: Id, _action: Self::Action, _st: &mut State, _window: Handle) {}
    /// Asked for after each batch of input: something that runs a loop of its own, such as pulling files out. While it does, the window
    /// goes on as always, which it does not inside of any other call.
    fn late(&mut self) -> Option<Box<dyn FnOnce()>> {
        None
    }
    /// The middle button of the mouse was pressed and let go on something.
    fn middle(&mut self, _action: Self::Action, _st: &mut State, _window: Handle) {}
    /// Files are held over the window, and `over` is what lies there. Asked again and again until they leave or are let go, also while the
    /// pointer rests. Only after [`Window::take_files`].
    fn held(&mut self, _files: &Held, _over: Option<Self::Action>, _st: &mut State) -> Answer {
        Answer::default()
    }
    /// They have left, or it was called off.
    fn unheld(&mut self, _st: &mut State) {}
    /// They were let go. It must be quick. Some programs take their files away again once this is over; with something to wait for, such a
    /// one is kept waiting until that is true.
    fn let_go(&mut self, _files: &Held, _over: Option<Self::Action>, _st: &mut State, _window: Handle) -> Option<Arc<AtomicBool>> {
        None
    }
    /// Colours and sizes, if they are not to be taken from Windows.
    fn tokens(&self, from_windows: Tokens) -> Tokens {
        from_windows
    }
    /// The window should close. `false` keeps it open.
    fn close(&mut self) -> bool {
        true
    }
    /// It is gone. A program with only this window ends its loop here, with `PostQuitMessage`.
    fn closed(&mut self) {}
}

#[derive(Clone, Debug)]
pub struct Options {
    pub title: String,
    pub size: (f32, f32),
    pub least: (f32, f32),
    pub resizable: bool,
    /// What screen readers call the buttons of the window: minimise, maximise, restore, close.
    pub words: [String; 4],
    /// How the bar looks, if that is known before the window is there. Later it is [`Handle::look`].
    pub look: Option<Look>,
    /// Keys that the program wants when Alt is held. The others stay with Windows.
    pub alts: Vec<Key>,
    /// Paint again when somebody has copied something, in whatever program.
    pub clipboard: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            title: String::new(),
            size: (760.0, 560.0),
            least: (360.0, 240.0),
            resizable: true,
            words: ["Minimise", "Maximise", "Restore", "Close"].map(Into::into),
            look: None,
            alts: vec![],
            clipboard: false,
        }
    }
}

/// Reaches the window from anywhere, also from other threads, and may outlive it. The default one reaches nothing, for tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handle(isize);
impl Handle {
    /// Of a window that was not made here.
    pub fn of(window: HWND) -> Handle {
        Handle(window.0 as isize)
    }
    pub fn hwnd(&self) -> HWND {
        HWND(self.0 as _)
    }
    fn post(&self, m: u32) {
        self.post_with(m, 0)
    }
    fn post_with(&self, m: u32, w: usize) {
        // A window that is gone needs nothing.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), m, WPARAM(w), LPARAM(0)) };
    }
    /// Look like the bar. Without a bar, like Windows. A module gives what [`Look::read`] makes of the topic `core/look`,
    /// each time it changes.
    pub fn look(&self, bar: Option<Look>) {
        self.post_with(WM_BAR, pack(bar))
    }
    /// What the view shows has changed.
    pub fn repaint(&self) {
        self.post(WM_REPAINT)
    }
    pub fn close(&self) {
        self.post(WM_CLOSE)
    }
    /// Bring it up from wherever it is, because the person has asked for it. It gets the keyboard only if Windows allows that, which it does
    /// right after a click in the bar. If not, somebody may be typing elsewhere: then it lies above the other windows, and its button in the
    /// taskbar asks for attention.
    pub fn front(&self) {
        let w = self.hwnd();
        // SAFETY: a window that is gone needs nothing. Nothing here waits for its thread.
        unsafe {
            if IsIconic(w).as_bool() {
                let _ = ShowWindowAsync(w, SW_RESTORE);
            }
            let _ = SetForegroundWindow(w);
            if GetForegroundWindow() == w {
                return;
            }
            let place = |after| {
                let _ = SetWindowPos(w, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            };
            // Windows puts one without the right to the front below the one that has the keyboard, and `HWND_TOP` is ignored just the same.
            let stays = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            place(HWND_TOPMOST);
            if !stays {
                place(HWND_NOTOPMOST);
            }
            let flash = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: w, dwFlags: FLASHW_TRAY, uCount: 3, dwTimeout: 0 };
            let _ = FlashWindowEx(&flash);
        }
    }
    /// What was copied, if it is text. Only for when the person pastes.
    pub fn copied(&self) -> Option<String> {
        // SAFETY: the memory belongs to the clipboard and stays while it is open; what is read stays within its size.
        unsafe {
            OpenClipboard(Some(self.hwnd())).ok()?;
            let text = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|h| {
                let h = HGLOBAL(h.0);
                let p = GlobalLock(h) as *const u16;
                if p.is_null() {
                    return None;
                }
                // Nothing longer is meant for a line.
                let all = std::slice::from_raw_parts(p, (GlobalSize(h) / 2).min(16 * 1024));
                let end = all.iter().position(|c| *c == 0).unwrap_or(all.len());
                let text = String::from_utf16_lossy(&all[..end]);
                let _ = GlobalUnlock(h);
                Some(text)
            });
            let _ = CloseClipboard();
            text
        }
    }
}

const WM_PUMP: u32 = WM_APP + 1;
const WM_ASK: u32 = WM_APP + 2;
const WM_REPAINT: u32 = WM_APP + 3;
const WM_LOOKS: u32 = WM_APP + 4;
const WM_BAR: u32 = WM_APP + 5;
const TIMER: usize = 1;

/// A look fits into a message, so a handle needs nothing that it shares with the window. It takes more than 32 bits, and there is no
/// Mantel for a Windows that has no more.
const _: () = assert!(usize::BITS == 64);
fn pack(look: Option<Look>) -> usize {
    look.map_or(0, |l| {
        let Accent([r, g, b]) = l.accent;
        let flags = 1 | ((l.theme == Theme::Dark) as u8) << 1 | (l.reduced_motion as u8) << 2 | (l.transparency as u8) << 3;
        (l.corners as usize) << 32 | u32::from_be_bytes([flags, r, g, b]) as usize
    })
}
fn unpack(w: usize) -> Option<Look> {
    let [flags, r, g, b] = (w as u32).to_be_bytes();
    let (on, corners) = (|bit: u8| flags & bit != 0, (w >> 32) as u8);
    on(1).then(|| Look { theme: if on(2) { Theme::Dark } else { Theme::Light }, accent: Accent([r, g, b]), reduced_motion: on(4), transparency: on(8), corners })
}

/// What Windows says with WM_DEVICECHANGE: DBT_DEVICEARRIVAL and DBT_DEVICEREMOVECOMPLETE.
const ARRIVED: usize = 0x8000;
const REMOVED: usize = 0x8004;

enum Event {
    Size,
    Looks,
    Bar(Option<Look>),
    Devices,
    Paint,
    Ask,
    Tick,
    Move(f32, f32),
    Leave,
    Lost,
    Down(f32, f32, Mods),
    Up(f32, f32),
    Context(f32, f32),
    /// Where the middle button went down, and where up.
    Middle((f32, f32), (f32, f32)),
    /// The last: it was turned sideways.
    Wheel(f32, f32, f32, Mods, bool),
    /// `None`: a key we have no name for. What it types still follows.
    Key(Option<Key>, Mods),
    Char(char),
    Active(bool),
    Close,
}

struct Host<P: App> {
    app: P,
    options: Options,
    window: Handle,
    gfx: Rc<Gfx>,
    system: System,
    stage: Stage,
    _target: DesktopWindowTarget,
    uia: Arc<Shared>,
    state: State,
    rec: Record<P::Action>,
    tokens: Tokens,
    live: bool,
    scale: f32,
    size: (f32, f32),
    dirty: bool,
    seen: bool,
    /// The last key was used up, so the letter it types is not for anybody.
    eaten: bool,
}

struct Shell<P: App> {
    host: RefCell<Option<Host<P>>>,
    events: RefCell<Vec<Event>>,
    posted: Cell<bool>,
    inside: Cell<bool>,
    high: Cell<Option<u16>>,
    middle: Cell<Option<(f32, f32)>>,
    /// Goes before the window does.
    takes: RefCell<Option<dropped::Place>>,
    least: (f32, f32),
    alts: Vec<Key>,
    /// Outside of the host, because screen readers also ask while that is busy, and "nothing here" would be remembered.
    uia: OnceCell<Arc<Shared>>,
}

/// Closes the window when it is dropped.
pub struct Window<P: App> {
    handle: Handle,
    shell: Rc<Shell<P>>,
}

/// Before the first window of the program: every screen has its own scale. A manifest that says so is as good.
pub fn prepare_process() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}
/// Handle messages until `PostQuitMessage`.
pub fn run() -> Result<()> {
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

impl<P: App> Window<P> {
    /// The thread needs [`crate::system::prepare_thread`]. The window is not shown yet.
    pub fn new(gfx: &Rc<Gfx>, options: Options, app: P) -> Result<Window<P>> {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            // One class per kind of program, because the procedure is made for it.
            let class = HSTRING::from(format!("Mantel.Kit.{:x}", procedure::<P> as *const () as usize));
            let c = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure::<P>),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                // The first one of the program. Many have none.
                hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            // Fails for the second window, which is fine: it is there already.
            RegisterClassExW(&c);
            let shell = Rc::new(Shell::<P> {
                host: RefCell::new(None),
                events: Default::default(),
                posted: Default::default(),
                inside: Default::default(),
                high: Default::default(),
                middle: Default::default(),
                takes: Default::default(),
                least: options.least,
                alts: options.alts.clone(),
                uia: OnceCell::new(),
            });
            let mut style = WS_OVERLAPPEDWINDOW;
            if !options.resizable {
                style &= !(WS_THICKFRAME | WS_MAXIMIZEBOX);
            }
            let (w, h) = options.size;
            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                &class,
                &HSTRING::from(&options.title),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                w as i32,
                h as i32,
                None,
                None,
                Some(instance),
                Some(Rc::as_ptr(&shell) as _),
            )?;
            let handle = Handle(hwnd.0 as isize);
            // From here on the window is closed again if something fails.
            let window = Window { handle, shell: shell.clone() };
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let set = |a: DWMWINDOWATTRIBUTE, v: i32| DwmSetWindowAttribute(hwnd, a, &v as *const i32 as _, 4);
            // Older versions of Windows do not know it and show an opaque window.
            let live = set(DWMWA_USE_HOSTBACKDROPBRUSH, 1).is_ok();
            let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cyTopHeight: 1, ..Default::default() });
            let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false)?;
            let stage = Stage::new(gfx)?;
            target.SetRoot(&stage.root)?;
            let system = System::new()?;
            system.on_change(move || handle.post(WM_LOOKS))?;
            let looks = system.looks_with(options.look.as_ref());
            let tokens = app.tokens(looks.tokens());
            corners::give(hwnd, tokens.corners);
            let mut state = State::default();
            state.away = true;
            let host = Host {
                app,
                options,
                window: handle,
                gfx: gfx.clone(),
                system,
                stage,
                _target: target,
                uia: shell.uia.get_or_init(|| Shared::new(hwnd, WM_ASK)).clone(),
                state,
                rec: Record::default(),
                tokens,
                live: live && looks.glass,
                scale,
                size: (0.0, 0.0),
                dirty: true,
                seen: false,
                eaten: false,
            };
            shell.events.borrow_mut().clear();
            *shell.host.borrow_mut() = Some(host);
            // Only now is the frame gone, because it is asked about anew.
            SetWindowPos(hwnd, None, 0, 0, (w * scale) as i32, (h * scale) as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)?;
            shell.put(hwnd, Event::Size);
            if shell.host.borrow().as_ref().is_some_and(|h| h.options.clipboard) {
                // Windows forgets it together with the window.
                let _ = AddClipboardFormatListener(hwnd);
            }
            Ok(window)
        }
    }
    pub fn handle(&self) -> Handle {
        self.handle
    }
    /// From now on files can be let go over it, see [`App::held`].
    pub fn take_files(&self) -> Result<()> {
        let door = Door { shell: Rc::downgrade(&self.shell), window: self.handle };
        *self.shell.takes.borrow_mut() = Some(dropped::Place::onto(self.handle, Box::new(door), true)?);
        Ok(())
    }
    /// Bring it up, see [`Handle::front`].
    pub fn show(&self) {
        // The first thing to be seen should not be empty glass.
        if let Ok(mut h) = self.shell.host.try_borrow_mut() {
            if let Some(h) = h.as_mut().filter(|h| !h.showing()) {
                // What fails here is tried again once the window is there.
                let _ = h.measure().and_then(|_| h.paint());
            }
        }
        unsafe {
            let _ = ShowWindow(self.handle.hwnd(), if IsIconic(self.handle.hwnd()).as_bool() { SW_RESTORE } else { SW_SHOW });
        }
        self.handle.front();
    }
}
impl<P: App> Drop for Window<P> {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.handle.hwnd())).as_bool() {
                let _ = DestroyWindow(self.handle.hwnd());
            }
        }
    }
}

/// Between the program that holds the files and ours.
struct Door<P: App> {
    shell: Weak<Shell<P>>,
    window: Handle,
}
impl<P: App> Door<P> {
    fn with<T: Default>(&self, held: Option<&Held>, f: impl FnOnce(&mut Host<P>, &Held, Option<P::Action>) -> T) -> T {
        let Some(shell) = self.shell.upgrade() else { return T::default() };
        // In the middle of something else nothing can be said.
        let Ok(mut slot) = shell.host.try_borrow_mut() else { return T::default() };
        let Some(host) = slot.as_mut() else { return T::default() };
        let mut held = held.cloned().unwrap_or_default();
        let mut p = POINT { x: held.at.0 as i32, y: held.at.1 as i32 };
        // SAFETY: only counts from another corner.
        let _ = unsafe { ScreenToClient(self.window.hwnd(), &mut p) };
        held.at = (p.x as f32 / host.scale, p.y as f32 / host.scale);
        let over = host.rec.hit(held.at.0, held.at.1, &host.state).filter(|s| s.can_act()).and_then(|s| s.action.clone());
        let out = f(host, &held, over);
        drop(slot);
        shell.put(self.window.hwnd(), Event::Paint);
        out
    }
}
impl<P: App> dropped::Taker for Door<P> {
    fn over(&self, held: &Held) -> Answer {
        self.with(Some(held), |h, held, over| h.app.held(held, over, &mut h.state))
    }
    fn left(&self) {
        self.with(None, |h, _, _| h.app.unheld(&mut h.state))
    }
    fn dropped(&self, held: &Held) -> Option<Arc<AtomicBool>> {
        self.with(Some(held), |h, held, over| h.app.let_go(held, over, &mut h.state, h.window))
    }
}

/// What a point of the window is to Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Client,
    /// Moves the window.
    Title,
    /// Windows shows its layouts there.
    Maximise,
    /// -1, 0 or 1 to the left and right, to the top and bottom.
    Edge(i8, i8),
}
/// `free`: nothing in the title area wants the pointer there. `border` is 0 when the window cannot be resized now.
pub fn zone(x: f32, y: f32, size: (f32, f32), title: f32, border: f32, free: bool, over: Option<Frame>) -> Zone {
    // Corners are easier to hit than a square of the thin border.
    let side = |v: f32, end: f32, by: f32| {
        if v < by {
            -1
        } else if v >= end - by {
            1
        } else {
            0
        }
    };
    let (dx, dy) = (side(x, size.0, border), side(y, size.1, border));
    if border > 0.0 && (dx, dy) != (0, 0) {
        let far = border * 2.5;
        let (cx, cy) = (side(x, size.0, far), side(y, size.1, far));
        return Zone::Edge(if dy != 0 { cx } else { dx }, if dx != 0 { cy } else { dy });
    }
    match over {
        Some(Frame::Maximise) => Zone::Maximise,
        Some(_) => Zone::Client,
        None if y < title && free => Zone::Title,
        None => Zone::Client,
    }
}
impl Zone {
    fn code(self) -> u32 {
        match self {
            Zone::Client => HTCLIENT,
            Zone::Title => HTCAPTION,
            Zone::Maximise => HTMAXBUTTON,
            Zone::Edge(-1, -1) => HTTOPLEFT,
            Zone::Edge(1, -1) => HTTOPRIGHT,
            Zone::Edge(-1, 1) => HTBOTTOMLEFT,
            Zone::Edge(1, 1) => HTBOTTOMRIGHT,
            Zone::Edge(-1, _) => HTLEFT,
            Zone::Edge(1, _) => HTRIGHT,
            Zone::Edge(_, -1) => HTTOP,
            Zone::Edge(..) => HTBOTTOM,
        }
    }
}

/// The title area with its buttons. Returns what is left for the program.
pub fn title_area<A: Clone>(ui: &mut Ui<A>, size: (f32, f32), title: &str, words: &[String; 4], maximised: bool, resizable: bool) -> Rect {
    let mut area = rect(0.0, 0.0, size.0, size.1);
    let mut bar = area.cut_top(ui.t.height(Height::TitleBar));
    bar.cut_right(6.0);
    let mut button = |ui: &mut Ui<A>, g: &str, name: &str, f: Frame| {
        let r = bar.cut_right(40.0);
        ui.frame_button(r.inset(2.0, 0.0).center(36.0, 30.0), g, name, f);
    };
    button(ui, "close", &words[3], Frame::Close);
    if resizable {
        let (g, name) = if maximised { ("restore", &words[2]) } else { ("maximise", &words[1]) };
        button(ui, g, name, Frame::Maximise);
    }
    button(ui, "minimise", &words[0], Frame::Minimise);
    ui.text(rect(ui.t.space(Space::Edge), 0.0, bar.w - ui.t.space(Space::Edge), bar.h), title, Type::Strong, Ink::Dim);
    area
}

/// All that follows an input after which nothing is painted, on the screen and for screen readers.
fn unpainted<A>(stage: &mut Stage, uia: &Arc<Shared>, t: &Tokens, st: &State, rec: &Record<A>, scale: f32) -> Result<()> {
    uia.follow(rec, st, scale);
    stage.look(t, st, rec)
}

impl<P: App> Host<P> {
    fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }
    fn maximised(&self) -> bool {
        unsafe { IsZoomed(self.hwnd()).as_bool() }
    }
    fn showing(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd()).as_bool() && !IsIconic(self.hwnd()).as_bool() }
    }

    fn handle(&mut self, e: Event) -> Result<()> {
        let rec = &self.rec;
        let st = &mut self.state;
        let step = match e {
            Event::Size => {
                self.measure()?;
                self.dirty = true;
                return Ok(());
            }
            Event::Bar(look) if look == self.options.look => return Ok(()),
            Event::Looks | Event::Bar(_) => {
                if let Event::Bar(look) = e {
                    self.options.look = look;
                }
                let looks = self.system.looks_with(self.options.look.as_ref());
                let was = std::mem::replace(&mut self.tokens, self.app.tokens(looks.tokens())).corners;
                self.live = looks.glass;
                self.stage.reset();
                self.dirty = true;
                if was != self.tokens.corners {
                    corners::give(self.hwnd(), self.tokens.corners);
                    // What is drawn goes along with the frame.
                    self.measure()?;
                }
                return Ok(());
            }
            Event::Devices => {
                self.app.devices();
                return Ok(());
            }
            Event::Paint => {
                self.dirty = true;
                return Ok(());
            }
            Event::Tick => {
                // It may also be for a menu that has faded out, which needs no painting.
                self.dirty |= rec.wake.is_some_and(|w| w <= now());
                return Ok(());
            }
            Event::Ask => {
                for a in self.uia.asks() {
                    let step = match a {
                        Ask::Press(id) => self.state.press(&self.rec, id),
                        Ask::Choose(id, how) => self.state.choose(&self.rec, id, how),
                        Ask::Slide(id, v) => self.state.slide(&self.rec, id, v),
                        Ask::Write(id, s) => self.state.write(&self.rec, id, s),
                        Ask::Show(id) => self.state.show(&self.rec, id),
                        Ask::Focus(id) => {
                            unsafe {
                                let _ = SetFocus(Some(self.hwnd()));
                            }
                            let mut step = self.state.show(&self.rec, id);
                            self.state.focus_at(&self.rec, id);
                            step.paint = true;
                            step
                        }
                    };
                    self.after(step)?;
                }
                return Ok(());
            }
            Event::Move(x, y) => st.pointer_move(rec, x, y),
            Event::Leave => {
                st.pointer_gone();
                Step::default()
            }
            Event::Lost => {
                st.pointer_lost();
                Step::default()
            }
            Event::Down(x, y, m) => st.pointer_down(rec, x, y, m),
            Event::Up(x, y) => st.pointer_up(rec, x, y),
            Event::Context(x, y) => {
                let step = st.context(rec, x, y);
                if step.act.is_some() {
                    // It has closed a menu. What lies there now may have one of its own.
                    self.after(step)?;
                    if self.showing() {
                        self.paint()?;
                    }
                    let step = self.state.context(&self.rec, x, y);
                    return if step.act.is_some() { Ok(()) } else { self.after(step) };
                }
                step
            }
            Event::Middle(from, to) => {
                let at = |p: (f32, f32)| rec.hit(p.0, p.1, st).filter(|s| s.can_act());
                if let Some(a) = at(from).zip(at(to)).filter(|(a, b)| a.id == b.id).and_then(|(a, _)| a.action.clone()) {
                    self.app.middle(a, st, self.window);
                    self.dirty = true;
                }
                return Ok(());
            }
            Event::Wheel(x, y, by, m, across) => match wheel(&mut self.app, st, rec, (x, y, by), m, across) {
                Some(step) => step,
                None => {
                    self.dirty = true;
                    return Ok(());
                }
            },
            Event::Active(on) => {
                st.away = !on;
                self.dirty = true;
                return Ok(());
            }
            Event::Key(None, _) => {
                self.eaten = false;
                return Ok(());
            }
            Event::Key(Some(k), m) => return self.key(k, m),
            Event::Char(c) => {
                if std::mem::take(&mut self.eaten) {
                    return Ok(());
                }
                return self.key(Key::Char(c), Mods::default());
            }
            Event::Close => {
                if self.app.close() {
                    unsafe { DestroyWindow(self.hwnd())? }
                }
                return Ok(());
            }
        };
        self.after(step)
    }
    fn key(&mut self, k: Key, m: Mods) -> Result<()> {
        let step = self.state.key(&self.rec, k, m);
        let letter = matches!(k, Key::Char(_));
        if step.used {
            self.eaten = !letter;
            return self.after(step);
        }
        // Space is offered as a key and comes again as a letter; a field wants it once.
        if k == Key::Space && self.typing() {
            return Ok(());
        }
        let used = self.app.key(k, m, &mut self.state, self.window);
        self.eaten = used && !letter;
        self.dirty |= used;
        Ok(())
    }
    fn typing(&self) -> bool {
        self.state.focus().and_then(|f| self.rec.spot(f)).is_some_and(|s| s.role == Role::Field)
    }
    fn after(&mut self, step: Step<P::Action>) -> Result<()> {
        self.dirty |= step.paint;
        if let Some((id, a, x, y)) = step.menu {
            self.app.menu(id, a, x, y);
        }
        if let Some(a) = step.act {
            self.app.act(a, &mut self.state, self.window);
        }
        if let Some((id, a)) = step.drag {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.app.drag(id, a, &mut self.state, self.window);
        }
        if let Some(f) = step.frame {
            unsafe {
                // Posted, like a click on the buttons of any other window.
                let what = match f {
                    Frame::Minimise => SC_MINIMIZE,
                    Frame::Maximise if self.maximised() => SC_RESTORE,
                    Frame::Maximise => SC_MAXIMIZE,
                    Frame::Close => SC_CLOSE,
                };
                PostMessageW(Some(self.hwnd()), WM_SYSCOMMAND, WPARAM(what as usize), LPARAM(0))?;
            }
        }
        if self.dirty {
            Ok(())
        } else {
            unpainted(&mut self.stage, &self.uia, &self.tokens, &self.state, &self.rec, self.scale)
        }
    }
    fn measure(&mut self) -> Result<()> {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd(), &mut r)?;
            self.scale = GetDpiForWindow(self.hwnd()).max(96) as f32 / 96.0;
        }
        if r.right > 0 && r.bottom > 0 {
            self.size = (r.right as f32 / self.scale, r.bottom as f32 / self.scale);
            let corner = if self.maximised() { 0.0 } else { corners::shape(self.tokens.corners).1 };
            self.stage.resize(self.size, self.scale, corner)?;
        }
        Ok(())
    }
    fn paint(&mut self) -> Result<()> {
        if self.size.0 < 1.0 {
            return Ok(());
        }
        let now = now();
        self.app.before(&mut self.state, self.window);
        if let Some(t) = self.app.title().filter(|t| *t != self.options.title) {
            // SAFETY: the text lives through the call.
            let _ = unsafe { SetWindowTextW(self.hwnd(), &HSTRING::from(&t)) };
            self.options.title = t;
        }
        let (size, maximised) = (self.size, self.maximised());
        let (app, o) = (&mut self.app, &self.options);
        self.rec = self.stage.paint(&self.tokens, self.live, &mut self.state, now, &mut |ui| {
            let area = title_area(ui, size, &o.title, &o.words, maximised, o.resizable);
            app.view(ui, area);
        })?;
        app.guests(&self.gfx, &self.stage.guests, self.scale);
        self.uia.publish(Tree::new(&self.options.title, &self.rec, &self.state, self.scale));
        self.compose_at_caret();
        Ok(())
    }
    /// The window in which Chinese, Japanese and Korean are put together opens at the caret.
    fn compose_at_caret(&self) {
        let Some(m) = self.rec.movers.iter().find(|m| m.shape == Shape::Caret) else { return };
        let r = m.area.scale(self.scale);
        unsafe {
            let ime = ImmGetContext(self.hwnd());
            if !ime.is_invalid() {
                let at = POINT { x: r.x as i32, y: r.y as i32 };
                let _ = ImmSetCompositionWindow(ime, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: at, ..Default::default() });
                let _ = ImmReleaseContext(self.hwnd(), ime);
            }
        }
    }
    /// After all events: paint if needed, and set the one timer.
    fn settle(&mut self) -> Result<()> {
        let seen = self.showing();
        if seen != std::mem::replace(&mut self.seen, seen) {
            self.app.seen(seen);
            self.dirty |= seen;
        }
        if self.stage.stale() || self.dirty {
            self.gfx.recover();
            if self.showing() {
                self.dirty = false;
                if self.paint().is_err() {
                    // Most likely the device is gone. Once more on a new one, and then it is an error.
                    self.gfx.recover();
                    self.stage.reset();
                    self.paint()?;
                }
            }
        }
        let fade = self.stage.tick(Instant::now())?.map(|t| t.saturating_duration_since(Instant::now()).as_millis() as u64 + 1);
        // Nobody can see a clock in a window that is not there.
        let wake = self.rec.wake.filter(|_| self.showing()).map(|w| w.saturating_sub(now()).max(10));
        unsafe {
            match fade.into_iter().chain(wake).min() {
                Some(ms) => {
                    SetTimer(Some(self.hwnd()), TIMER, ms.min(u32::MAX as u64 / 4) as u32, None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd()), TIMER);
                }
            }
        }
        Ok(())
    }
}

impl<P: App> Shell<P> {
    fn put(&self, w: HWND, e: Event) {
        self.events.borrow_mut().push(e);
        // Whoever is at it already will come to this one, too.
        if !self.inside.get() && !self.posted.replace(true) {
            let _ = unsafe { PostMessageW(Some(w), WM_PUMP, WPARAM(0), LPARAM(0)) };
        }
    }
    fn pump(&self) {
        self.posted.set(false);
        if self.inside.replace(true) {
            return;
        }
        loop {
            let events = self.events.take();
            if events.is_empty() {
                break;
            }
            let mut slot = self.host.borrow_mut();
            let Some(host) = slot.as_mut() else { break };
            for e in events {
                // One thing that fails must not take the window with it; the next pass paints everything anew.
                if host.handle(e).is_err() {
                    host.dirty = true;
                }
            }
            let _ = host.settle();
        }
        self.inside.set(false);
        let late = self.host.try_borrow_mut().ok().and_then(|mut h| h.as_mut()?.app.late());
        if let Some(f) = late {
            f();
        }
    }
    /// A quick question about what is on the window. `None` while it is busy.
    fn ask<T>(&self, f: impl FnOnce(&Host<P>) -> T) -> Option<T> {
        self.host.try_borrow().ok()?.as_ref().map(f)
    }
}

/// Milliseconds since 1970.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
fn mods() -> Mods {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    Mods { shift: down(VK_SHIFT), ctrl: down(VK_CONTROL), alt: down(VK_MENU), repeat: false }
}
/// Letters come as text, unless Ctrl turns them into a command.
pub fn key_of(vk: u16, m: Mods) -> Option<Key> {
    Some(match VIRTUAL_KEY(vk) {
        VK_TAB => Key::Tab,
        VK_RETURN => Key::Enter,
        VK_SPACE => Key::Space,
        VK_ESCAPE => Key::Escape,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_DELETE => Key::Delete,
        VK_BACK => Key::Backspace,
        VK_APPS => Key::Menu,
        VK_F10 if m.shift => Key::Menu,
        VK_BROWSER_BACK => Key::Back,
        VK_BROWSER_FORWARD => Key::Forward,
        // F10 is for the menu of a window.
        VIRTUAL_KEY(f @ 0x70..=0x7b) if f != VK_F10.0 => Key::F((f - 0x6f) as u8),
        // With Alt as well it is AltGr, which types.
        VIRTUAL_KEY(c @ (0x30..=0x39 | 0x41..=0x5a)) if m.ctrl && !m.alt => Key::Char((c as u8 as char).to_ascii_lowercase()),
        _ => return None,
    })
}
/// The same with Alt held, for a window that has asked for such keys: here letters count, too.
fn key_with_alt(vk: u16, m: Mods) -> Option<Key> {
    key_of(vk, m).or_else(|| key_of(vk, Mods { ctrl: true, alt: false, ..m }).filter(|_| m.alt && !m.ctrl))
}

unsafe extern "system" fn procedure<P: App>(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_NCCREATE {
            // The window keeps its own share of what it is made of, until it is gone.
            let shell = (*(lp.0 as *const CREATESTRUCTW)).lpCreateParams as *const Shell<P>;
            Rc::increment_strong_count(shell);
            SetWindowLongPtrW(w, GWLP_USERDATA, shell as isize);
            return DefWindowProcW(w, m, wp, lp);
        }
        let shell = GetWindowLongPtrW(w, GWLP_USERDATA) as *const Shell<P>;
        if shell.is_null() {
            return DefWindowProcW(w, m, wp, lp);
        }
        if m == WM_NCDESTROY {
            SetWindowLongPtrW(w, GWLP_USERDATA, 0);
            let shell = Rc::from_raw(shell);
            // If it closes itself, it is in use right now and goes with the last share instead.
            if let Ok(mut slot) = shell.host.try_borrow_mut() {
                if let Some(mut h) = slot.take() {
                    h.uia.close();
                    h.app.closed();
                }
            }
            return DefWindowProcW(w, m, wp, lp);
        }
        // A share for the time of this call: the window may be destroyed in the middle of it.
        Rc::increment_strong_count(shell);
        let shell = Rc::from_raw(shell);
        match answer(&shell, w, m, wp, lp) {
            Some(r) => r,
            None => DefWindowProcW(w, m, wp, lp),
        }
    }
}

fn answer<P: App>(sh: &Shell<P>, w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let done = Some(LRESULT(0));
    let (lx, ly) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let scale = unsafe { GetDpiForWindow(w) }.max(96) as f32 / 96.0;
    let here = (lx as f32 / scale, ly as f32 / scale);
    // Some messages give the place on the screen.
    let on_screen = || {
        let mut p = POINT { x: lx, y: ly };
        unsafe {
            let _ = ScreenToClient(w, &mut p);
        }
        (p.x as f32 / scale, p.y as f32 / scale)
    };
    let put = |e: Event| {
        sh.put(w, e);
        Some(LRESULT(0))
    };
    let watch = |flags: TRACKMOUSEEVENT_FLAGS| unsafe {
        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: w, dwHoverTime: 0 });
    };
    let on_max = wp.0 as u32 == HTMAXBUTTON;
    unsafe {
        match m {
            WM_PUMP => {
                sh.pump();
                // It may have closed itself while it was in use.
                let ended = if IsWindow(Some(w)).as_bool() { None } else { sh.host.try_borrow_mut().ok().and_then(|mut h| h.take()) };
                if let Some(mut h) = ended {
                    h.uia.close();
                    h.app.closed();
                }
                done
            }
            WM_ASK => put(Event::Ask),
            WM_REPAINT => put(Event::Paint),
            WM_LOOKS | WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => put(Event::Looks),
            WM_BAR => put(Event::Bar(unpack(wp.0))),
            WM_DEVICECHANGE if [ARRIVED, REMOVED].contains(&wp.0) => {
                put(Event::Devices);
                Some(LRESULT(1))
            }
            WM_TIMER if wp.0 == TIMER => {
                let _ = KillTimer(Some(w), TIMER);
                put(Event::Tick)
            }
            WM_GETOBJECT if lp.0 as i32 == UiaRootObjectId => {
                let root = sh.uia.get()?.root();
                Some(UiaReturnRawElementProvider(w, wp, lp, &root))
            }

            // The whole window is ours to paint.
            WM_NCCALCSIZE if wp.0 != 0 => {
                if IsZoomed(w).as_bool() {
                    // A maximised window sticks out of the screen by its border.
                    let dpi = GetDpiForWindow(w);
                    let by = |i: SYSTEM_METRICS_INDEX| GetSystemMetricsForDpi(i, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let r = &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                    let (dx, dy) = (by(SM_CXFRAME), by(SM_CYFRAME));
                    (r.left, r.right, r.top, r.bottom) = (r.left + dx, r.right - dx, r.top + dy, r.bottom - dy);
                }
                done
            }
            // Without the last argument it would paint its own frame over ours.
            WM_NCACTIVATE => Some(DefWindowProcW(w, m, wp, LPARAM(-1))),
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_NCHITTEST => {
                let (x, y) = on_screen();
                let z = sh.ask(|h| {
                    let hit = h.rec.hit(x, y, &h.state);
                    let border = if h.options.resizable && !h.maximised() { 6.0 } else { 0.0 };
                    zone(x, y, h.size, h.tokens.height(Height::TitleBar), border, hit.is_none() && h.rec.popup.is_none(), hit.and_then(|s| s.frame))
                });
                Some(LRESULT(z.unwrap_or(Zone::Client).code() as isize))
            }
            WM_GETMINMAXINFO => {
                let i = &mut *(lp.0 as *mut MINMAXINFO);
                i.ptMinTrackSize = POINT { x: (sh.least.0 * scale) as i32, y: (sh.least.1 * scale) as i32 };
                done
            }
            WM_SIZE | WM_SHOWWINDOW => put(Event::Size),
            WM_DPICHANGED => {
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(w, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                put(Event::Size)
            }

            WM_MOUSEMOVE => {
                watch(TME_LEAVE);
                put(Event::Move(here.0, here.1))
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => put(Event::Leave),
            WM_LBUTTONDOWN => {
                SetCapture(w);
                put(Event::Down(here.0, here.1, mods()))
            }
            WM_LBUTTONUP => {
                put(Event::Up(here.0, here.1));
                let _ = ReleaseCapture();
                done
            }
            WM_CAPTURECHANGED => put(Event::Lost),
            WM_MBUTTONDOWN => {
                sh.middle.set(Some(here));
                done
            }
            WM_MBUTTONUP => match sh.middle.take() {
                Some(from) => put(Event::Middle(from, here)),
                None => done,
            },
            WM_CLIPBOARDUPDATE => put(Event::Paint),
            WM_DESTROY => {
                sh.takes.take();
                None
            }
            // Said to be handled, or Windows would turn it into a command for the program once more.
            WM_XBUTTONUP | WM_NCXBUTTONUP => {
                put(Event::Key(Some(if (wp.0 >> 16) as u16 == XBUTTON1 { Key::Back } else { Key::Forward }), mods()));
                Some(LRESULT(1))
            }
            WM_RBUTTONUP => put(Event::Context(here.0, here.1)),
            // To Windows the button that maximises is a part of the frame.
            WM_NCMOUSEMOVE => {
                let (x, y) = on_screen();
                watch(TME_LEAVE | TME_NONCLIENT);
                put(Event::Move(x, y));
                if on_max {
                    done
                } else {
                    None
                }
            }
            WM_NCLBUTTONDOWN if on_max => {
                let (x, y) = on_screen();
                put(Event::Down(x, y, mods()))
            }
            WM_NCLBUTTONUP if on_max => {
                let (x, y) = on_screen();
                put(Event::Up(x, y))
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let (x, y) = on_screen();
                let across = m == WM_MOUSEHWHEEL;
                let mut lines = 3u32;
                let _ = SystemParametersInfoW(if across { SPI_GETWHEELSCROLLCHARS } else { SPI_GETWHEELSCROLLLINES }, 0, Some(&mut lines as *mut u32 as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
                // "One screen at a time" is a very large number.
                let by = -((wp.0 >> 16) as i16 as f32) / 120.0 * lines.min(20) as f32 * 24.0;
                let held = mods();
                // Turned across, positive is to the right already.
                let by = if across { -by } else { by };
                put(Event::Wheel(x, y, by, held, across))
            }
            WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT => {
                let field = sh.ask(|h| h.state.hover().and_then(|id| h.rec.spot(id)).is_some_and(|s| s.role == Role::Field)) == Some(true);
                SetCursor(LoadCursorW(None, if field { IDC_IBEAM } else { IDC_ARROW }).ok());
                Some(LRESULT(1))
            }

            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let held = mods();
                let k = key_with_alt(wp.0 as u16, held);
                let system = m == WM_SYSKEYDOWN && k != Some(Key::Menu);
                put(Event::Key(k.filter(|k| !system || (held.alt && sh.alts.contains(k))), Mods { repeat: lp.0 & (1 << 30) != 0, ..held }));
                // Alt+F4 and Alt+Space are for Windows.
                if system {
                    None
                } else {
                    done
                }
            }
            // The letter of a key that the program has had already. Windows would look for a menu and beep.
            WM_SYSCHAR if char::from_u32(wp.0 as u32).is_some_and(|c| sh.alts.contains(&Key::Char(c.to_ascii_lowercase()))) => done,
            WM_CHAR => {
                let unit = wp.0 as u16;
                let before = sh.high.take();
                if (0xd800..0xdc00).contains(&unit) {
                    sh.high.set(Some(unit));
                    return done;
                }
                let units = before.into_iter().chain([unit]);
                if let Some(Ok(c)) = char::decode_utf16(units).last().filter(|c| c.as_ref().is_ok_and(|c| !c.is_control())) {
                    put(Event::Char(c));
                }
                done
            }
            WM_SETFOCUS => put(Event::Active(true)),
            WM_KILLFOCUS => put(Event::Active(false)),
            WM_CLOSE => put(Event::Close),
            _ => None,
        }
    }
}

/// Who gets the wheel: the lists, and the program where there are none. With Shift or sideways the program comes first. None if it has used
/// it and something looks different.
fn wheel<T: App>(app: &mut T, st: &mut State, rec: &Record<T::Action>, (x, y, by): (f32, f32, f32), m: Mods, across: bool) -> Option<Step<T::Action>> {
    let aside = m.shift || across;
    let mut own = |st: &mut State| rec.popup.is_none() && app.wheel(x, y, by, Mods { shift: aside, ..m }, st);
    if aside && own(st) {
        return None;
    }
    let step = if across { Step::default() } else { st.wheel(rec, x, y, by) };
    (step.used || aside || !own(st)).then_some(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window is made and never shown.
    #[test]
    fn files_held_over_a_window_find_what_is_under_them() {
        use crate::dropped::{Effect, May, Taker};
        struct Target(Vec<String>);
        impl App for Target {
            type Action = &'static str;
            fn view(&mut self, ui: &mut Ui<&'static str>, _: Rect) {
                ui.button("in", rect(20.0, 60.0, 100.0, 30.0), crate::Button { label: "In here", ..Default::default() }, "in");
            }
            fn act(&mut self, _: Act<&'static str>, _: &mut State, _: Handle) {}
            fn held(&mut self, h: &Held, over: Option<&'static str>, _: &mut State) -> Answer {
                self.0.push(format!("over {over:?} {}", h.files.len()));
                Answer { effect: if over.is_some() { Effect::Copy } else { Effect::None }, words: None }
            }
            fn let_go(&mut self, h: &Held, over: Option<&'static str>, _: &mut State, _: Handle) -> Option<Arc<AtomicBool>> {
                self.0.push(format!("let go {over:?} {}", h.files.len()));
                None
            }
        }
        let _drawing = crate::system::prepare_thread().unwrap();
        let w = Window::new(&Gfx::new().unwrap(), Options { size: (300.0, 200.0), clipboard: true, ..Options::default() }, Target(vec![])).unwrap();
        w.take_files().unwrap();
        let scale = {
            let mut h = w.shell.host.borrow_mut();
            let h = h.as_mut().unwrap();
            h.measure().and_then(|_| h.paint()).unwrap();
            h.scale
        };
        let door = Door { shell: Rc::downgrade(&w.shell), window: w.handle };
        let held = |x: f32, y: f32| {
            let mut p = POINT { x: (x * scale) as i32, y: (y * scale) as i32 };
            // SAFETY: only counts from another corner.
            let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(w.handle.hwnd(), &mut p) };
            Held { files: Rc::new(vec!["a".into()]), at: (p.x as f32, p.y as f32), mods: Mods::default(), may: May { copy: true, moves: true } }
        };
        assert_eq!((door.over(&held(70.0, 75.0)).effect, door.over(&held(200.0, 150.0)).effect), (Effect::Copy, Effect::None));
        assert!(door.dropped(&held(70.0, 75.0)).is_none());
        assert_eq!(w.shell.host.borrow().as_ref().unwrap().app.0, ["over Some(\"in\") 1", "over None 1", "let go Some(\"in\") 1"]);
        // Windows lets go of it together with the window.
        let shell = w.shell.clone();
        drop(w);
        assert!(shell.takes.borrow().is_none());
        assert_eq!(door.over(&Held::default()), Answer::default());
    }
    #[test]
    fn shift_with_the_wheel_scrolls_unless_the_program_wants_it() {
        use crate::{Row, Rows};
        struct Lists(bool, Vec<Mods>);
        impl App for Lists {
            type Action = ();
            fn view(&mut self, _: &mut Ui<()>, _: Rect) {}
            fn act(&mut self, _: Act<()>, _: &mut State, _: Handle) {}
            fn wheel(&mut self, _: f32, _: f32, _: f32, m: Mods, _: &mut State) -> bool {
                self.1.push(m);
                self.0
            }
        }
        let _drawing = crate::system::prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        let t = Tokens::new(true, smooth_shapes::color::rgb(0x8b7cff));
        let mut st = State::default();
        let rec = crate::offscreen::record(&gfx, &t, &mut st, 0, &mut |ui: &mut Ui<()>| {
            let rows = Rows { count: 50, height: 48.0, gap: 2.0, key: &|i| i as u64 };
            ui.list("files", rect(0.0, 0.0, 180.0, 200.0), "Files", rows, |ui, i, id, r| {
                ui.row(id, r, Row { title: &format!("File {i}"), ..Default::default() }, Some(()), |_, _| {});
            });
        })
        .unwrap();
        let shift = Mods { shift: true, ..Default::default() };
        let mut app = Lists(false, vec![]);
        for (m, across, scrolls, asked) in [(Mods::default(), false, true, 0), (shift, false, true, 1), (Mods::default(), true, false, 1)] {
            app.1.clear();
            let step = wheel(&mut app, &mut st, &rec, (20.0, 100.0, 10.0), m, across).unwrap();
            assert_eq!((step.used, app.1.len()), (scrolls, asked));
            assert!(app.1.iter().all(|m| m.shift));
        }
        // Beside the list.
        assert!(wheel(&mut app, &mut st, &rec, (300.0, 100.0, 10.0), Mods::default(), false).is_some() && app.1.len() == 2);
        app.0 = true;
        assert!(wheel(&mut app, &mut st, &rec, (20.0, 100.0, 10.0), shift, false).is_none());
        assert!(wheel(&mut app, &mut st, &rec, (300.0, 100.0, 10.0), Mods::default(), false).is_none());
    }

    #[test]
    fn zones_leave_the_buttons_and_the_edges_their_own() {
        let size = (800.0, 600.0);
        let z = |x, y, free, over| zone(x, y, size, 42.0, 6.0, free, over);
        assert_eq!(z(300.0, 20.0, true, None), Zone::Title);
        assert_eq!(z(300.0, 20.0, false, None), Zone::Client, "something of the program lies there");
        assert_eq!(z(300.0, 300.0, true, None), Zone::Client);
        assert_eq!(z(700.0, 20.0, false, Some(Frame::Maximise)), Zone::Maximise);
        assert_eq!(z(780.0, 20.0, false, Some(Frame::Close)), Zone::Client);
        assert_eq!(z(2.0, 300.0, true, None), Zone::Edge(-1, 0));
        assert_eq!(z(2.0, 12.0, true, None), Zone::Edge(-1, -1), "a corner reaches further along the edge");
        assert_eq!(z(797.0, 597.0, true, None), Zone::Edge(1, 1));
        assert_eq!(z(400.0, 1.0, true, None).code(), HTTOP);
        assert_eq!(zone(2.0, 2.0, size, 42.0, 0.0, true, None), Zone::Title, "maximised: there is no edge");
    }
    #[test]
    fn a_look_arrives_as_it_was_sent() {
        for n in 0..8u8 {
            let theme = if n & 1 == 0 { Theme::Light } else { Theme::Dark };
            let look = Look { theme, accent: Accent([0, 0xc2, 0xff - n]), reduced_motion: n & 2 != 0, transparency: n & 4 != 0, corners: [0, 1, 50, 100][n as usize % 4] };
            assert_eq!(unpack(pack(Some(look))), Some(look));
        }
        assert_eq!(unpack(pack(None)), None);
    }
    #[test]
    fn keys_type_unless_they_are_commands() {
        let ctrl = Mods { ctrl: true, ..Default::default() };
        assert_eq!(key_of(0x41, ctrl), Some(Key::Char('a')));
        assert_eq!(key_of(0x41, Mods::default()), None);
        assert_eq!(key_of(0x51, Mods { alt: true, ..ctrl }), None, "AltGr+Q types a sign");
        assert_eq!(key_of(VK_F10.0, Mods { shift: true, ..Default::default() }), Some(Key::Menu));
        assert_eq!(key_of(VK_F10.0, Mods::default()), None);
        assert_eq!((key_of(VK_F5.0, Mods::default()), key_of(VK_F12.0, Mods::default())), (Some(Key::F(5)), Some(Key::F(12))));
        let alt = Mods { alt: true, ..Default::default() };
        assert_eq!(key_of(0x54, alt), None, "whoever asks for no such keys gets none");
        assert_eq!((key_with_alt(0x44, alt), key_with_alt(VK_LEFT.0, alt)), (Some(Key::Char('d')), Some(Key::Left)));
        assert_eq!((key_with_alt(0x51, Mods { alt: true, ..ctrl }), key_with_alt(0x41, Mods::default())), (None, None));
        assert_eq!(key_of(VK_BROWSER_BACK.0, Mods::default()), Some(Key::Back));
    }
    #[test]
    fn screen_readers_follow_the_focus_and_scrolling_without_painting() {
        use crate::{Button, Row, Rows};
        use windows::Win32::UI::Accessibility::*;
        let _drawing = crate::system::prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        let t = Tokens::new(true, smooth_shapes::color::rgb(0x8b7cff));
        // No window: the stage shows nothing, and what screen readers would get is asked for directly.
        let (mut stage, uia, scale) = (Stage::new(&gfx).unwrap(), Shared::new(HWND::default(), 0), 2.0);
        stage.resize((200.0, 300.0), scale, 0.0).unwrap();
        let mut st = State::default();
        let rec = stage
            .paint(&t, false, &mut st, 0, &mut |ui: &mut Ui<()>| {
                ui.button("one", rect(0.0, 0.0, 100.0, 30.0), Button::new("One"), ());
                ui.button("two", rect(0.0, 40.0, 100.0, 30.0), Button::new("Two"), ());
                let rows = Rows { count: 50, height: 48.0, gap: 2.0, key: &|i| i as u64 };
                ui.list("files", rect(0.0, 100.0, 180.0, 200.0), "Files", rows, |ui, i, id, r| {
                    ui.row(id, r, Row { title: &format!("File {i}"), ..Default::default() }, Some(()), |_, _| {});
                });
            })
            .unwrap();
        uia.publish(Tree::new("Window", &rec, &st, scale));
        let root: IRawElementProviderFragmentRoot = uia.root().cast().unwrap();
        let get = |e: &IRawElementProviderFragment, p| unsafe { e.cast::<IRawElementProviderSimple>().unwrap().GetPropertyValue(p) }.unwrap();
        let name = |e: &IRawElementProviderFragment| BSTR::try_from(&get(e, UIA_NamePropertyId)).unwrap().to_string();
        let is = |e: &IRawElementProviderFragment, p| bool::try_from(&get(e, p)).unwrap();
        let focus = || unsafe { root.GetFocus() }.unwrap();
        let at = |x, y| unsafe { root.ElementProviderFromPoint(x, y) }.unwrap();

        let mut before: Option<IRawElementProviderFragment> = None;
        for want in ["One", "Two", "File 0"] {
            let step = st.key(&rec, Key::Tab, Mods::default());
            assert!(!step.paint, "or this would test the wrong way");
            unpainted(&mut stage, &uia, &t, &st, &rec, scale).unwrap();
            let now = focus();
            assert_eq!(name(&now), want);
            assert!(is(&now, UIA_HasKeyboardFocusPropertyId));
            assert!(before.is_none_or(|b| !is(&b, UIA_HasKeyboardFocusPropertyId)));
            before = Some(now);
        }
        // Row 0 leaves the view by the wheel, and another one is where it was.
        let first = focus();
        assert_eq!(name(&at(40.0, 220.0)), "File 0");
        assert!(!is(&first, UIA_IsOffscreenPropertyId));
        assert!(!st.wheel(&rec, 20.0, 150.0, 60.0).paint);
        unpainted(&mut stage, &uia, &t, &st, &rec, scale).unwrap();
        assert!(is(&first, UIA_IsOffscreenPropertyId));
        assert_eq!(name(&at(40.0, 220.0)), "File 1");
    }
}
