//! The window of one menu. It is made and painted before it is wanted, so that it is there at once.
use crate::face::{self, Pics};
use crate::order::{At, Sheet};
use crate::place::Area;
use mantel_kit::compose::glass::{fade, scale};
use mantel_kit::compose::Gfx;
use mantel_kit::stage::Stage;
use mantel_kit::uia::{Shared, Tree};
use mantel_kit::{offscreen, Key, Mods, Move, Record, State, Tokens};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows_numerics::Vector3;

/// A screen reader wants something.
const WM_ASKED: u32 = WM_APP + 7;
/// The rounding that Windows gives such a window.
const ROUND: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Pixels of the window.
    Move(i32, i32),
    Leave,
    Down(i32, i32),
    Up(i32, i32),
    Right(i32, i32),
    /// Positive goes down, in units of the view.
    Wheel(i32, i32, f32),
    Key(Key, Mods),
    /// Another program has the keyboard now.
    Away,
    Asked,
    /// The screens have changed, or it was asked to close.
    Close,
}
thread_local! {
    /// By window. Only written down here, because windows also call while something is being done with them.
    static EVENTS: RefCell<Vec<(isize, Event)>> = const { RefCell::new(vec![]) };
    static HEAR: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}
pub fn on_event(f: Rc<dyn Fn()>) {
    HEAR.set(Some(f));
}
pub fn events() -> Vec<(isize, Event)> {
    EVENTS.take()
}
fn put(w: HWND, e: Event) {
    EVENTS.with_borrow_mut(|v| {
        // Only the last place of the pointer counts.
        if let (Event::Move(..), Some((of, last @ Event::Move(..)))) = (e, v.last_mut()) {
            if *of == w.0 as isize {
                *last = e;
                return;
            }
        }
        v.push((w.0 as isize, e));
    });
    if let Some(f) = HEAR.with_borrow(Clone::clone) {
        f();
    }
}

/// The work area around a point, and how large things are there.
pub fn screen((x, y): (i32, i32)) -> (Area, f32) {
    // SAFETY: the structures live through their calls and know their sizes.
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dx, mut dy) = (96, 96);
        let _ = GetMonitorInfoW(m, &mut i);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = i.rcWork;
        (Area::new(r.left, r.top, r.right - r.left, r.bottom - r.top), dx.max(96) as f32 / 96.0)
    }
}

pub struct Popup {
    pub window: HWND,
    pub sheet: Sheet,
    pics: Pics,
    pub area: Area,
    scale: f32,
    size: (f32, f32),
    name: String,
    pub state: State,
    rec: Record<At>,
    /// Where the pointer or the keys are.
    pub at: Option<At>,
    /// The keys have put it there, so there is a ring around it.
    ring: bool,
    /// The line whose menu is open.
    open: Option<At>,
    tokens: Tokens,
    live: bool,
    stage: Stage,
    _target: DesktopWindowTarget,
    uia: Arc<Shared>,
}

/// How large a sheet is on a screen, in pixels.
pub fn measure(gfx: &Gfx, t: &Tokens, s: &Sheet, k: f32) -> Result<(i32, i32)> {
    let pics = Pics::of(s);
    let mut size = (0.0, 0.0);
    offscreen::record::<At>(gfx, t, &mut State::default(), 0, &mut |ui| size = face::size(ui, s, &pics))?;
    Ok(((size.0 * k).ceil() as i32, (size.1 * k).ceil() as i32))
}

impl Popup {
    /// `first`: it takes the keyboard when it is shown, and the ones after it leave it there.
    #[allow(clippy::too_many_arguments)]
    pub fn new(gfx: &Rc<Gfx>, tokens: Tokens, glass: bool, sheet: Sheet, name: &str, area: Area, k: f32, first: bool) -> Result<Popup> {
        // SAFETY: the window belongs to this thread; what it points to is taken back in the drop.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: w!("Mantel.Menu"),
                ..Default::default()
            };
            RegisterClassExW(&class);
            let still = if first { Default::default() } else { WS_EX_NOACTIVATE };
            // The thick frame is never seen; with it Windows adds the shadow and round corners.
            let w = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | still,
                class.lpszClassName,
                &HSTRING::from(name),
                WS_POPUP | WS_THICKFRAME,
                area.x,
                area.y,
                area.w,
                area.h,
                None,
                None,
                Some(instance),
                None,
            )?;
            let made: Result<_> = (|| {
                let set = |a: DWMWINDOWATTRIBUTE, v: i32| DwmSetWindowAttribute(w, a, (&raw const v).cast(), 4);
                let _ = set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
                let live = set(DWMWA_USE_HOSTBACKDROPBRUSH, 1).is_ok();
                // It is there or it is not; the movement is ours.
                let _ = set(DWMWA_TRANSITIONS_FORCEDISABLED, 1);
                let _ = DwmExtendFrameIntoClientArea(w, &MARGINS { cyTopHeight: 1, ..Default::default() });
                let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(w, false)?;
                let mut stage = Stage::new(gfx)?;
                target.SetRoot(&stage.root)?;
                let size = (area.w as f32 / k, area.h as f32 / k);
                stage.resize(size, k, ROUND)?;
                Ok((target, stage, live && glass, size))
            })();
            let (target, stage, live, size) = made.inspect_err(|_| drop(DestroyWindow(w)))?;
            let uia = Shared::new(w, WM_ASKED);
            SetWindowLongPtrW(w, GWLP_USERDATA, Arc::into_raw(uia.clone()) as isize);
            let mut p = Popup {
                window: w,
                pics: Pics::of(&sheet),
                sheet,
                area,
                scale: k,
                size,
                name: name.into(),
                state: State::default(),
                rec: Record::default(),
                at: None,
                ring: false,
                open: None,
                tokens,
                live,
                stage,
                _target: target,
                uia,
            };
            p.paint()?;
            Ok(p)
        }
    }
    pub fn paint(&mut self) -> Result<()> {
        let (sheet, pics, size, name) = (&self.sheet, &self.pics, self.size, &self.name);
        self.rec = self.stage.paint(&self.tokens, self.live, &mut self.state, 0, &mut |ui| face::draw(ui, sheet, pics, size, name))?;
        self.stage.look(&self.tokens, &self.state, &self.rec)?;
        self.tell();
        Ok(())
    }
    fn tell(&mut self) {
        let open = self.open.map(face::id);
        self.rec.spots.iter_mut().filter(|s| s.opens.is_some()).for_each(|s| s.opens = Some(Some(s.id) == open));
        self.uia.publish(Tree::new(&self.name, &self.rec, &self.state, self.scale));
    }
    /// The menu of a line is there or gone, for screen readers.
    pub fn opened(&mut self, at: Option<At>) {
        if std::mem::replace(&mut self.open, at) != at {
            self.tell();
        }
    }
    /// The pointer is on this now. What Enter does, the ring and what a screen reader says go along: they always mean the same line.
    fn over(&mut self, at: Option<At>) -> bool {
        if std::mem::replace(&mut self.at, at) == at {
            return false;
        }
        if let Some(f) = at.map(face::id).or(self.state.focus()) {
            self.state.set_focus(f, false);
        }
        self.ring = false;
        true
    }
    /// The light and the ring, or everything if new lines came into view.
    pub fn follow(&mut self, paint: bool) {
        if paint || self.stage.stale() {
            let _ = self.paint();
        } else {
            let _ = self.stage.look(&self.tokens, &self.state, &self.rec);
            self.uia.follow(&self.rec, &self.state, self.scale);
        }
    }
    /// Onto the screen. `from` is where it comes out of, in pixels of the screen.
    pub fn show(&mut self, from: (i32, i32)) -> Result<()> {
        // SAFETY: our own window.
        unsafe {
            if !self.tokens.motion.reduced {
                let near = |v: i32, at: i32, size: i32| (v - at).clamp(0, size) as f32;
                let root = &self.stage.root;
                root.SetCenterPoint(Vector3 { X: near(from.0, self.area.x, self.area.w), Y: near(from.1, self.area.y, self.area.h), Z: 0.0 })?;
                fade(root, Some(0.0), 1.0, Duration::from_millis(70), Duration::ZERO)?;
                scale(root, Some(0.96), 1.0, self.tokens.spring(Move::Glide), Duration::ZERO)?;
            }
            let a = self.area;
            SetWindowPos(self.window, Some(HWND_TOPMOST), a.x, a.y, a.w, a.h, SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
            if UiaClientsAreListening().as_bool() {
                let _ = UiaRaiseAutomationEvent(&self.uia.root(), UIA_MenuOpenedEventId);
            }
            Ok(())
        }
    }
    fn view(&self, (x, y): (i32, i32)) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
    pub fn hit(&self, p: (i32, i32)) -> Option<At> {
        let (x, y) = self.view(p);
        self.rec.hit(x, y, &self.state).and_then(|s| s.action)
    }
    /// The pointer moved. True if it is over something else now.
    pub fn moved(&mut self, p: (i32, i32)) -> bool {
        let (x, y) = self.view(p);
        let step = self.state.pointer_move(&self.rec, x, y);
        let new = self.over(self.hit(p));
        self.follow(step.paint);
        new
    }
    pub fn left(&mut self) {
        self.state.pointer_gone();
        // What the keys have chosen stays.
        if !self.ring {
            self.at = None;
        }
        self.follow(false);
    }
    /// Light one line, although the pointer is elsewhere: another menu has come out of it.
    pub fn light(&mut self, at: At) {
        if let Some(r) = self.rec.spot(face::id(at)).and_then(|s| self.rec.seen(s, &self.state)) {
            let _ = self.state.pointer_move(&self.rec, r.cx(), r.cy());
            self.at = Some(at);
            self.state.set_focus(face::id(at), self.ring);
            self.follow(false);
        }
    }
    pub fn down(&mut self, p: (i32, i32)) {
        let (x, y) = self.view(p);
        let step = self.state.pointer_down(&self.rec, x, y, Mods::default());
        self.over(self.hit(p));
        self.follow(step.paint);
    }
    /// What was clicked on.
    pub fn up(&mut self, p: (i32, i32)) -> Option<At> {
        let (x, y) = self.view(p);
        let step = self.state.pointer_up(&self.rec, x, y);
        self.follow(step.paint);
        step.act.map(|a| a.action)
    }
    pub fn wheel(&mut self, p: (i32, i32), by: f32) {
        let (x, y) = self.view(p);
        let step = self.state.wheel(&self.rec, x, y, by);
        self.over(self.hit(p));
        self.follow(step.paint);
    }
    /// The keys go to one of them.
    pub fn go(&mut self, at: At) {
        (self.at, self.ring) = (Some(at), true);
        self.state.pointer_gone();
        self.state.set_focus(face::id(at), true);
        let step = self.state.show(&self.rec, face::id(at));
        self.follow(step.paint);
    }
    /// Where screen readers have gone, and whether they want it pressed.
    pub fn asked(&mut self) -> Vec<(At, bool)> {
        use mantel_kit::uia::Ask;
        let mut out = vec![];
        for a in self.uia.asks() {
            match a {
                Ask::Press(id) => out.extend(face::at(&self.sheet, id).map(|a| (a, true))),
                Ask::Focus(id) => {
                    if let Some(at) = face::at(&self.sheet, id) {
                        self.go(at);
                        out.push((at, false));
                    }
                }
                Ask::Show(id) => {
                    let step = self.state.show(&self.rec, id);
                    self.follow(step.paint);
                }
                _ => {}
            }
        }
        out
    }
    /// Where a line is on the screen.
    pub fn line(&self, at: At) -> Area {
        let r = self.rec.spot(face::id(at)).map(|s| self.rec.place(s, &self.state)).unwrap_or_default().scale(self.scale);
        Area::new(self.area.x + r.x as i32, self.area.y + r.y as i32, r.w as i32, r.h as i32)
    }
    pub fn scale(&self) -> f32 {
        self.scale
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        self.uia.close();
        // SAFETY: the window and its share of what it points to are ours.
        unsafe {
            let p = SetWindowLongPtrW(self.window, GWLP_USERDATA, 0) as *const Shared;
            let _ = DestroyWindow(self.window);
            if !p.is_null() {
                drop(Arc::from_raw(p));
            }
        }
    }
}

fn is_ours(w: HWND) -> bool {
    crate::explorer::class_of(w).starts_with("Mantel.Menu")
}
unsafe extern "system" fn procedure(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: as Windows calls it; what the window points to lives until the window is gone.
    unsafe {
        let here = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
        let on_screen = || {
            let mut p = POINT { x: here.0, y: here.1 };
            let _ = ScreenToClient(w, &mut p);
            (p.x, p.y)
        };
        match m {
            WM_NCCALCSIZE if wp.0 != 0 => return LRESULT(0),
            WM_NCACTIVATE => return DefWindowProcW(w, m, wp, LPARAM(-1)),
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
            // The first one has the keyboard for all of them.
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_ACTIVATE => {
                if wp.0 & 0xffff == WA_INACTIVE as usize && !is_ours(HWND(lp.0 as _)) {
                    put(w, Event::Away);
                }
            }
            WM_MOUSEMOVE => {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: w, dwHoverTime: 0 });
                put(w, Event::Move(here.0, here.1));
            }
            WM_MOUSELEAVE => put(w, Event::Leave),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => put(w, Event::Down(here.0, here.1)),
            WM_LBUTTONUP => put(w, Event::Up(here.0, here.1)),
            WM_RBUTTONUP => put(w, Event::Right(here.0, here.1)),
            WM_MOUSEWHEEL => {
                let (x, y) = on_screen();
                put(w, Event::Wheel(x, y, -((wp.0 >> 16) as i16 as f32) / 120.0 * 72.0));
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
                let mods = Mods { shift: down(VK_SHIFT), ctrl: down(VK_CONTROL), alt: down(VK_MENU), repeat: lp.0 & (1 << 30) != 0 };
                match mantel_kit::window::key_of(wp.0 as u16, mods) {
                    Some(k) => put(w, Event::Key(k, mods)),
                    // Alt alone closes a menu.
                    None if wp.0 as u16 == VK_MENU.0 || wp.0 as u16 == VK_F10.0 => put(w, Event::Close),
                    None => {
                        let _ = TranslateMessage(&MSG { hwnd: w, message: m, wParam: wp, lParam: lp, ..Default::default() });
                    }
                }
                return LRESULT(0);
            }
            WM_CHAR => {
                if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control() && *c != ' ') {
                    put(w, Event::Key(Key::Char(c), Mods::default()));
                }
                return LRESULT(0);
            }
            WM_ASKED => put(w, Event::Asked),
            WM_CLOSE | WM_DISPLAYCHANGE | WM_DPICHANGED => {
                put(w, Event::Close);
                return LRESULT(0);
            }
            WM_GETOBJECT if lp.0 as i32 == UiaRootObjectId => {
                let p = GetWindowLongPtrW(w, GWLP_USERDATA) as *const Shared;
                if !p.is_null() {
                    Arc::increment_strong_count(p);
                    let root = Arc::from_raw(p).root();
                    return UiaReturnRawElementProvider(w, wp, lp, &root);
                }
            }
            _ => {}
        }
        DefWindowProcW(w, m, wp, lp)
    }
}
