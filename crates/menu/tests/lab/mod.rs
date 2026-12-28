//! A desktop that nobody sees, with a window like that of Explorer on it: the same view of files, in a process of our own.
use mantel_menu::desk::{self, Around, Door, Settings, Setup};
use mantel_menu::explorer::{class_name, unwrap_view, Files};
use mantel_menu::hook::Hands;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::Marshal::CoMarshalInterface;
use windows::Win32::System::Com::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PART: &str = "MANTEL_MENU_PART";
const FOLDER: &str = "MANTEL_MENU_FOLDER";

/// True on the hidden desktop. Called from elsewhere, it runs the test there in a process of its own, and is false once that went well.
/// `apart` gives it a clipboard of its own, too, but nothing under a point can be found there.
pub fn hidden(test: &str, apart: bool) -> bool {
    if std::env::var(PART).is_ok_and(|p| p == test) {
        mantel_kit::window::prepare_process();
        // SAFETY: once, for the thread of the test.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        return true;
    }
    std::env::set_var(PART, test);
    // SAFETY: every structure lives through its call, and the handles until the process ends.
    unsafe {
        let name = format!("mantel-menu-{}-{test}", std::process::id());
        let mut station = "winsta0".to_string();
        let was = GetProcessWindowStation().unwrap();
        if apart {
            let own = CreateWindowStationW(None, 0, 0x37f | 0xf0000, None).unwrap();
            let mut b = [0u16; 128];
            GetUserObjectInformationW(HANDLE(own.0), UOI_NAME, Some(b.as_mut_ptr().cast()), 256, None).unwrap();
            station = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap()]);
            SetProcessWindowStation(own).unwrap();
        }
        let _desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
        let _ = SetProcessWindowStation(was);
        let job = CreateJobObjectW(None, None).unwrap();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).unwrap();
        let mut desk: Vec<u16> = format!("{station}\\{name}\0").encode_utf16().collect();
        let mut line: Vec<u16> = format!("\"{}\" --exact {test} --ignored --nocapture\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
        use windows::Win32::System::Console::*;
        let out = |h| {
            let h = GetStdHandle(h).unwrap();
            let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
            h
        };
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desk.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdOutput: out(STD_OUTPUT_HANDLE),
            hStdError: out(STD_ERROR_HANDLE),
            ..Default::default()
        };
        let mut p = PROCESS_INFORMATION::default();
        CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, CREATE_SUSPENDED | CREATE_NO_WINDOW, None, None, &start, &mut p).unwrap();
        AssignProcessToJobObject(job, p.hProcess).unwrap();
        ResumeThread(p.hThread);
        let ended = WaitForSingleObject(p.hProcess, 90_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        // The view and the helpers are in the job, too.
        let _ = TerminateJobObject(job, 1);
        std::env::remove_var(PART);
        assert!(ended == WAIT_OBJECT_0 && code == 0, "{test} failed over there");
    }
    false
}
pub fn wait<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(Instant::now() < until, "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Shows the view, as its own process: the test `host` of the same program.
pub fn host() {
    let Ok(folder) = std::env::var(FOLDER) else { return };
    unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: as Windows calls it.
        unsafe { DefWindowProcW(w, m, a, l) }
    }
    mantel_kit::window::prepare_process();
    // SAFETY: windows and objects of this thread, which goes on until the process is ended.
    unsafe {
        OleInitialize(None).unwrap();
        // The name that Explorer gives its windows, on a desktop where there is no other.
        let c = WNDCLASSW { lpfnWndProc: Some(procedure), lpszClassName: w!("CabinetWClass"), ..Default::default() };
        RegisterClassW(&c);
        let h = CreateWindowExW(Default::default(), c.lpszClassName, w!("Harbour"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 1000, 700, None, None, None, None).unwrap();
        let b: IExplorerBrowser = CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER).unwrap();
        b.Initialize(h, &RECT { left: 0, top: 0, right: 980, bottom: 650 }, Some(&FOLDERSETTINGS { ViewMode: FVM_DETAILS.0 as u32, fFlags: 0 })).unwrap();
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder), None).unwrap();
        b.BrowseToObject(&item, 0).unwrap();
        let until = Instant::now() + Duration::from_millis(1500);
        let mut m = MSG::default();
        while Instant::now() < until {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            MsgWaitForMultipleObjects(None, false, 20, QS_ALLINPUT);
        }
        let v: IShellView = b.GetCurrentView().unwrap();
        let s = SHCreateMemStream(None).unwrap();
        CoMarshalInterface(&s, &IShellView::IID, &v, MSHCTX_LOCAL.0 as u32, None, MSHLFLAGS_TABLESTRONG.0 as u32).unwrap();
        let mut n = 0;
        s.Seek(0, STREAM_SEEK_CUR, Some(&mut n)).unwrap();
        s.Seek(0, STREAM_SEEK_SET, None).unwrap();
        let mut bytes = vec![0u8; n as usize];
        s.Read(bytes.as_mut_ptr().cast(), n as u32, None).unwrap();
        eprintln!("VIEW {} {} {}", h.0 as isize, v.GetWindow().unwrap().0 as isize, bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

pub struct Lab {
    pub dir: PathBuf,
    child: Child,
    pub files: Files,
    pub folder: IFolderView2,
    pub uia: IUIAutomation,
}
fn child(p: HWND, class: &str) -> Option<HWND> {
    // SAFETY: windows of the other process, which only waits.
    unsafe {
        let mut c = GetWindow(p, GW_CHILD).ok();
        while let Some(w) = c {
            if class_name(w) == class {
                return Some(w);
            }
            if let Some(x) = child(w, class) {
                return Some(x);
            }
            c = GetWindow(w, GW_HWNDNEXT).ok();
        }
        None
    }
}
impl Lab {
    pub fn open(name: &str) -> Lab {
        let dir = std::env::temp_dir().join(format!("mantel-menu-lab-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Boats")).unwrap();
        for n in ["anchor.txt", "harbour.txt", "sail.txt"] {
            std::fs::write(dir.join(n), "x").unwrap();
        }
        let me = std::env::current_exe().unwrap();
        let mut c = Command::new(&me).args(["--exact", "host", "--ignored", "--nocapture"]).env(FOLDER, &dir).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        let line = BufReader::new(c.stderr.take().unwrap()).lines().map_while(std::result::Result::ok).find(|l| l.starts_with("VIEW ")).expect("the view opens");
        let p: Vec<&str> = line.split(' ').collect();
        std::env::set_var("MANTEL_MENU_LAB", &me);
        std::env::set_var("MANTEL_MENU_LAB_VIEW", p[3]);
        let (root, over): (isize, isize) = (p[1].parse().unwrap(), p[2].parse().unwrap());
        let list = child(HWND(over as _), "DirectUIHWND").expect("the view has items").0 as isize;
        let view = unwrap_view(p[3]).unwrap();
        // SAFETY: an ordinary object.
        let uia = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.unwrap();
        Lab { dir, child: c, files: Files { list, view: over, root, desktop: false }, folder: view.cast().unwrap(), uia }
    }
    pub fn index(&self, name: &str) -> i32 {
        // SAFETY: calls into the view.
        unsafe {
            let n = self.folder.ItemCount(SVGIO_ALLVIEW).unwrap();
            (0..n)
                .find(|i| self.folder.GetItem::<IShellItem>(*i).unwrap().GetDisplayName(SIGDN_PARENTRELATIVEPARSING).unwrap().to_string().unwrap() == name)
                .unwrap_or_else(|| panic!("{name} is not there"))
        }
    }
    fn element(&self, kind: UIA_CONTROLTYPE_ID, name: Option<&str>) -> IUIAutomationElement {
        // SAFETY: as above.
        unsafe {
            let all = self
                .uia
                .ElementFromHandle(self.files.list())
                .unwrap()
                .FindAll(TreeScope_Descendants, &self.uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0)).unwrap())
                .unwrap();
            (0..all.Length().unwrap()).map(|i| all.GetElement(i).unwrap()).find(|e| name.is_none_or(|n| e.CurrentName().unwrap() == n)).unwrap_or_else(|| panic!("no {name:?}"))
        }
    }
    pub fn item(&self, name: &str) -> (i32, i32) {
        // SAFETY: as above.
        let r = unsafe { self.element(UIA_ListItemControlTypeId, Some(name)).CurrentBoundingRectangle() }.unwrap();
        (r.left + 40, (r.top + r.bottom) / 2)
    }
    pub fn heading(&self) -> (i32, i32) {
        // SAFETY: as above.
        let r = unsafe { self.element(UIA_HeaderControlTypeId, None).CurrentBoundingRectangle() }.unwrap();
        (r.left + 40, (r.top + r.bottom) / 2)
    }
    pub fn back(&self) -> (i32, i32) {
        let mut r = RECT::default();
        // SAFETY: as above.
        unsafe { GetWindowRect(self.files.list(), &mut r) }.unwrap();
        (r.right - 60, r.bottom - 60)
    }
    pub fn selected(&self) -> i32 {
        // SAFETY: as above.
        unsafe { self.folder.ItemCount(SVGIO_SELECTION) }.unwrap()
    }
    /// The field in which a name is written, with what is in it.
    pub fn editing(&self) -> Option<String> {
        // SAFETY: the text stays within its room.
        unsafe {
            let e = child(self.files.list(), "Edit").or_else(|| child(HWND(self.files.view as _), "Edit")).filter(|e| IsWindowVisible(*e).as_bool())?;
            let mut b = [0u16; 128];
            let n = SendMessageW(e, WM_GETTEXT, Some(WPARAM(128)), Some(LPARAM(b.as_mut_ptr() as isize))).0;
            Some(String::from_utf16_lossy(&b[..n as usize]))
        }
    }
    /// Write another name in the field, and be done with it.
    pub fn write(&self, name: &str) {
        // SAFETY: the text lives through the call, which waits.
        unsafe {
            let e = child(self.files.list(), "Edit").or_else(|| child(HWND(self.files.view as _), "Edit")).expect("a name is being written");
            SendMessageW(e, WM_SETTEXT, None, Some(LPARAM(HSTRING::from(name).as_ptr() as isize)));
            PostMessageW(Some(e), WM_KEYDOWN, WPARAM(0x0d), LPARAM(0)).unwrap();
        }
    }
    /// Nobody has the keyboard here, so the field does not end by losing it.
    pub fn stop_editing(&self) {
        // SAFETY: a key for the field of the lab.
        unsafe {
            if let Some(e) = child(self.files.list(), "Edit").or_else(|| child(HWND(self.files.view as _), "Edit")) {
                let _ = PostMessageW(Some(e), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0));
            }
        }
        wait("nothing is being written", || self.editing().is_none().then_some(()));
    }
    pub fn windows_menu(&self) -> Option<HWND> {
        windows("#32768").into_iter().next()
    }
    pub fn close_windows_menu(&self) {
        // SAFETY: a message to the window of the lab.
        unsafe {
            for w in [self.files.list(), HWND(self.files.view as _), self.files.root()] {
                let _ = PostMessageW(Some(w), WM_CANCELMODE, WPARAM(0), LPARAM(0));
            }
        }
        wait("the menu of Windows closes", || self.windows_menu().is_none().then_some(()));
    }
    /// The names in one of our menus, and what stands for each.
    pub fn lines(&self, w: HWND) -> Vec<(String, IUIAutomationElement)> {
        // SAFETY: as above.
        unsafe {
            let Ok(e) = self.uia.ElementFromHandle(w) else { return vec![] };
            let Ok(all) = e.FindAll(TreeScope_Descendants, &self.uia.CreateTrueCondition().unwrap()) else { return vec![] };
            (0..all.Length().unwrap_or(0))
                .filter_map(|i| all.GetElement(i).ok())
                .filter(|e| [UIA_MenuItemControlTypeId, UIA_ButtonControlTypeId].contains(&e.CurrentControlType().unwrap_or_default()))
                .map(|e| (e.CurrentName().unwrap_or_default().to_string(), e))
                .collect()
        }
    }
    pub fn press(&self, w: HWND, name: &str) {
        let all = self.lines(w);
        let (_, e) = all.iter().find(|l| l.0 == name).unwrap_or_else(|| panic!("no {name} in {:?}", all.iter().map(|l| &l.0).collect::<Vec<_>>()));
        // SAFETY: as above.
        unsafe { e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).unwrap().Invoke().unwrap() }
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
/// The windows of a class that are to be seen on this desktop.
pub fn windows(class: &str) -> Vec<HWND> {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        // SAFETY: the list lives through the call below.
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(w) };
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    // SAFETY: as above.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut all as isize));
        all.into_iter().filter(|w| class_name(*w) == class && IsWindowVisible(*w).as_bool()).collect()
    }
}
/// Our menus, the first one first.
pub fn ours() -> Vec<HWND> {
    let mut all = windows("Mantel.Menu");
    all.reverse();
    all
}

/// Everything that would have been done to the real computer.
pub static DONE: Mutex<Vec<String>> = Mutex::new(vec![]);
pub fn done(s: String) {
    DONE.lock().unwrap().push(s);
}
pub fn took() -> Vec<String> {
    std::mem::take(&mut DONE.lock().unwrap())
}
pub struct Fake;
impl Hands for Fake {
    fn play(&self, _: (i32, i32), up: bool) {
        done(format!("play{}", if up { " and up" } else { "" }));
    }
    fn key(&self, _: Files) {
        done("key".into());
    }
}
impl Around for Fake {
    fn front(&self, _: HWND) {}
    fn copy(&self, text: &str) {
        done(format!("copy {text}"));
    }
    fn terminal(&self, folder: PathBuf) {
        done(format!("terminal {}", folder.display()));
    }
    fn open(&self, address: &'static str) {
        done(format!("open {address}"));
    }
    fn send(&self, paths: Vec<PathBuf>) {
        done(format!("send {}", paths.len()));
    }
    fn to_phone(&self, paths: Vec<PathBuf>) {
        done(format!("to phone {}", paths.len()));
    }
    fn hidden(&self, all: Vec<String>) {
        done(format!("hidden {all:?}"));
    }
}
/// A desk on a thread of its own, that listens to what the test plays.
pub fn desk(env: &[(&str, &str)]) -> (Door, std::thread::JoinHandle<()>) {
    desk_for(env, true)
}
/// Without `hook` it is like that of another program, which asks for its menus.
pub fn desk_for(env: &[(&str, &str)], hook: bool) -> (Door, std::thread::JoinHandle<()>) {
    let (to, from) = channel();
    let folder = std::env::temp_dir().join(format!("mantel-menu-warm-{}", std::process::id()));
    let env = env.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let t = std::thread::spawn(move || {
        let f = folder.clone();
        let setup =
            Setup { program: env!("CARGO_BIN_EXE_mantel-menu").into(), env, folder, around: Box::new(Fake), hands: if hook { Some(|| Box::new(Fake)) } else { None }, real: false, warm: !hook };
        desk::run(setup, |door| {
            door.settings(Settings { on: true, hidden: vec![] });
            to.send(door).unwrap();
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(f);
    });
    (from.recv().unwrap(), t)
}
