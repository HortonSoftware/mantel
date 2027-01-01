//! All that asks Windows something or tells it something. Nothing is decided here. With `MANTEL_TEST` there is a made-up desktop without
//! windows instead.
use crate::engine::{Before, Hand, Id, Program, Screen, Seen, Shape, Step, View};
use crate::geom::{rect, Rect};
use crate::kind::{program, shy, Facts, Kind};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub trait World {
    /// How the desktop is. `known`: those that are wanted also while they are hidden.
    fn view(&mut self, floats: &[String], known: &HashSet<Id>) -> View;
    /// Only the screens, while nobody wants to know about windows.
    fn screens(&self) -> Vec<Screen>;
    fn run(&mut self, steps: &[Step]);
    /// How round windows become from now on, from 0 to 100.
    fn corners(&mut self, _: u8) {}
    /// What one sees of a window.
    fn place(&self, id: Id) -> Option<Rect>;
    /// How a dragged window is just now. Cheap enough for every movement.
    fn hand(&self, id: Id) -> Option<Hand>;
    /// Whether the person holds it with the mouse right now.
    fn in_hand(&self, id: Id) -> bool;
    /// The button of the mouse is down.
    fn pressed(&self) -> bool {
        self.real() && crate::keys::button()
    }
    /// Its program has not answered Windows for some seconds.
    fn hangs(&self, id: Id) -> bool;
    fn thread(&self, id: Id) -> u32;
    /// The name of its program, for the person.
    fn program(&mut self, id: Id) -> String;
    /// The same as it stands on the list.
    fn stem(&self, id: Id) -> String;
    /// What stands in its title. It is private: only for the person, and never written down.
    fn title(&self, id: Id) -> String;
    /// Whether there is anything to listen to.
    fn real(&self) -> bool;
    /// Whether the keyboard may be listened to as well.
    fn keys(&self) -> bool {
        self.real()
    }
}

/// Nothing real may be touched.
pub fn dry() -> bool {
    std::env::var_os("MANTEL_TEST").is_some()
}

pub struct Dry;
impl World for Dry {
    fn view(&mut self, _: &[String], _: &HashSet<Id>) -> View {
        View { screens: self.screens(), ..View::default() }
    }
    fn screens(&self) -> Vec<Screen> {
        let screen = |n: i32, x: i32, w: i32| Screen { key: format!("made-up-{n}"), name: format!("DISPLAY{n}"), area: rect(x, 0, w, 1440), work: rect(x, 48, w, 1392), scale: 1.0 };
        vec![screen(1, 0, 3440), screen(2, 3440, 3440), screen(3, 6880, 2560)]
    }
    fn run(&mut self, _: &[Step]) {}
    fn place(&self, _: Id) -> Option<Rect> {
        None
    }
    fn hand(&self, _: Id) -> Option<Hand> {
        None
    }
    fn in_hand(&self, _: Id) -> bool {
        false
    }
    fn hangs(&self, _: Id) -> bool {
        false
    }
    fn thread(&self, _: Id) -> u32 {
        0
    }
    fn program(&mut self, _: Id) -> String {
        String::new()
    }
    fn stem(&self, _: Id) -> String {
        String::new()
    }
    fn title(&self, _: Id) -> String {
        String::new()
    }
    fn real(&self) -> bool {
        false
    }
}

/// What does not change while a window lives.
struct Known {
    pid: u32,
    program: String,
    /// Such a window is better not arranged by itself.
    shy: bool,
    path: String,
    above_us: bool,
    /// False for a window of the Store whose app is not in it yet.
    sure: bool,
    /// What it calls itself, once somebody has asked.
    called: Option<String>,
    /// Asked anew where the scale is another one.
    least: Option<(f32, (i32, i32))>,
    /// Where we have sent it.
    sent: Option<Rect>,
    /// Of a frame of the Store that is hidden though it is not minimised: whether its app was closed. Asked once, at the start of it: on
    /// another virtual desktop the app is still in it then.
    empty: Option<bool>,
}
pub struct Real {
    known: HashMap<Id, Known>,
    /// How many rights we have, and nobody with more can be moved.
    level: u32,
    corners: u8,
}
impl Default for Real {
    fn default() -> Self {
        // SAFETY: the pseudo handle needs no closing.
        Real { known: HashMap::new(), level: unsafe { level(GetCurrentProcess()) }.unwrap_or(0), corners: 100 }
    }
}

fn hwnd(id: Id) -> HWND {
    HWND(id as *mut c_void)
}
fn of(r: RECT) -> Rect {
    rect(r.left, r.top, r.right - r.left, r.bottom - r.top)
}
fn to(r: Rect) -> RECT {
    RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}
fn text(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())])
}

/// The integrity level of a process. None: we may not even ask.
unsafe fn level(process: HANDLE) -> Option<u32> {
    // SAFETY: the buffer is large enough for the label with its short identifier, and aligned for it.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let (mut b, mut n) = ([0u64; 16], 0);
        let got = GetTokenInformation(token, TokenIntegrityLevel, Some(b.as_mut_ptr().cast()), size_of_val(&b) as u32, &mut n);
        let _ = CloseHandle(token);
        got.ok()?;
        let sid = (*b.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        Some(*GetSidSubAuthority(sid, u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1)?))
    }
}
/// The path of a program, and whether it has more rights than we have.
fn about(pid: u32, ours: u32) -> (String, bool) {
    // SAFETY: the handle is closed, and the buffer knows its size.
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return (String::new(), true) };
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let path = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).map(|()| text(&b[..n as usize])).unwrap_or_default();
        let above = level(p).is_none_or(|l| l > ours);
        let _ = CloseHandle(p);
        (path, above)
    }
}
/// What a program calls itself.
fn described(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: Windows points into the buffer, which lives until the end.
    unsafe {
        let n = GetFileVersionInfoSizeW(&path, None);
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&path, None, n, b.as_mut_ptr().cast()).ok().filter(|_| n > 0)?;
        let (mut at, mut len) = (std::ptr::null_mut::<c_void>(), 0u32);
        VerQueryValueW(b.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut at, &mut len).ok().ok().filter(|()| len >= 4 && !at.is_null())?;
        let (lang, page) = (*at.cast::<u16>(), *at.cast::<u16>().add(1));
        let name = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{page:04x}\\FileDescription"));
        VerQueryValueW(b.as_ptr().cast(), &name, &mut at, &mut len).ok().ok().filter(|()| len > 1 && !at.is_null())?;
        let s = text(std::slice::from_raw_parts(at.cast::<u16>(), len as usize)).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

unsafe extern "system" fn each_window(h: HWND, all: LPARAM) -> BOOL {
    // SAFETY: `all` is the vector of the one who asks, for as long as it asks.
    unsafe { (*(all.0 as *mut Vec<HWND>)).push(h) };
    true.into()
}
unsafe extern "system" fn each_monitor(m: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
    // SAFETY: as above.
    unsafe { (*(all.0 as *mut Vec<HMONITOR>)).push(m) };
    true.into()
}

fn screens() -> Vec<(HMONITOR, Screen)> {
    let mut all: Vec<HMONITOR> = vec![];
    // SAFETY: every structure knows its size and lives through its call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each_monitor), LPARAM(&raw mut all as isize));
        let mut out: Vec<(HMONITOR, Screen)> = vec![];
        for m in all {
            let mut i = MONITORINFOEXW::default();
            i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if !GetMonitorInfoW(m, (&raw mut i).cast()).as_bool() {
                continue;
            }
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let known = EnumDisplayDevicesW(PCWSTR(i.szDevice.as_ptr()), 0, &mut d, EDD_GET_DEVICE_INTERFACE_NAME).as_bool();
            let name = text(&i.szDevice).trim_start_matches(r"\\.\").to_string();
            let mut key = if known { text(&d.DeviceID) } else { String::new() };
            if key.is_empty() || out.iter().any(|s| s.1.key == key) {
                key = name.clone();
            }
            out.push((m, Screen { key, name, area: of(i.monitorInfo.rcMonitor), work: of(i.monitorInfo.rcWork), scale: x as f32 / 96.0 }));
        }
        out
    }
}
/// Window placements count from the corner of the work area, and everything else from that of the screen.
fn shift(r: Rect, sign: i32) -> Rect {
    // SAFETY: the structures live through the calls.
    unsafe {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromRect(&to(r), MONITOR_DEFAULTTONEAREST), &mut i).as_bool() {
            return r;
        }
        rect(r.x + sign * (i.rcWork.left - i.rcMonitor.left), r.y + sign * (i.rcWork.top - i.rcMonitor.top), r.w, r.h)
    }
}
fn attribute<T: Default>(h: HWND, what: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut v = T::default();
    // SAFETY: the value is as large as it says.
    unsafe { DwmGetWindowAttribute(h, what, (&raw mut v).cast(), size_of::<T>() as u32) }.ok().map(|()| v)
}
fn outer(h: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    // SAFETY: the rectangle lives through the call.
    unsafe { GetWindowRect(h, &mut r) }.ok().map(|()| of(r))
}
/// Without the invisible borders to pull at.
fn shown(h: HWND) -> Option<Rect> {
    attribute::<RECT>(h, DWMWA_EXTENDED_FRAME_BOUNDS).map(of).filter(|r| r.w > 0 && r.h > 0).or_else(|| outer(h))
}
/// How far the window reaches beyond what one sees: left, top, right, bottom.
fn borders(h: HWND) -> [i32; 4] {
    // SAFETY: no pointers.
    let large = unsafe { IsZoomed(h).as_bool() };
    match (outer(h), shown(h)) {
        // As it will be once it is not maximised any more. If that is wrong, it shows when we look again.
        _ if large => {
            // SAFETY: no pointers.
            let b = unsafe {
                let dpi = GetDpiForWindow(h).max(96);
                GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) - 1
            };
            [b, 0, b, b]
        }
        (Some(o), Some(s)) => [s.x - o.x, s.y - o.y, o.right() - s.right(), o.bottom() - s.bottom()].map(|d| if (0..=64).contains(&d) { d } else { 0 }),
        _ => [0; 4],
    }
}

const SHELL: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "ForegroundStaging",
    "ApplicationManager_DesktopShellWindow",
];

/// Apps of the Store are in one of these. Windows keeps it, hidden, when the app is closed.
const FRAME: &str = "ApplicationFrameWindow";

impl Real {
    fn known(&mut self, h: HWND, class: &str) -> &mut Known {
        let id = h.0 as Id;
        let mut pid = 0;
        // SAFETY: the number lives through the call.
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        let old = self.known.get(&id).filter(|k| k.pid == pid);
        if old.is_none_or(|k| !k.sure) {
            let app = if class == FRAME { hosted(h) } else { Some(pid) };
            if old.is_none() || app.is_some() {
                let (least, sent, empty) = old.map_or((None, None, None), |k| (k.least, k.sent, k.empty));
                let (path, above_us) = about(app.unwrap_or(pid), self.level);
                let program = program(&path);
                self.known.insert(id, Known { pid, shy: shy(&program, class), program, path, above_us, sure: app.is_some(), called: None, least, sent, empty });
            }
        }
        self.known.get_mut(&id).expect("it was just put there")
    }
    fn seen(&mut self, h: HWND, all: &[(HMONITOR, Screen)], floats: &[String], known: bool, active: bool) -> Option<Seen> {
        // SAFETY: plain questions about a window, which may be gone by now; then they fail.
        unsafe {
            let visible = IsWindowVisible(h).as_bool();
            if !visible && !known {
                return None;
            }
            let has = |all: isize, what: u32| all as u32 & what != 0;
            let (style, ex) = (GetWindowLongPtrW(h, GWL_STYLE), GetWindowLongPtrW(h, GWL_EXSTYLE));
            let (away, large) = (!visible || IsIconic(h).as_bool(), IsZoomed(h).as_bool());
            let place = shown(h)?;
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(h, &mut p).ok()?;
            let normal = shift(of(p.rcNormalPosition), 1);
            let monitor = if IsIconic(h).as_bool() { MonitorFromRect(&to(normal), MONITOR_DEFAULTTONEAREST) } else { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
            let screen = all.iter().position(|m| m.0 == monitor)?;
            let mut facts = Facts {
                sizable: has(style, WS_THICKFRAME.0),
                ordinary: style as u32 & WS_CAPTION.0 == WS_CAPTION.0 || has(style, WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) || has(ex, WS_EX_APPWINDOW.0),
                tool: has(ex, WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
                clear: has(ex, WS_EX_TRANSPARENT.0),
                topmost: has(ex, WS_EX_TOPMOST.0),
                maximised: large,
                place,
                screen: all[screen].1.area,
                ..Facts::default()
            };
            // Most windows are none for us, and it is quicker not to ask any further.
            if !known && !active && (!facts.sizable || !facts.ordinary || facts.tool || facts.topmost) && !facts.full() {
                return None;
            }
            let mut class = [0u16; 64];
            let n = GetClassNameW(h, &mut class).max(0) as usize;
            let class = text(&class[..n]);
            facts.shell = SHELL.contains(&class.as_str());
            // A hidden window as the owner is only how some programs are made.
            facts.dialog = class == "#32770" || has(ex, WS_EX_DLGMODALFRAME.0) || GetWindow(h, GW_OWNER).is_ok_and(|o| IsWindowVisible(o).as_bool());
            let here = attribute::<u32>(h, DWMWA_CLOAKED).unwrap_or(0) == 0;
            if here && self.known.get(&(h.0 as Id)).is_some_and(|k| k.empty == Some(true)) {
                // An app is opened in it, perhaps another one.
                self.known.remove(&(h.0 as Id));
            }
            let about = self.known(h, &class);
            if here {
                about.empty = None;
            } else if class == FRAME && !IsIconic(h).as_bool() && *about.empty.get_or_insert_with(|| hosted(h).is_none()) {
                // Nothing is in it. Once it is used again, it is a new window.
                return None;
            }
            (facts.above_us, facts.program) = (about.above_us, about.program.clone());
            let kind = facts.kind(floats);
            let scale = all[screen].1.scale;
            if kind != Kind::Never && !away && here && about.least.is_none_or(|l| l.0 != scale) {
                about.least = Some((scale, least(h)));
            }
            let shape = if away {
                Shape::Away
            } else if facts.full() {
                Shape::Full
            } else if large {
                Shape::Large
            } else {
                Shape::Normal
            };
            if kind == Kind::Never && shape != Shape::Full && !known && !active {
                return None;
            }
            let busy = shape == Shape::Normal && about.sent.is_some_and(|s| s != place) && !answers(h);
            let was_large = large || (IsIconic(h).as_bool() && p.flags.contains(WPF_RESTORETOMAXIMIZED));
            let before = Before { outer: if large || IsIconic(h).as_bool() { normal } else { outer(h)? }, large: was_large };
            Some(Seen { id: h.0 as Id, pid: about.pid, kind, shape, here, screen, place, snapped: IsWindowArranged(h).as_bool(), least: about.least.unwrap_or_default().1, busy, before })
        }
    }
}
/// Apps of the Store have their windows in a frame of Windows.
fn hosted(h: HWND) -> Option<u32> {
    let mut all: Vec<HWND> = vec![];
    // SAFETY: the vector lives through the call.
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(each_window), LPARAM(&raw mut all as isize));
        all.into_iter().find_map(|c| {
            let mut class = [0u16; 64];
            let n = GetClassNameW(c, &mut class).max(0) as usize;
            let mut pid = 0;
            GetWindowThreadProcessId(c, Some(&mut pid));
            (text(&class[..n]) == "Windows.UI.Core.CoreWindow").then_some(pid)
        })
    }
}
/// Whether its program is listening just now.
fn answers(h: HWND) -> bool {
    // SAFETY: no pointers, and a program that hangs is not waited for.
    unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 60, None) }.0 != 0
}
/// What a window says is its least size, without the invisible borders.
fn least(h: HWND) -> (i32, i32) {
    // SAFETY: Windows carries this structure over to the other program and back. A program that hangs is not waited for.
    unsafe {
        let (w, t) = (GetSystemMetrics(SM_CXMINTRACK), GetSystemMetrics(SM_CYMINTRACK));
        let (x, y) = (GetSystemMetrics(SM_CXMAXTRACK), GetSystemMetrics(SM_CYMAXTRACK));
        let mut i = MINMAXINFO { ptMaxSize: POINT { x, y }, ptMinTrackSize: POINT { x: w, y: t }, ptMaxTrackSize: POINT { x, y }, ..Default::default() };
        SendMessageTimeoutW(h, WM_GETMINMAXINFO, WPARAM(0), LPARAM(&raw mut i as isize), SMTO_ABORTIFHUNG | SMTO_BLOCK, 60, None);
        let b = borders(h);
        ((i.ptMinTrackSize.x - b[0] - b[2]).max(0), (i.ptMinTrackSize.y - b[1] - b[3]).max(0))
    }
}

/// Each program does it in its own time, so none that hangs can hold us up.
const QUIET: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0 | SWP_ASYNCWINDOWPOS.0);

fn put(all: &[(HWND, Rect)]) {
    // SAFETY: windows that are gone make the calls fail, and nothing else.
    unsafe {
        let together = || -> Result<()> {
            let mut d = BeginDeferWindowPos(all.len() as i32)?;
            for (h, r) in all {
                d = DeferWindowPos(d, *h, None, r.x, r.y, r.w, r.h, QUIET)?;
            }
            EndDeferWindowPos(d)
        };
        // One window that cannot be moved spoils it for all of them.
        if all.len() < 2 || together().is_err() {
            for (h, r) in all {
                let _ = SetWindowPos(*h, None, r.x, r.y, r.w, r.h, QUIET);
            }
        }
    }
}
fn back(h: HWND, b: Before) {
    // SAFETY: the placement knows its size.
    unsafe {
        let small = IsIconic(h).as_bool();
        if IsWindowVisible(h).as_bool() && (small || b.large || IsZoomed(h).as_bool()) {
            let large = b.large || IsZoomed(h).as_bool();
            let more = if small && large { WPF_RESTORETOMAXIMIZED.0 } else { 0 };
            let p = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                flags: WINDOWPLACEMENT_FLAGS(WPF_ASYNCWINDOWPLACEMENT.0 | more),
                // One that is large already must not come to the front.
                showCmd: if small {
                    SW_SHOWMINNOACTIVE
                } else if IsZoomed(h).as_bool() {
                    SW_SHOWNA
                } else {
                    SW_SHOWMAXIMIZED
                }
                .0 as u32,
                rcNormalPosition: to(shift(b.outer, -1)),
                ..Default::default()
            };
            let _ = SetWindowPlacement(h, &p);
        } else {
            let _ = SetWindowPos(h, None, b.outer.x, b.outer.y, b.outer.w, b.outer.h, QUIET);
        }
    }
}

impl World for Real {
    fn corners(&mut self, corners: u8) {
        self.corners = corners;
    }
    fn view(&mut self, floats: &[String], known: &HashSet<Id>) -> View {
        let screens = screens();
        let mut all: Vec<HWND> = vec![];
        let mut pointer = POINT::default();
        // SAFETY: the vector and the point live through the calls.
        let front = unsafe {
            let _ = EnumWindows(Some(each_window), LPARAM(&raw mut all as isize));
            let _ = GetCursorPos(&mut pointer);
            GetForegroundWindow()
        };
        let seen: Vec<Seen> = all.into_iter().filter_map(|h| self.seen(h, &screens, floats, known.contains(&(h.0 as Id)), h == front)).collect();
        // Until its app is in it, a frame of the Store has only the name of the frame, and that says nothing.
        let name = |k: &Known| if k.sure { k.program.clone() } else { String::new() };
        let programs = seen.iter().filter_map(|s| self.known.get(&s.id).map(|k| (s.id, Program { name: name(k), shy: k.sure && k.shy }))).collect();
        // SAFETY: no pointers.
        self.known.retain(|id, _| unsafe { IsWindow(Some(hwnd(*id))) }.as_bool());
        View {
            screens: screens.into_iter().map(|s| s.1).collect(),
            seen,
            programs,
            active: (!front.is_invalid()).then_some(front.0 as Id),
            pointer: (pointer.x, pointer.y),
            shift: crate::keys::shift(),
        }
    }
    fn screens(&self) -> Vec<Screen> {
        screens().into_iter().map(|s| s.1).collect()
    }
    fn run(&mut self, steps: &[Step]) {
        let mut places = vec![];
        // SAFETY: no pointers but to a number that lives through its call.
        unsafe {
            let front = GetForegroundWindow();
            for s in steps {
                match *s {
                    Step::Place(id, r) => {
                        let h = hwnd(id);
                        if let Some(k) = self.known.get_mut(&id) {
                            k.sent = Some(r);
                        }
                        let b = borders(h);
                        // Maximised or snapped windows have square corners and no size of their own.
                        if IsZoomed(h).as_bool() || IsWindowArranged(h).as_bool() {
                            let _ = ShowWindowAsync(h, SW_SHOWNOACTIVATE);
                        }
                        places.push((h, rect(r.x - b[0], r.y - b[1], r.w + b[0] + b[2], r.h + b[1] + b[3])));
                    }
                    Step::Back(id, b) => back(hwnd(id), b),
                    Step::Round(id, true) => mantel_kit::corners::give(hwnd(id), self.corners),
                    // As its program or Windows wants it.
                    Step::Round(id, false) => {
                        let how = DWMWCP_DEFAULT;
                        let _ = DwmSetWindowAttribute(hwnd(id), DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const how).cast(), size_of_val(&how) as u32);
                    }
                    Step::Focus(id) => {
                        let _ = SetForegroundWindow(hwnd(id));
                    }
                    // As with the keys of Windows: only one that has the button for it.
                    Step::Large(id) | Step::Small(id) => {
                        let (button, how) = if matches!(s, Step::Large(_)) { (WS_MAXIMIZEBOX, SW_MAXIMIZE) } else { (WS_MINIMIZEBOX, SW_MINIMIZE) };
                        if GetWindowLongPtrW(hwnd(id), GWL_STYLE) as u32 & button.0 != 0 {
                            let _ = ShowWindowAsync(hwnd(id), how);
                        }
                    }
                }
            }
            put(&places);
            // Making one large again can make it the active one.
            if steps.iter().any(|s| matches!(s, Step::Back(_, b) if b.large)) && !front.is_invalid() {
                let _ = SetForegroundWindow(front);
            }
        }
    }
    fn place(&self, id: Id) -> Option<Rect> {
        shown(hwnd(id))
    }
    fn hand(&self, id: Id) -> Option<Hand> {
        let mut p = POINT::default();
        // SAFETY: the point lives through the call.
        let large = unsafe {
            GetCursorPos(&mut p).ok()?;
            IsZoomed(hwnd(id)).as_bool()
        };
        Some(Hand { place: shown(hwnd(id))?, large, pointer: (p.x, p.y), shift: crate::keys::shift() })
    }
    fn hangs(&self, id: Id) -> bool {
        // SAFETY: no pointers.
        unsafe { IsHungAppWindow(hwnd(id)) }.as_bool()
    }
    fn in_hand(&self, id: Id) -> bool {
        let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: the structure knows its size.
        unsafe { GetGUIThreadInfo(self.thread(id), &mut i) }.is_ok_and(|()| i.flags.contains(GUI_INMOVESIZE))
    }
    fn thread(&self, id: Id) -> u32 {
        // SAFETY: no pointers.
        unsafe { GetWindowThreadProcessId(hwnd(id), None) }
    }
    fn program(&mut self, id: Id) -> String {
        let Some(k) = self.known.get_mut(&id) else { return String::new() };
        // It stands in the file of the program, and is wanted after every look.
        let (path, name) = (&k.path, &k.program);
        let ask = || {
            described(path).unwrap_or_else(|| {
                let mut c = name.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            })
        };
        k.called.get_or_insert_with(ask).clone()
    }
    fn stem(&self, id: Id) -> String {
        self.known.get(&id).map(|k| k.program.clone()).unwrap_or_default()
    }
    fn title(&self, id: Id) -> String {
        let mut b = [0u16; 256];
        // SAFETY: the buffer knows its size. For another program Windows answers by itself, so one that hangs is not waited for.
        let n = unsafe { GetWindowTextW(hwnd(id), &mut b) }.max(0) as usize;
        text(&b[..n]).trim().to_string()
    }
    fn real(&self) -> bool {
        true
    }
}
