//! The windows over the frozen screens, one for each. They are made for a capture and gone after it. The window procedure only
//! writes down what happened; one posted message later all of it is handled in one place, as in the windows of the kit.
use crate::front::Front;
use crate::geom::*;
use crate::session::{Out, Pointer, Session, TOOLS};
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
}
type Tell = Box<dyn FnOnce(End)>;

const WM_PUMP: u32 = WM_APP + 1;
const TIP: usize = 1;
const GONE: usize = 2;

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

struct Overlay {
    front: Front,
    gfx: Rc<Gfx>,
    windows: Vec<(HWND, DesktopWindowTarget)>,
    tell: Option<Tell>,
}

thread_local! {
    static ON: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(vec![]) };
    static POSTED: Cell<bool> = const { Cell::new(false) };
    /// The first half of a letter that takes two messages.
    static HIGH: Cell<Option<u16>> = const { Cell::new(None) };
}

pub fn open() -> bool {
    ON.with_borrow(|o| o.is_some())
}

/// The session for a set of frozen screens, with real letters to measure by.
pub fn session(gfx: &Rc<Gfx>, shots: Shots, windows: Vec<Area>, pointer: (i32, i32)) -> Session {
    let shared = gfx.shared.clone();
    Session::new(shots, windows, Rc::new(move |s, size| shared.measure(s, size, crate::mark::TEXT_WEIGHT, None)), pointer)
}

/// Put the frozen screens in front of everything. `tell` hears how it ended, on this thread.
pub fn show(gfx: &Rc<Gfx>, shots: Shots, windows: Vec<Area>, looks: &Looks, tell: Tell) -> Result<()> {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p)?;
        let front = Front::new(gfx, session(gfx, shots, windows, (p.x, p.y)), looks.tokens(), looks.glass)?;
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("Mantel.Capture"), ..Default::default() };
        // Fails for the second capture, which is fine: it is there already.
        RegisterClassExW(&class);
        let mut o = Overlay { front, gfx: gfx.clone(), windows: vec![], tell: Some(tell) };
        for s in &o.front.scenes {
            let a = s.screen.area;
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
        let here = screen_at(&o.front.session.screens, p.x, p.y);
        let all: Vec<HWND> = o.windows.iter().map(|w| w.0).collect();
        // What the windows of the last capture still had to say went with them.
        EVENTS.take();
        POSTED.set(false);
        HIGH.set(None);
        ON.replace(Some(o));
        for w in &all {
            let _ = ShowWindow(*w, SW_SHOWNOACTIVATE);
        }
        // Without the keyboard the pointer still does everything, and the first click brings the keyboard along.
        let _ = SetForegroundWindow(all[here]);
        let _ = SetFocus(Some(all[here]));
        set_cursor();
        Ok(())
    }
}
/// As if Discard had been pressed.
pub fn close() {
    let ended = ON.take();
    if let Some(mut o) = ended {
        destroy(&mut o);
        if let Some(t) = o.tell.take() {
            t(End::Discarded);
        }
    }
}
fn destroy(o: &mut Overlay) {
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
    ON.with_borrow_mut(|on| {
        let Some(o) = on else { return drop(EVENTS.take()) };
        for e in EVENTS.take() {
            // The rest is for nobody once it has ended.
            if last.is_some() {
                break;
            }
            let f = &mut o.front;
            let out = match e {
                Event::Gone => {
                    last = Some(None);
                    continue;
                }
                _ if o.tell.is_none() => continue,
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
                    let _ = SetCursorPos(x, y);
                },
                Some(Out::Color(c)) => {
                    let _ = clip::text(w, &c);
                }
                Some(o) => last = Some(Some(o)),
            }
        }
        if o.tell.is_some() && !matches!(last, Some(None)) {
            // What fails here is painted again with the next movement.
            let _ = o.front.refresh();
            if let Some(d) = o.front.due() {
                unsafe {
                    SetTimer(Some(w), TIP, d.saturating_duration_since(Instant::now()).as_millis() as u32 + 1, None);
                }
            }
        }
    });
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
        Out::SaveAs => match ask_path(w) {
            Ok(Some(p)) => Some(p),
            // Changed one's mind, so everything stays as it was.
            _ => return,
        },
        _ => None,
    };
    let done = ON.with_borrow_mut(|on| {
        let o = on.as_mut()?;
        let tell = o.tell.take()?;
        let (s, a) = (&o.front.session, o.front.session.lit().unwrap_or_default());
        let wait = o.front.leave().unwrap_or(Duration::ZERO);
        unsafe {
            SetTimer(Some(w), GONE, wait.as_millis() as u32 + 10, None);
        }
        // The compositor lets it fade on its own meanwhile.
        let picture = || s.shots.finish(&o.gfx, a, s.marks());
        let scale = s.screens[screen_of(&s.screens, a)].scale;
        let end = match out {
            Out::Copy => picture().map(End::Copy),
            Out::Save => picture().map(End::Save),
            Out::SaveAs => picture().map(|p| End::SaveAs(p, path.unwrap_or_default())),
            Out::Pin => picture().map(|p| End::Pin(p, a, scale)),
            _ => Ok(End::Discarded),
        };
        Some((tell, end.unwrap_or(End::Discarded)))
    });
    if let Some((tell, end)) = done {
        tell(end);
    }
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

/// Every letter that takes a tool is one the keyboard gives without help.
const _: () = {
    let mut i = 0;
    while i < TOOLS.len() {
        assert!(TOOLS[i].3.is_ascii_lowercase());
        i += 1;
    }
};
