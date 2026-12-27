//! The windows over the frozen screens, one for each. They are made for a capture and gone after it. The window procedure only
//! writes down what happened; one posted message later all of it is handled in one place, as in the windows of the kit.
use crate::easel::{self, View};
use crate::front::Front;
use crate::geom::*;
use crate::session::{Hear, Measure, Mode, Out, Pointer, Session, TOOLS};
use crate::shots::{Picture, Shots};
use crate::{clip, store};
use mantel_kit::compose::Gfx;
use mantel_kit::system::Looks;
use mantel_kit::window::key_of;
use mantel_kit::{Key, Mods};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

/// How a capture ended.
pub enum End {
    Discarded,
    Copy(Picture),
    Save(Picture),
    SaveAs(Picture, PathBuf),
    Pin(Picture, Area, f32),
    /// This is to be recorded, once the overlay is gone. It ends like a discarded one, and nobody has to call [`settled`].
    Record {
        area: Area,
        mode: Mode,
        hear: Hear,
    },
    /// These were chosen, in this order. It ends like a discarded one, too.
    Places(Vec<(i32, i32)>),
}
type Tell = Rc<dyn Fn(End)>;

const WM_PUMP: u32 = WM_APP + 1;
const TIP: usize = 1;
const GONE: usize = 2;
const ESC: i32 = 1;

enum Event {
    Move(i32, i32, Mods),
    Down(i32, i32, Mods),
    Up(i32, i32, Mods),
    Lost,
    Key(Key, Mods),
    Rest,
    Gone,
    Discard,
}

#[derive(Clone, Copy, PartialEq)]
enum Now {
    Open,
    /// The dialog for a file is open. `end` if the screens became useless meanwhile.
    Asking {
        end: bool,
    },
    /// The picture is made, but nobody knows yet whether it is copied or saved. Until then all that was drawn is kept.
    Waiting {
        hidden: bool,
    },
    /// Only the last of the fading is left.
    Over,
}

struct Overlay {
    front: Front,
    gfx: Rc<Gfx>,
    windows: Vec<(HWND, DesktopWindowTarget)>,
    /// How the picture that is drawn on lies on the screen. `None` for frozen screens, where a pixel is a pixel.
    view: Option<View>,
    now: Now,
    tell: Tell,
}
impl Overlay {
    fn inside(&self, x: i32, y: i32) -> (i32, i32) {
        self.view.map_or((x, y), |v| v.inside(x, y))
    }
    fn all(&self) -> Vec<HWND> {
        self.windows.iter().map(|w| w.0).collect()
    }
}

thread_local! {
    static ON: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(vec![]) };
    static POSTED: Cell<bool> = const { Cell::new(false) };
    /// The first half of a letter that takes two messages.
    static HIGH: Cell<Option<u16>> = const { Cell::new(None) };
    /// Esc comes here although another program has the keyboard.
    static ESC_TAKEN: Cell<bool> = const { Cell::new(false) };
}

pub fn open() -> bool {
    ON.with_borrow(|o| o.is_some())
}
/// It has ended or is about to.
pub fn leaving() -> bool {
    ON.with_borrow(|o| o.as_ref().is_some_and(|o| matches!(o.now, Now::Waiting { .. } | Now::Over)))
}

/// The session for a set of frozen screens, with real letters to measure by.
pub fn session(gfx: &Rc<Gfx>, shots: Shots, windows: Vec<Area>, pointer: (i32, i32)) -> Session {
    Session::new(shots, windows, measure(gfx), pointer)
}
pub fn measure(gfx: &Rc<Gfx>) -> Measure {
    let shared = gfx.shared.clone();
    Rc::new(move |s, size| shared.measure(s, size, crate::mark::TEXT_WEIGHT, None))
}
fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Put the frozen screens in front of everything. `tell` hears how it ended, on this thread. After anything but a discarded one
/// [`settled`] has to be called, and if that says that it failed, `tell` can hear of another end.
pub fn show(gfx: &Rc<Gfx>, shots: Shots, windows: Vec<Area>, looks: &Looks, tell: Tell) -> Result<()> {
    open_with(gfx, Front::new(gfx, session(gfx, shots, windows, pointer()), looks.tokens(), looks.glass)?, None, tell)
}
/// The same to choose what is recorded, beginning with `mode`.
pub fn choose(gfx: &Rc<Gfx>, shots: Shots, windows: Vec<Area>, looks: &Looks, (mode, hear): (Mode, Hear), tell: Tell) -> Result<()> {
    let mut s = session(gfx, shots, windows, pointer());
    (s.mode, s.record) = (mode, Some(hear));
    open_with(gfx, Front::new(gfx, s, looks.tokens(), looks.glass)?, None, tell)
}
/// The same to choose places, beginning with those there are.
pub fn places(gfx: &Rc<Gfx>, shots: Shots, looks: &Looks, have: &[(i32, i32)], tell: Tell) -> Result<()> {
    let s = Session::places(shots, measure(gfx), pointer(), have);
    open_with(gfx, Front::new(gfx, s, looks.tokens(), looks.glass)?, None, tell)
}
/// Put a picture to draw on in front of everything on the screen of the pointer. The rest is as with [`show`].
pub fn draw_on(gfx: &Rc<Gfx>, p: Picture, screens: &[Screen], looks: &Looks, tell: Tell) -> Result<()> {
    let at = pointer();
    let screen = *screens.get(screen_at(screens, at.0, at.1)).ok_or_else(Error::empty)?;
    let (front, view) = easel::front(gfx, p, screen, at, looks.tokens(), looks.glass)?;
    open_with(gfx, front, Some(view), tell)
}
fn open_with(gfx: &Rc<Gfx>, front: Front, view: Option<View>, tell: Tell) -> Result<()> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("Mantel.Capture"), ..Default::default() };
        // Fails for the second capture, which is fine: it is there already.
        RegisterClassExW(&class);
        let mut o = Overlay { front, gfx: gfx.clone(), windows: vec![], view, now: Now::Open, tell };
        for s in &o.front.scenes {
            let a = view.map_or(s.screen.area, |v| v.screen.area);
            let w = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, class.lpszClassName, w!("Capture"), WS_POPUP, a.x, a.y, a.w, a.h, None, None, Some(instance), None);
            let made = w.and_then(|w| {
                let set = |what: DWMWINDOWATTRIBUTE| DwmSetWindowAttribute(w, what, &1i32 as *const i32 as _, 4);
                // It has to be there at once and look like the screen, so nothing of it may fly in.
                let _ = set(DWMWA_TRANSITIONS_FORCEDISABLED);
                let _ = set(DWMWA_USE_HOSTBACKDROPBRUSH);
                let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(w, false).inspect_err(|_| {
                    let _ = DestroyWindow(w);
                })?;
                target.SetRoot(&s.root).map(|()| (w, target))
            });
            match made {
                Ok(w) => o.windows.push(w),
                Err(e) => {
                    o.windows.iter().for_each(|w| drop(DestroyWindow(w.0)));
                    return Err(e);
                }
            }
        }
        // What the windows of the last capture still had to say went with them.
        EVENTS.take();
        POSTED.set(false);
        HIGH.set(None);
        ON.replace(Some(o));
        appear();
        Ok(())
    }
}
fn appear() {
    let Some((all, screens)) = ON.with_borrow(|o| o.as_ref().map(|o| (o.all(), o.view.map_or_else(|| o.front.session.screens.clone(), |v| vec![v.screen])))) else { return };
    unsafe {
        for w in &all {
            let _ = ShowWindow(*w, SW_SHOWNOACTIVATE);
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Windows may refuse. Then the pointer still does everything, `listen` sees to Esc, and the first click brings the keyboard
        // along.
        if let Some(w) = all.get(screen_at(&screens, p.x, p.y)) {
            let _ = SetForegroundWindow(*w);
        }
    }
    listen();
    set_cursor();
}

/// Whether Esc has to be asked for, because it would go to a program that nobody can see.
fn deaf(now: Now, ours: &[HWND], front: HWND) -> bool {
    now == Now::Open && !ours.is_empty() && !ours.contains(&front)
}
/// Esc always gets one out of here, also if the keyboard never came or went away with Alt+Tab.
fn listen() {
    let Some((now, ours)) = ON.with_borrow(|o| o.as_ref().map(|o| (o.now, o.all()))) else { return };
    let want = deaf(now, &ours, unsafe { GetForegroundWindow() });
    if want != ESC_TAKEN.get() {
        ESC_TAKEN.set(want);
        unsafe {
            if !want {
                let _ = UnregisterHotKey(Some(ours[0]), ESC);
            } else if RegisterHotKey(Some(ours[0]), ESC, MOD_NOREPEAT, VK_ESCAPE.0 as u32).is_err() {
                // Somebody else has it. It is tried again when something happens.
                ESC_TAKEN.set(false);
            }
        }
    }
}
/// What was asked for with the last picture is done, and all can go. Or it failed: then everything is there again, with the reason.
pub fn settled(r: std::result::Result<(), String>) {
    let now = ON.with_borrow(|o| o.as_ref().map(|o| o.now));
    let Some(Now::Waiting { hidden }) = now else { return };
    match r {
        Err(why) => back(why),
        Ok(()) if hidden => {
            if let Some(mut o) = ON.take() {
                destroy(&mut o);
            }
        }
        Ok(()) => ON.with_borrow_mut(|o| o.iter_mut().for_each(|o| o.now = Now::Over)),
    }
}
fn back(why: String) {
    ON.with_borrow_mut(|on| {
        let Some(o) = on else { return };
        o.now = Now::Open;
        for w in o.all() {
            unsafe {
                let _ = KillTimer(Some(w), GONE);
            }
        }
        // What fails here is painted again with the next movement.
        let _ = o.front.back(why);
    });
    appear();
}
/// As if Discard had been pressed.
pub fn close() {
    let ended = ON.take();
    if let Some(mut o) = ended {
        destroy(&mut o);
        if matches!(o.now, Now::Open | Now::Asking { .. }) {
            (o.tell)(End::Discarded);
        }
    }
}
fn destroy(o: &mut Overlay) {
    if let Some(w) = o.windows.first().filter(|_| ESC_TAKEN.take()) {
        unsafe {
            let _ = UnregisterHotKey(Some(w.0), ESC);
        }
    }
    for (w, target) in o.windows.drain(..) {
        drop(target);
        unsafe {
            let _ = DestroyWindow(w);
        }
    }
}

fn put(w: HWND, e: Event) {
    EVENTS.with_borrow_mut(|v| v.push(e));
    if !POSTED.replace(true) {
        unsafe {
            let _ = PostMessageW(Some(w), WM_PUMP, WPARAM(0), LPARAM(0));
        }
    }
}

fn pump(w: HWND) {
    POSTED.set(false);
    let mut last = None;
    let mut hide = vec![];
    ON.with_borrow_mut(|on| {
        let Some(o) = on else { return drop(EVENTS.take()) };
        for e in EVENTS.take() {
            // The rest is for nobody once it has ended.
            if last.is_some() {
                break;
            }
            let e = match e {
                Event::Move(x, y, m) => Event::Move(o.inside(x, y).0, o.inside(x, y).1, m),
                Event::Down(x, y, m) => Event::Down(o.inside(x, y).0, o.inside(x, y).1, m),
                Event::Up(x, y, m) => Event::Up(o.inside(x, y).0, o.inside(x, y).1, m),
                e => e,
            };
            let f = &mut o.front;
            let out = match e {
                Event::Gone => {
                    match &mut o.now {
                        Now::Over => last = Some(None),
                        Now::Waiting { hidden } => {
                            *hidden = true;
                            hide = o.windows.iter().map(|w| w.0).collect();
                        }
                        _ => {}
                    }
                    continue;
                }
                Event::Discard if matches!(o.now, Now::Asking { .. }) => {
                    o.now = Now::Asking { end: true };
                    continue;
                }
                _ if o.now != Now::Open => continue,
                Event::Move(x, y, m) => f.moved(x, y, m),
                Event::Down(x, y, m) => f.down(x, y, m),
                Event::Up(x, y, m) => f.up(x, y, m),
                Event::Key(k, m) => f.key(k, m),
                Event::Lost => {
                    f.lost();
                    None
                }
                Event::Rest => None,
                Event::Discard => Some(Out::Discard),
            };
            match out {
                None => {}
                Some(Out::Pointer(x, y)) => unsafe {
                    let (x, y) = o.view.map_or((x, y), |v| v.outside(x, y));
                    let _ = SetCursorPos(x, y);
                },
                Some(Out::Color(c)) => {
                    let _ = clip::text(w, &c);
                }
                Some(o) => last = Some(Some(o)),
            }
        }
        if o.now == Now::Open {
            // What fails here is painted again with the next movement.
            let _ = o.front.refresh();
            if let Some(d) = o.front.due() {
                unsafe {
                    SetTimer(Some(w), TIP, d.saturating_duration_since(Instant::now()).as_millis() as u32 + 1, None);
                }
            }
        }
    });
    for w in hide {
        unsafe {
            let _ = ShowWindow(w, SW_HIDE);
        }
    }
    listen();
    set_cursor();
    match last {
        Some(None) => {
            if let Some(mut o) = ON.take() {
                destroy(&mut o);
            }
        }
        Some(Some(out)) => end(w, out),
        None => {}
    }
}

/// Nothing may be borrowed here: the dialog handles messages while it is open, and whoever hears of the end may do anything.
fn end(w: HWND, out: Out) {
    let path = match out {
        Out::SaveAs => match ask(w) {
            Ok(Some(p)) => Some(p),
            // Changed one's mind, so everything stays as it was.
            Ok(None) => return,
            Err(e) => return back(format!("The folders could not be shown: {}", e.message())),
        },
        _ => None,
    };
    let done = ON.with_borrow_mut(|on| {
        let o = on.as_mut()?;
        let (s, a) = (&o.front.session, o.front.session.lit().unwrap_or_default());
        let wait = o.front.leave().unwrap_or(Duration::ZERO);
        unsafe {
            SetTimer(Some(w), GONE, wait.as_millis() as u32 + 10, None);
        }
        // The compositor lets it fade on its own meanwhile.
        // A graphics device can be lost at any time, and a new one draws the same.
        let picture = || s.shots.finish(&o.gfx, a, s.marks()).or_else(|_| s.shots.finish(&*Gfx::new()?, a, s.marks()));
        let scale = s.screens[screen_of(&s.screens, a)].scale;
        let end = match out {
            Out::Copy => picture().map(End::Copy),
            Out::Save => picture().map(End::Save),
            Out::SaveAs => picture().map(|p| End::SaveAs(p, path.unwrap_or_default())),
            // Where it was seen, and as large as it is.
            Out::Pin => picture().map(|p| match o.view {
                Some(v) => End::Pin(p, area(v.outside(a.x, a.y).0, v.outside(a.x, a.y).1, a.w, a.h).within(v.screen.area), v.screen.scale),
                None => End::Pin(p, a, scale),
            }),
            Out::Record => Ok(End::Record { area: a, mode: s.mode, hear: s.record.unwrap_or_default() }),
            Out::Places => Ok(End::Places(s.chosen_places())),
            _ => Ok(End::Discarded),
        };
        if let Ok(end) = &end {
            o.now = if matches!(end, End::Discarded | End::Record { .. } | End::Places(_)) { Now::Over } else { Now::Waiting { hidden: false } };
        }
        Some((o.tell.clone(), end))
    });
    listen();
    match done {
        Some((tell, Ok(end))) => tell(end),
        Some((_, Err(e))) => back(format!("The picture could not be made: {}", e.message())),
        None => {}
    }
}

/// The dialog keeps only its owner from being used, so the windows on the other screens are switched off here meanwhile.
fn ask(owner: HWND) -> Result<Option<PathBuf>> {
    let set = |now: Now| {
        ON.with_borrow_mut(|on| {
            let Some(o) = on else { return (now, vec![]) };
            (std::mem::replace(&mut o.now, now), o.all().into_iter().filter(|w| *w != owner).collect::<Vec<_>>())
        })
    };
    let others = |v: Vec<HWND>, on: bool| {
        v.into_iter().for_each(|w| unsafe {
            let _ = EnableWindow(w, on);
        })
    };
    others(set(Now::Asking { end: false }).1, false);
    listen();
    let path = ask_path(owner);
    let (was, v) = set(Now::Open);
    others(v, true);
    listen();
    if was == (Now::Asking { end: true }) && !matches!(path, Ok(Some(_))) {
        put(owner, Event::Discard);
        return Ok(None);
    }
    path
}

fn ask_path(owner: HWND) -> Result<Option<PathBuf>> {
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("PNG"), pszSpec: w!("*.png") }])?;
        d.SetDefaultExtension(w!("png"))?;
        d.SetFileName(&HSTRING::from(store::name(store::now())))?;
        // It is not a document that was worked on, so it need not show up among the recent ones.
        d.SetOptions(d.GetOptions()? | FOS_DONTADDTORECENT | FOS_FORCEFILESYSTEM)?;
        if d.Show(Some(owner)).is_err() {
            return Ok(None);
        }
        let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(HSTRING::from_wide(name.as_wide()).to_os_string());
        CoTaskMemFree(Some(name.0 as _));
        Ok(Some(path))
    }
}

fn set_cursor() {
    let Some(p) = ON.with_borrow(|o| o.as_ref().map(|o| o.front.cursor())) else { return };
    let id = match p {
        Pointer::Cross => IDC_CROSS,
        Pointer::Arrow => IDC_ARROW,
        Pointer::Move => IDC_SIZEALL,
        Pointer::Text => IDC_IBEAM,
        Pointer::Pull(Grip(_, 0)) => IDC_SIZEWE,
        Pointer::Pull(Grip(0, _)) => IDC_SIZENS,
        Pointer::Pull(Grip(a, b)) if a == b => IDC_SIZENWSE,
        Pointer::Pull(_) => IDC_SIZENESW,
    };
    unsafe {
        SetCursor(LoadCursorW(None, id).ok());
    }
}
fn mods(repeat: bool) -> Mods {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    Mods { shift: down(VK_SHIFT), ctrl: down(VK_CONTROL), alt: down(VK_MENU), repeat }
}

unsafe extern "system" fn procedure(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        // Pixels of the desktop, also while the pointer is over another screen.
        let here = || {
            let mut p = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
            let _ = ClientToScreen(w, &mut p);
            (p.x, p.y)
        };
        let done = LRESULT(0);
        match m {
            WM_PUMP => pump(w),
            WM_MOUSEMOVE => put(w, Event::Move(here().0, here().1, mods(false))),
            WM_LBUTTONDOWN => {
                SetCapture(w);
                put(w, Event::Down(here().0, here().1, mods(false)));
            }
            WM_LBUTTONUP => {
                put(w, Event::Up(here().0, here().1, mods(false)));
                let _ = ReleaseCapture();
            }
            WM_CAPTURECHANGED => put(w, Event::Lost),
            // The other button goes one step back.
            WM_RBUTTONUP => put(w, Event::Key(Key::Escape, Mods::default())),
            // One step back like any other, and now Windows lets the keyboard come here.
            WM_HOTKEY => {
                let _ = SetForegroundWindow(w);
                put(w, Event::Key(Key::Escape, Mods::default()));
            }
            WM_ACTIVATE => {
                put(w, Event::Rest);
                return DefWindowProcW(w, m, wp, lp);
            }
            WM_SETCURSOR => {
                set_cursor();
                return LRESULT(1);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let held = mods(lp.0 & (1 << 30) != 0);
                if m == WM_SYSKEYDOWN && wp.0 as u16 == VK_F4.0 {
                    put(w, Event::Discard);
                } else if let Some(k) = key_of(wp.0 as u16, held) {
                    put(w, Event::Key(k, held));
                }
            }
            // Alt alone would open a menu that is not there, and hold everything up.
            WM_SYSKEYUP | WM_SYSCHAR => {}
            WM_CHAR => {
                let unit = wp.0 as u16;
                let before = HIGH.take();
                if (0xd800..0xdc00).contains(&unit) {
                    HIGH.set(Some(unit));
                } else if let Some(Ok(c)) = char::decode_utf16(before.into_iter().chain([unit])).last().filter(|c| c.as_ref().is_ok_and(|c| !c.is_control())) {
                    put(w, Event::Key(Key::Char(c), Mods { repeat: lp.0 & (1 << 30) != 0, ..Mods::default() }));
                }
            }
            WM_TIMER => {
                let _ = KillTimer(Some(w), wp.0);
                put(w, if wp.0 == GONE { Event::Gone } else { Event::Rest });
            }
            // The frozen screens do not fit the real ones any more.
            WM_DISPLAYCHANGE | WM_CLOSE => put(w, Event::Discard),
            // Its size is in pixels and right as it is.
            WM_DPICHANGED => {}
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(w, m, wp, lp),
        }
        done
    }
}

/// An overlay with no window at all, for tests.
#[cfg(test)]
pub mod bare {
    use super::*;
    pub fn open(gfx: &Rc<Gfx>, front: Front, tell: Tell) {
        ON.replace(Some(Overlay { front, gfx: gfx.clone(), windows: vec![], view: None, now: Now::Open, tell }));
    }
    pub fn press(out: Out) {
        end(HWND::default(), out);
    }
    /// The fading is over.
    pub fn faded() {
        put(HWND::default(), Event::Gone);
        pump(HWND::default());
    }
    /// While the dialog for a file is open, whatever is pressed on another screen.
    pub fn key_while_asking(k: Key) {
        ON.with_borrow_mut(|o| o.as_mut().unwrap().now = Now::Asking { end: false });
        put(HWND::default(), Event::Key(k, Mods::default()));
        pump(HWND::default());
        ON.with_borrow_mut(|o| {
            let was = std::mem::replace(&mut o.as_mut().unwrap().now, Now::Open);
            assert!(was == Now::Asking { end: false }, "it did something");
        });
    }
    /// How many marks there are, and what went wrong.
    pub fn state() -> Option<(usize, Option<String>)> {
        ON.with_borrow(|o| o.as_ref().map(|o| (o.front.session.marks().len(), o.front.trouble().map(String::from))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn esc_is_asked_for_only_while_the_keyboard_is_elsewhere() {
        let w = |n: isize| HWND(n as _);
        let ours = [w(1), w(2)];
        assert!(deaf(Now::Open, &ours, w(9)) && deaf(Now::Open, &ours, w(0)));
        assert!(!deaf(Now::Open, &ours, w(2)), "on either screen");
        for now in [Now::Asking { end: false }, Now::Waiting { hidden: false }, Now::Over] {
            assert!(!deaf(now, &ours, w(9)), "then Esc is for others");
        }
        assert!(!deaf(Now::Open, &[], w(9)));
    }
}

/// Every letter that takes a tool is one the keyboard gives without help.
const _: () = {
    let mut i = 0;
    while i < TOOLS.len() {
        assert!(TOOLS[i].3.is_ascii_lowercase());
        i += 1;
    }
};
