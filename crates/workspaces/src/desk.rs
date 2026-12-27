//! All that touches the computer: screens, windows of other programs, and starting them. Everybody else asks a [`World`], so that
//! tests can have one of their own.
use crate::geom::{area, screen_of, Area, Screen};
use crate::keep;
use crate::lock;
use crate::matching::{Seen, Target};
use crate::opening::Why;
use crate::set::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub trait World: Send + Sync + 'static {
    fn screens(&self) -> Vec<Screen>;
    /// The windows that a person would call open, the front one first.
    fn windows(&self) -> Vec<Seen>;
    /// How each of them could be had again. None: it cannot be known.
    fn starts(&self, all: &[Seen]) -> Vec<Option<What>>;
    /// Does not wait until it is done. An error means that Windows does not allow it.
    #[allow(clippy::result_unit_err)]
    fn put(&self, window: isize, to: &Target) -> std::result::Result<(), ()>;
    fn start(&self, what: &What) -> std::result::Result<(), Why>;
    /// Brings them up without the focus, the first one on top.
    fn raise(&self, windows: &[isize]);
    /// The editor and the terminal for a project folder.
    fn project(&self, folder: &str, editor: &str) -> Vec<(String, What)>;
}

/// For the checks: a computer on which nothing is open and nothing starts.
pub struct Nothing;
impl World for Nothing {
    fn screens(&self) -> Vec<Screen> {
        vec![Screen { key: 1, area: area(0, 0, 1920, 1080), work: area(0, 0, 1920, 1040), scale: 100, main: true }]
    }
    fn windows(&self) -> Vec<Seen> {
        vec![]
    }
    fn starts(&self, all: &[Seen]) -> Vec<Option<What>> {
        vec![None; all.len()]
    }
    fn put(&self, _: isize, _: &Target) -> std::result::Result<(), ()> {
        Err(())
    }
    fn start(&self, _: &What) -> std::result::Result<(), Why> {
        Err(Why::Failed)
    }
    fn raise(&self, _: &[isize]) {}
    fn project(&self, _: &str, _: &str) -> Vec<(String, What)> {
        vec![]
    }
}

#[derive(Clone)]
struct Owner {
    program: Program,
    name: String,
    lofty: bool,
    relaunch: Option<String>,
    pid: u32,
}

#[derive(Default)]
pub struct Real {
    /// What stays the same about a window. A handle may be given again, so the program belongs to it.
    owners: Mutex<HashMap<(isize, u32), Option<Owner>>>,
    /// What windows of File Explorer show. The title changes with it.
    folders: Mutex<HashMap<(isize, String), (String, Instant)>>,
    names: Mutex<HashMap<String, String>>,
}

/// Another folder may have the same name, so a title is not believed for longer.
const FRESH: Duration = Duration::from_secs(2);

/// Any thread may ask.
fn com() {
    thread_local!(static READY: Cell<bool> = const { Cell::new(false) });
    if !READY.replace(true) {
        // SAFETY: a thread that has been set up already stays as it is.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }
}
fn from(r: RECT) -> Area {
    area(r.left, r.top, r.right - r.left, r.bottom - r.top)
}
fn text(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}
fn hwnd(w: isize) -> HWND {
    HWND(w as _)
}
fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> BOOL {
        // SAFETY: the list lives through the enumeration below.
        unsafe { (*(to.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    let mut all: Vec<HMONITOR> = vec![];
    // SAFETY: every structure knows its size and lives through its call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize));
        let one = |m: &HMONITOR| {
            let mut i = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() }, ..Default::default() };
            GetMonitorInfoW(*m, &mut i.monitorInfo).as_bool().then_some(())?;
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let named = EnumDisplayDevicesW(PCWSTR(i.szDevice.as_ptr()), 0, &mut d, EDD_GET_DEVICE_INTERFACE_NAME).as_bool();
            let name = if named && d.DeviceID[0] != 0 { text(&d.DeviceID) } else { text(&i.szDevice) };
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(*m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            // FNV-1a: the same after every start.
            let key = name.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
            Some(Screen { key, area: from(i.monitorInfo.rcMonitor), work: from(i.monitorInfo.rcWork), scale: x * 100 / 96, main: i.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0 })
        };
        let mut all: Vec<Screen> = all.iter().filter_map(one).collect();
        all.sort_by_key(|s| (s.area.x, s.area.y));
        all
    }
}

/// `rcNormalPosition` counts from the work area of its screen and not from the screen, except for tool windows. Those we never touch.
fn shift(a: Area, screens: &[Screen], back: bool) -> Area {
    let Some(s) = screens.get(screen_of(&a, screens)) else { return a };
    let k = if back { -1 } else { 1 };
    area(a.x + k * (s.work.x - s.area.x), a.y + k * (s.work.y - s.area.y), a.w, a.h)
}

/// `rcNormalPosition` has the frame around it that nobody sees. While a window is minimised or maximised it cannot be measured, so it is
/// taken to be as wide as Windows makes it. The other way round it is put back on.
fn rim(style: u32, a: Area, screens: &[Screen], back: bool) -> Area {
    let Some(s) = screens.get(screen_of(&a, screens)).filter(|_| style & WS_THICKFRAME.0 != 0) else { return a };
    let dpi = (s.scale * 96 + 50) / 100;
    // SAFETY: only numbers. One pixel of the frame is its edge, and that can be seen.
    let n = unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) - 1 }.max(0);
    let n = if back { n } else { -n };
    area(a.x - n, a.y, a.w + 2 * n, a.h + n)
}

/// The window with and without the frame that nobody sees.
fn frames(w: HWND) -> Option<(Area, Area)> {
    let (mut all, mut seen) = (RECT::default(), RECT::default());
    // SAFETY: both live through the calls, and the size is right.
    unsafe {
        GetWindowRect(w, &mut all).ok()?;
        let r = DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut seen).cast(), size_of::<RECT>() as u32);
        if r.is_err() || seen.right <= seen.left {
            seen = all;
        }
    }
    Some((from(all), from(seen)))
}

/// Closes what was opened.
struct Held(HANDLE);
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: opened by us, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
/// Of a process. None if Windows does not say, which is so for one of an administrator.
fn elevated(p: HANDLE) -> Option<bool> {
    // SAFETY: the structure is as large as said.
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(p, TOKEN_QUERY, &mut t).ok()?;
        let t = Held(t);
        let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
        GetTokenInformation(t.0, TokenElevation, Some((&raw mut e).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut n).ok()?;
        Some(e.TokenIsElevated != 0)
    }
}

/// "Boat" for `boat.exe`, as its maker calls it.
fn described(path: &str) -> Option<String> {
    let file = HSTRING::from(path);
    // SAFETY: what is read stays within the block, which lives to the end.
    unsafe {
        let n = GetFileVersionInfoSizeW(&file, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&file, None, n, b.as_mut_ptr().cast()).ok()?;
        let ask = |key: &str| {
            let (mut p, mut n) = (std::ptr::null_mut(), 0);
            (VerQueryValueW(b.as_ptr().cast(), &HSTRING::from(key), &mut p, &mut n).as_bool() && n > 0 && !p.is_null()).then_some((p as *const u16, n as usize))
        };
        let (p, n) = ask(r"\VarFileInfo\Translation")?;
        (n >= 4).then_some(())?;
        let (p, n) = ask(&format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", *p, *p.add(1)))?;
        let s = text(std::slice::from_raw_parts(p, n)).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}
/// The name of an app from the Store.
fn app_name(app: &str) -> Option<String> {
    com();
    // SAFETY: the text is freed once.
    unsafe {
        let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(format!(r"shell:AppsFolder\{app}")), None).ok()?;
        let p = i.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
/// `boat.exe` is called Boat.
fn plain_name(path: &str) -> String {
    let name = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut c = name.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
pub fn name_of(path: &str) -> String {
    described(path).unwrap_or_else(|| plain_name(path))
}

/// Belongs to Windows or to Mantel.
fn ours(path: &str) -> bool {
    let s = stem(path);
    s == "mantel" || s.starts_with("mantel-") || matches!(s.as_str(), "smooth" | "textinputhost" | "shellexperiencehost" | "startmenuexperiencehost" | "searchhost" | "lockapp")
}

impl Real {
    fn owner(&self, w: HWND, pid: u32) -> Option<Owner> {
        let key = (w.0 as isize, pid);
        if let Some(o) = lock(&self.owners).get(&key) {
            return o.clone();
        }
        let o = self.find_owner(w, pid);
        // A window that has just come up may not say yet what it belongs to. Then it is asked again.
        if o.is_some() {
            lock(&self.owners).insert(key, o.clone());
        }
        o
    }
    fn find_owner(&self, w: HWND, pid: u32) -> Option<Owner> {
        com();
        let mut b = [0u16; 1024];
        // SAFETY: each buffer is as long as said.
        unsafe {
            let p = Held(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
            let mut n = b.len() as u32;
            QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()?;
            let path = String::from_utf16_lossy(&b[..n as usize]);
            let mut n = b.len() as u32;
            let app = (GetApplicationUserModelId(p.0, &mut n, Some(PWSTR(b.as_mut_ptr()))) == ERROR_SUCCESS).then(|| text(&b[..n as usize]));
            let store: Option<IPropertyStore> = SHGetPropertyStoreForWindow(w).ok();
            let says = |key: &PROPERTYKEY| {
                let v = store.as_ref()?.GetValue(key).ok()?;
                let s = v.to_string();
                (!v.is_empty() && !s.is_empty()).then_some(s)
            };
            let group = says(&PKEY_AppUserModel_ID);
            // The frame around an app from the Store is a program of Windows.
            let framed = stem(&path) == "applicationframehost";
            let app = if framed { Some(group.clone()?) } else { app };
            let name = {
                let key = app.clone().unwrap_or_else(|| path.clone());
                let known = lock(&self.names).get(&key).cloned();
                known.unwrap_or_else(|| {
                    let n = app.as_deref().and_then(app_name).unwrap_or_else(|| name_of(&path));
                    lock(&self.names).insert(key, n.clone());
                    n
                })
            };
            let lofty = !elevated(GetCurrentProcess()).unwrap_or(false) && elevated(p.0).unwrap_or(true);
            Some(Owner { program: Program { path, app, group }, name, lofty, relaunch: says(&PKEY_AppUserModel_RelaunchCommand), pid })
        }
    }
    fn folder(&self, w: HWND, title: &str) -> Option<String> {
        let key = (w.0 as isize, title.to_string());
        if let Some((f, _)) = lock(&self.folders).get(&key).filter(|f| f.1.elapsed() < FRESH) {
            return Some(f.clone());
        }
        let f = folder_of(w).ok()?;
        lock(&self.folders).insert(key, (f.clone(), Instant::now()));
        Some(f)
    }

    fn look(&self, w: HWND, screens: &[Screen], desks: &mut Option<Option<IVirtualDesktopManager>>) -> Option<Seen> {
        // SAFETY: only questions about a window. If it is gone they fail.
        unsafe {
            if !IsWindowVisible(w).as_bool() {
                return None;
            }
            let (style, ex) = (GetWindowLongPtrW(w, GWL_STYLE) as u32, GetWindowLongPtrW(w, GWL_EXSTYLE) as u32);
            let own = GetWindow(w, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            let listed = ex & WS_EX_APPWINDOW.0 != 0;
            if ex & WS_EX_TOOLWINDOW.0 != 0 || (!listed && (own || ex & WS_EX_NOACTIVATE.0 != 0)) {
                return None;
            }
            let mut b = [0u16; 512];
            let n = GetWindowTextW(w, &mut b) as usize;
            let title = String::from_utf16_lossy(&b[..n]);
            let n = GetClassNameW(w, &mut b) as usize;
            let class = String::from_utf16_lossy(&b[..n]);
            if title.is_empty() || keep::private(&title) || matches!(class.as_str(), "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow") {
                return None;
            }
            let mut cloak = 0u32;
            let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, (&raw mut cloak).cast(), 4);
            let hidden = IsIconic(w).as_bool();
            let mut away = false;
            if cloak != 0 {
                // Either it lies on another virtual desktop, or it is an app that is asleep and shows nothing.
                com();
                let m = desks.get_or_insert_with(|| CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL).ok());
                away = m.as_ref().is_some_and(|m| m.IsWindowOnCurrentVirtualDesktop(w).is_ok_and(|b| !b.as_bool()));
                if !away {
                    return None;
                }
            }
            let mut pid = 0;
            let thread = GetWindowThreadProcessId(w, Some(&mut pid));
            if pid == GetCurrentProcessId() {
                return None;
            }
            let owner = self.owner(w, pid).filter(|o| !ours(&o.program.path))?;

            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(w, &mut p).ok()?;
            let (_, frame) = frames(w)?;
            let on = screens.get(screen_of(&frame, screens))?;
            let normal = rim(style, shift(from(p.rcNormalPosition), screens, false), screens, false);
            let state = if hidden && p.flags.contains(WPF_RESTORETOMAXIMIZED) || !hidden && IsZoomed(w).as_bool() {
                State::Max
            } else if !hidden && style & WS_CAPTION.0 != WS_CAPTION.0 && on.area.within(&frame) {
                State::Full
            } else {
                State::Normal
            };
            let area = match state {
                _ if hidden => normal,
                State::Normal | State::Full => frame,
                // Where it goes from there lies on the same screen, or its place would name the wrong one.
                State::Max if normal.shared(&on.area) * 2 > normal.w as i64 * normal.h as i64 => normal,
                State::Max => crate::geom::area(on.work.x + on.work.w / 8, on.work.y + on.work.h / 8, on.work.w * 3 / 4, on.work.h * 3 / 4),
            };
            if area.w <= 0 || area.h <= 0 {
                return None;
            }
            let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            let held = GetGUIThreadInfo(thread, &mut g).is_ok() && g.flags.contains(GUI_INMOVESIZE);
            let folder = if class == "CabinetWClass" { self.folder(w, &title) } else { None };
            Some(Seen {
                window: w.0 as isize,
                program: owner.program,
                name: owner.name,
                class,
                title,
                folder,
                area,
                state,
                hidden,
                bare: style & (WS_CAPTION | WS_THICKFRAME).0 == 0,
                lofty: owner.lofty,
                away,
                held,
            })
        }
    }
}

/// What a window of File Explorer shows, in the tab that is in front.
fn folder_of(w: HWND) -> Result<String> {
    com();
    // SAFETY: calls into File Explorer, with everything counted by the crate.
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let front = FindWindowExW(Some(w), None, w!("ShellTabWindowClass"), None).unwrap_or_default();
        let mut found = None;
        for i in 0..all.Count()? {
            let one = || -> Result<Option<(bool, String)>> {
                let b: IWebBrowserApp = all.Item(&VARIANT::from(i))?.cast()?;
                if b.HWND()?.0 != w.0 as isize {
                    return Ok(None);
                }
                let tab = b.cast::<IServiceProvider>().and_then(|p| p.QueryService::<IShellBrowser>(&SID_STopLevelBrowser)).and_then(|s| s.GetWindow());
                let view: IShellFolderViewDual = b.Document()?.cast()?;
                let path = view.Folder()?.cast::<Folder2>()?.Self_()?.Path()?.to_string();
                Ok(Some((tab.is_ok_and(|t| t == front), path)))
            };
            if let Ok(Some((in_front, path))) = one() {
                if in_front || found.is_none() {
                    found = Some(path);
                }
                if in_front {
                    break;
                }
            }
        }
        found.filter(|f| !f.is_empty()).ok_or_else(Error::empty)
    }
}

/// The words of a command line, as programs see them.
pub fn split(line: &str) -> Vec<String> {
    if line.trim().is_empty() {
        return vec![];
    }
    // SAFETY: the list has as many texts as it says and is freed once.
    unsafe {
        let mut n = 0;
        let p = CommandLineToArgvW(&HSTRING::from(line), &mut n);
        if p.is_null() {
            return vec![];
        }
        let out = std::slice::from_raw_parts(p, n as usize).iter().filter_map(|w| w.to_string().ok()).collect();
        LocalFree(Some(HLOCAL(p.cast())));
        out
    }
}
/// How these programs were started. It is looked through by [`keep::args`] at once, and nothing else of it stays.
fn command_lines(pids: &[u32]) -> Result<HashMap<u32, Vec<String>>> {
    com();
    let mut out = HashMap::new();
    if pids.is_empty() {
        return Ok(out);
    }
    // SAFETY: every text and object lives through its call.
    unsafe {
        let l: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let none = BSTR::new();
        let s = l.ConnectServer(&BSTR::from(r"ROOT\CIMV2"), &none, &none, &none, 0, &none, None)?;
        // 10 and 0: the sign-in of Windows, and no rights beyond that.
        CoSetProxyBlanket(&s, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        let which: Vec<String> = pids.iter().map(|p| format!("ProcessId={p}")).collect();
        let ask = format!("SELECT ProcessId, CommandLine FROM Win32_Process WHERE {}", which.join(" OR "));
        let e = s.ExecQuery(&BSTR::from("WQL"), &BSTR::from(ask), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
        CoSetProxyBlanket(&e, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        loop {
            let (mut one, mut n) = ([None], 0);
            e.Next(5000, &mut one, &mut n).ok()?;
            let Some(o) = one[0].take().filter(|_| n == 1) else { break };
            let (mut pid, mut line) = (VARIANT::default(), VARIANT::default());
            o.Get(w!("ProcessId"), 0, &mut pid, None, None)?;
            o.Get(w!("CommandLine"), 0, &mut line, None, None)?;
            if let (Ok(pid), Ok(line)) = (i32::try_from(&pid), BSTR::try_from(&line)) {
                out.insert(pid as u32, split(&line.to_string()));
            }
        }
    }
    Ok(out)
}

/// The way Windows takes a command line apart again.
pub fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.into();
    }
    let (mut out, mut slashes) = (String::from("\""), 0);
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out + "\""
}

/// Outside of the job of Core, or it would end when the module is switched off.
fn run(program: &Path, words: &str, folder: Option<&Path>, console: bool) -> std::result::Result<(), Why> {
    let mut line: Vec<u16> = format!("\"{}\" {words}", program.display()).trim_end().encode_utf16().chain([0]).collect();
    let folder = folder.filter(|f| f.is_dir()).or(program.parent()).map(|f| HSTRING::from(f.as_os_str()));
    let folder = folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
    let program = HSTRING::from(program.as_os_str());
    let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let flags = if console { CREATE_NEW_CONSOLE } else { PROCESS_CREATION_FLAGS(0) };
    // SAFETY: every text ends with a zero and lives through the call; the handles are closed once.
    unsafe {
        let mut p = PROCESS_INFORMATION::default();
        let mut go = |more| CreateProcessW(&program, Some(PWSTR(line.as_mut_ptr())), None, None, false, flags | more, None, folder, &start, &mut p);
        let mut r = go(CREATE_BREAKAWAY_FROM_JOB);
        if r.as_ref().is_err_and(|e| e.code() == ERROR_ACCESS_DENIED.to_hresult()) {
            // Some other job around us that keeps what is in it.
            r = go(PROCESS_CREATION_FLAGS(0));
        }
        match r {
            Ok(()) => {
                drop((Held(p.hProcess), Held(p.hThread)));
                Ok(())
            }
            Err(e) if e.code() == ERROR_ELEVATION_REQUIRED.to_hresult() => Err(Why::Lofty),
            Err(_) => Err(Why::Failed),
        }
    }
}
fn windows_folder() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from)
}

/// The program, or if an update has moved it, where it is now.
pub fn still(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    if !is_path(path) {
        return None;
    }
    if p.is_file() {
        return Some(p.into());
    }
    let parts: Vec<_> = p.components().collect();
    for (i, c) in parts.iter().enumerate() {
        let name = steady(&c.as_os_str().to_string_lossy());
        if !name.contains('#') {
            continue;
        }
        let (parent, rest): (PathBuf, PathBuf) = (parts[..i].iter().collect(), parts[i + 1..].iter().collect());
        let like = std::fs::read_dir(parent).ok()?.flatten().filter(|e| steady(&e.file_name().to_string_lossy()) == name);
        let found = like.map(|e| e.path().join(&rest)).filter(|p| p.is_file());
        return found.max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
    }
    None
}
fn alias() -> Option<String> {
    let p = Path::new(&std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps\wt.exe");
    // It is not a file like others, and only a look at the link itself finds it.
    p.symlink_metadata().is_ok().then(|| p.to_string_lossy().into_owned())
}

impl World for Real {
    fn screens(&self) -> Vec<Screen> {
        screens()
    }
    fn windows(&self) -> Vec<Seen> {
        unsafe extern "system" fn each(w: HWND, to: LPARAM) -> BOOL {
            // SAFETY: the list lives through the enumeration below.
            unsafe { (*(to.0 as *mut Vec<HWND>)).push(w) };
            true.into()
        }
        let mut all: Vec<HWND> = vec![];
        // SAFETY: see above.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
        let (screens, mut desks) = (screens(), None);
        let out = all.iter().filter_map(|w| self.look(*w, &screens, &mut desks)).collect();
        let there = |w: isize| all.iter().any(|h| h.0 as isize == w);
        lock(&self.owners).retain(|k, _| there(k.0));
        lock(&self.folders).retain(|k, _| there(k.0));
        out
    }
    fn starts(&self, all: &[Seen]) -> Vec<Option<What>> {
        let owners: Vec<Option<Owner>> = all.iter().map(|s| lock(&self.owners).iter().find(|(k, _)| k.0 == s.window).and_then(|(_, o)| o.clone())).collect();
        let relaunch = |o: &Owner| o.relaunch.as_deref().map(split).filter(|w| w.first().is_some_and(|p| is_path(p) && exists(p)));
        let ask =
            |s: &Seen, o: &Owner| s.folder.is_none() && !s.lofty && o.program.app.is_none() && matches!(kind(&o.program.path), Kind::Plain | Kind::Browser | Kind::Restores) && relaunch(o).is_none();
        let mut pids: Vec<u32> = all.iter().zip(&owners).filter_map(|(s, o)| o.as_ref().filter(|o| ask(s, o)).map(|o| o.pid)).collect();
        pids.sort_unstable();
        pids.dedup();
        // Without them a program is started without a word, which is what most of them were.
        let lines: HashMap<u32, Vec<String>> = command_lines(&pids).unwrap_or_default().into_iter().map(|(p, w)| (p, keep::args(&w, &exists))).collect();
        let one = |s: &Seen, o: &Owner| {
            if let Some(path) = &s.folder {
                return Some(What::Folder { path: path.clone() });
            }
            let path = &o.program.path;
            if s.class == "CabinetWClass" {
                return None;
            }
            if kind(path) == Kind::Terminal {
                let known = keep::terminal(path, keep::folder_in(&s.title, &exists), alias().as_deref(), &exists);
                return known.or_else(|| o.program.app.clone().map(|app| What::Store { app }));
            }
            if let Some(app) = &o.program.app {
                return Some(What::Store { app: app.clone() });
            }
            if let Some(w) = relaunch(o) {
                return Some(What::Program { path: w[0].clone(), args: keep::args(&w, &exists), folder: None });
            }
            let args = lines.get(&o.pid).cloned().unwrap_or_default();
            let with = What::Program { path: path.clone(), args, folder: None };
            // One program with several windows was started with the document of only one of them.
            let about = Item { name: String::new(), what: with.clone(), program: Program::default(), class: String::new(), title: String::new(), place: None, hand: false, lofty: false, tile: None };
            match about.wants() {
                Some(w) if !says(&s.title.to_lowercase(), &w) => Some(What::Program { path: path.clone(), args: vec![], folder: None }),
                _ => Some(with),
            }
        };
        all.iter().zip(&owners).map(|(s, o)| o.as_ref().and_then(|o| one(s, o))).collect()
    }

    fn put(&self, window: isize, to: &Target) -> std::result::Result<(), ()> {
        let (w, screens) = (hwnd(window), screens());
        let denied = |r: Result<()>| match r {
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Err(()),
            // It may just have gone, which the next look shows.
            _ => Ok(()),
        };
        // SAFETY: nothing waits for the other program, which may hang. Every structure lives through its call.
        unsafe {
            let (hidden, large) = (IsIconic(w).as_bool(), IsZoomed(w).as_bool());
            let Some((all, seen)) = frames(w) else { return Ok(()) };
            let place = |show: SHOW_WINDOW_CMD, a: Area| {
                let a = shift(rim(GetWindowLongPtrW(w, GWL_STYLE) as u32, a, &screens, true), &screens, true);
                let flags = if show == SW_SHOWMINNOACTIVE && to.state == State::Max { WPF_ASYNCWINDOWPLACEMENT | WPF_RESTORETOMAXIMIZED } else { WPF_ASYNCWINDOWPLACEMENT };
                let p = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    flags,
                    showCmd: show.0 as u32,
                    rcNormalPosition: RECT { left: a.x, top: a.y, right: a.right(), bottom: a.bottom() },
                    ..Default::default()
                };
                denied(SetWindowPlacement(w, &p))
            };
            if to.hidden {
                return place(SW_SHOWMINNOACTIVE, to.area);
            }
            match to.state {
                State::Max => {
                    if large && !hidden {
                        // It would only get larger on the screen where it is.
                        place(SW_SHOWNOACTIVATE, to.area)?;
                    }
                    place(SW_SHOWMAXIMIZED, to.area)
                }
                State::Normal if hidden || large => place(SW_SHOWNOACTIVATE, to.area),
                State::Normal | State::Full => {
                    let style = GetWindowLongPtrW(w, GWL_STYLE) as u32;
                    let mut a = to.area;
                    let mut flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
                    if to.state == State::Full && style & WS_CAPTION.0 == WS_CAPTION.0 {
                        // Full screen is something that the program does itself. It only gets onto the right screen.
                        let (w, h) = (seen.w.min(a.w), seen.h.min(a.h));
                        a = area(a.x + (a.w - w) / 2, a.y + (a.h - h) / 2, w, h);
                    } else if to.state == State::Normal && style & WS_THICKFRAME.0 == 0 {
                        flags |= SWP_NOSIZE;
                    }
                    let (l, t) = (seen.x - all.x, seen.y - all.y);
                    denied(SetWindowPos(w, None, a.x - l, a.y - t, a.w + all.w - seen.w, a.h + all.h - seen.h, flags))
                }
            }
        }
    }
    fn start(&self, what: &What) -> std::result::Result<(), Why> {
        let explorer = || windows_folder().join("explorer.exe");
        match what {
            What::Program { path, args, folder } => {
                let file = still(path).or_else(|| (stem(path) == "wt").then(alias).flatten().map(PathBuf::from)).ok_or(Why::Failed)?;
                let words: Vec<String> = args.iter().map(|a| quote(a)).collect();
                run(&file, &words.join(" "), folder.as_deref().map(Path::new), matches!(stem(path).as_str(), "cmd" | "powershell" | "pwsh"))
            }
            What::Store { app } => {
                com();
                // SAFETY: the texts live through the call.
                unsafe {
                    let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL).map_err(|_| Why::Failed)?;
                    m.ActivateApplication(&HSTRING::from(app), PCWSTR::null(), AO_NOERRORUI).map(drop).map_err(|_| Why::Failed)
                }
            }
            // "This PC" and its like have a number in place of a path.
            What::Folder { path } if path.starts_with("::{") && !path.contains('"') => run(&explorer(), &format!("shell:{path}"), None, false),
            What::Folder { path } | What::File { path } => {
                let there = if matches!(what, What::Folder { .. }) { Path::new(path).is_dir() } else { is_path(path) && Path::new(path).is_file() };
                if !there || path.contains('"') {
                    return Err(Why::Failed);
                }
                // A slash before the quote would be taken for a part of the path.
                run(&explorer(), &format!("\"{}\"", if path.len() > 3 { path.trim_end_matches('\\') } else { path }), None, false)
            }
            What::Web { address } => {
                let a = crate::set::address(address).ok_or(Why::Failed)?;
                run(&windows_folder().join(r"System32\rundll32.exe"), &format!("url.dll,FileProtocolHandler {a}"), None, false)
            }
        }
    }
    fn raise(&self, windows: &[isize]) {
        // Each one under the one before, so that at no time another one lies between them.
        let mut above = HWND_TOP;
        for w in windows {
            // SAFETY: no pointers.
            unsafe {
                // One that always is on top is there already. Whatever is put right under it would stay on top too, even over the bar.
                if GetWindowLongPtrW(hwnd(*w), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
                    continue;
                }
                let _ = SetWindowPos(hwnd(*w), Some(above), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
            above = hwnd(*w);
        }
    }
    fn project(&self, folder: &str, editor: &str) -> Vec<(String, What)> {
        let at = |var: &str, rest: &str| std::env::var_os(var).map(|v| Path::new(&v).join(rest));
        let known = ["LOCALAPPDATA", "ProgramFiles"].into_iter().flat_map(|v| {
            [r"Programs\Microsoft VS Code\Code.exe", r"Microsoft VS Code\Code.exe", r"Programs\cursor\Cursor.exe", r"Programs\VSCodium\VSCodium.exe", r"VSCodium\VSCodium.exe", r"Programs\Zed\Zed.exe"]
                .map(|p| at(v, p))
        });
        let editor = if editor.trim().is_empty() { known.flatten().find(|p| p.is_file()) } else { Some(PathBuf::from(editor.trim())).filter(|p| p.is_file()) };
        let mut out = vec![];
        if let Some(e) = editor {
            let path = e.to_string_lossy().into_owned();
            out.push((name_of(&path), What::Program { path, args: vec![folder.into()], folder: None }));
        }
        let terminal = alias().and_then(|a| keep::terminal(&a, Some(folder.into()), Some(&a), &exists));
        let cmd = || What::Program { path: windows_folder().join(r"System32\cmd.exe").to_string_lossy().into_owned(), args: vec![], folder: Some(folder.into()) };
        out.push(("Terminal".into(), terminal.unwrap_or_else(cmd)));
        out
    }
}

/// A file that only this user of this computer can read.
pub fn seal(b: &[u8]) -> Result<Vec<u8>> {
    crypt(b, true)
}
pub fn unseal(b: &[u8]) -> Result<Vec<u8>> {
    crypt(b, false)
}
fn crypt(b: &[u8], seal: bool) -> Result<Vec<u8>> {
    use windows::Win32::Security::Cryptography::*;
    let from = CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 };
    let mut to = CRYPT_INTEGER_BLOB::default();
    // SAFETY: what comes back is as long as it says and is freed once.
    unsafe {
        if seal {
            CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to)?;
        } else {
            CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to)?;
        }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData.cast())));
        Ok(out)
    }
}

/// When this person signed in. Every sign-in has another one, so it also tells whether the computer has been started anew.
pub fn signed_in() -> Option<i64> {
    use windows::Win32::System::RemoteDesktop::*;
    // SAFETY: the structure is only read if all of it came, and is freed once.
    unsafe {
        let (mut p, mut n) = (PWSTR::null(), 0);
        WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfo, &mut p, &mut n).ok()?;
        let t = (n as usize >= size_of::<WTSINFOW>()).then(|| (p.0 as *const WTSINFOW).read_unaligned().LogonTime);
        WTSFreeMemory(p.0.cast());
        t.filter(|t| *t != 0)
    }
}

/// Lasts until the person has picked, so call it on a thread of its own.
pub fn pick(owner: isize, folder: bool) -> Option<String> {
    // SAFETY: COM is started and ended on this thread, and the text is freed once.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let ask = || -> Result<String> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | if folder { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST })?;
            d.Show(Some(hwnd(owner)))?;
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string();
            CoTaskMemFree(Some(p.0 as _));
            Ok(s?)
        };
        let r = ask().ok();
        CoUninitialize();
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_arrive_as_they_were_sent() {
        let words = ["plain", "with space", r"C:\Work\", r"C:\My Work\", r#"a"b"#, r#"\\"x\"#, "", "tab\there"];
        let line = words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" ");
        assert_eq!(split(&format!("x.exe {line}"))[1..], words);
        assert!(split("  ").is_empty());
    }
    #[test]
    fn what_is_sealed_cannot_be_read_and_comes_back() {
        let s = seal(b"a title that is nobody's business").unwrap();
        assert!(!s.windows(5).any(|w| w == b"title") && unseal(&s).unwrap() == b"a title that is nobody's business");
        assert!(unseal(b"something else").is_err());
    }
    #[test]
    fn a_program_is_found_after_an_update() {
        let dir = std::env::temp_dir().join(format!("mantel-workspaces-still-{}", std::process::id()));
        for v in ["app-1.2.0", "app-1.10.0", "other"] {
            std::fs::create_dir_all(dir.join(v)).unwrap();
        }
        std::fs::write(dir.join("app-1.10.0").join("Boat.exe"), "x").unwrap();
        let old = dir.join("app-1.0.9").join("Boat.exe");
        assert_eq!(still(&old.to_string_lossy()), Some(dir.join("app-1.10.0").join("Boat.exe")));
        assert_eq!(still(&dir.join("app-1.0.9").join("Ship.exe").to_string_lossy()), None);
        assert_eq!(still("Boat.exe"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn how_a_program_was_started_is_asked_of_windows() {
        // Only this very program is asked about.
        let me = std::process::id();
        let all = command_lines(&[me]).unwrap();
        assert!(all[&me][0].to_lowercase().contains("mantel_workspaces"));
        assert!(signed_in().is_some());
    }
    #[test]
    fn nothing_is_started_that_is_not_there() {
        let r = Real::default();
        for w in [
            What::Program { path: r"C:\Nowhere\boat.exe".into(), args: vec![], folder: None },
            What::Program { path: "boat.exe".into(), args: vec![], folder: None },
            What::Folder { path: r"C:\Nowhere".into() },
            What::Folder { path: "::{a}\" b".into() },
            What::File { path: r"C:\Nowhere\a.txt".into() },
            What::Web { address: "file:///C:/Windows".into() },
        ] {
            assert_eq!(r.start(&w), Err(Why::Failed), "{w:?}");
        }
    }
}
