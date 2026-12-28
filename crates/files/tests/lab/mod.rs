//! A window station that nobody sees, with a clipboard apart from the real one and no sound, and folders full of made-up files.
use mantel_files::work::{Job, Real, State, Task, Work};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PART: &str = "MANTEL_FILES_PART";
static STARTING: Mutex<()> = Mutex::new(());

/// The same, for a test that uses the clipboard. All hidden stations of a person are one and the same, whoever makes them, so there is only
/// one clipboard for all of them.
pub fn hidden_with_clipboard(test: &str) -> bool {
    if std::env::var(PART).is_ok_and(|p| p == test) {
        return hidden(test);
    }
    // SAFETY: waited for and given back by this thread. If a test before has crashed, it is ours all the same.
    unsafe {
        let turn = CreateMutexW(None, false, w!("Local\\mantel-test-clipboard")).unwrap();
        WaitForSingleObject(turn, INFINITE);
        let done = std::panic::catch_unwind(|| hidden(test));
        let _ = ReleaseMutex(turn);
        let _ = CloseHandle(turn);
        done.unwrap_or_else(|e| std::panic::resume_unwind(e))
    }
}
/// True on the hidden station. Called from elsewhere, it runs the test there in a process of its own, and is false once that went well.
pub fn hidden(test: &str) -> bool {
    over_there(test, true)
}
/// The same on a hidden desktop beside the real one. Only there a window counts as visible for Windows, and paints. The clipboard there is
/// that of the person, so nothing may be copied, cut or pasted.
pub fn hidden_on_a_desktop(test: &str) -> bool {
    over_there(test, false)
}
fn over_there(test: &str, apart: bool) -> bool {
    if std::env::var(PART).is_ok_and(|p| p == test) {
        // SAFETY: once, for the thread of the test. For looking at the windows of others.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        return true;
    }
    // SAFETY: every structure lives through its call, and the handles until the process ends.
    unsafe {
        let (job, p) = {
            let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
            let was = GetProcessWindowStation().unwrap();
            let own = if apart { CreateWindowStationW(None, 0, 0x37f | 0xf0000, None).unwrap() } else { was };
            let mut b = [0u16; 128];
            GetUserObjectInformationW(HANDLE(own.0), UOI_NAME, Some(b.as_mut_ptr().cast()), 256, None).unwrap();
            let station = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap()]);
            SetProcessWindowStation(own).unwrap();
            let name = format!("mantel-files-{}-{test}", std::process::id());
            let desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None);
            SetProcessWindowStation(was).unwrap();
            // Nobody closes it, so it stays for as long as this process.
            desktop.unwrap();
            let job = CreateJobObjectW(None, None).unwrap();
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).unwrap();
            let mut desk: Vec<u16> = format!("{station}\\{name}\0").encode_utf16().collect();
            let mut line: Vec<u16> = format!("\"{}\" --exact {test} --nocapture\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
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
            std::env::set_var(PART, test);
            let made = CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, CREATE_SUSPENDED | CREATE_NO_WINDOW, None, None, &start, &mut p);
            std::env::remove_var(PART);
            made.unwrap();
            AssignProcessToJobObject(job, p.hProcess).unwrap();
            ResumeThread(p.hThread);
            (job, p)
        };
        let ended = WaitForSingleObject(p.hProcess, 150_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        let _ = TerminateJobObject(job, 1);
        if ended != WAIT_OBJECT_0 || code != 0 {
            // It could not tidy up after itself.
            std::thread::sleep(Duration::from_millis(300));
            let dir = place(test, p.dwProcessId);
            empty_bin_of(&dir);
            let _ = std::fs::remove_dir_all(exact(&dir));
            panic!("{test} failed over there");
        }
    }
    false
}

fn place(test: &str, id: u32) -> PathBuf {
    std::fs::canonicalize(std::env::temp_dir()).map(|p| PathBuf::from(p.to_str().unwrap().trim_start_matches(r"\\?\"))).unwrap().join(format!("mantel-files-{test}-{id}"))
}
pub fn exact(p: &Path) -> PathBuf {
    let s = p.as_os_str();
    if s.to_string_lossy().starts_with(r"\\") {
        return p.into();
    }
    let mut o = OsString::from(r"\\?\");
    o.push(s);
    o.into()
}

/// What of a folder is in the Recycle Bin: where it was, and the two files that it is there. Everything else there is left alone.
pub fn in_bin(of: &Path) -> Vec<(PathBuf, PathBuf, PathBuf)> {
    let mut out = vec![];
    for bin in std::fs::read_dir(r"C:\$Recycle.Bin").into_iter().flatten().flatten() {
        for e in std::fs::read_dir(bin.path()).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix("$I") else { continue };
            let Ok(b) = std::fs::read(e.path()) else { continue };
            let units: Vec<u16> = b.get(28..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
            let from = PathBuf::from(OsString::from_wide(&units));
            if from.starts_with(of) && from != of {
                out.push((from, e.path(), bin.path().join(format!("$R{rest}"))));
            }
        }
    }
    out.sort();
    out
}
fn empty_bin_of(of: &Path) {
    assert!(of.file_name().unwrap().to_str().unwrap().starts_with("mantel-files-"));
    for (_, i, r) in in_bin(of) {
        assert!(r.file_name().unwrap().to_str().unwrap().starts_with("$R"));
        let _ = if r.is_dir() { std::fs::remove_dir_all(&r) } else { std::fs::remove_file(&r) };
        let _ = std::fs::remove_file(i);
    }
}

pub struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new(test: &str) -> Scratch {
        let p = place(test, std::process::id());
        std::fs::create_dir(&p).unwrap();
        Scratch(p)
    }
    pub fn at(&self, name: &str) -> PathBuf {
        if name.is_empty() {
            self.0.clone()
        } else {
            self.0.join(name)
        }
    }
    /// Files with their contents; folders end in a stroke.
    pub fn make(&self, all: &[&str]) {
        for n in all {
            let (name, text) = n.split_once('=').unwrap_or((n, ""));
            let p = exact(&self.at(name.trim_end_matches('\\')));
            if name.ends_with('\\') {
                std::fs::create_dir_all(p).unwrap();
            } else {
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
    }
    /// Everything there is, in the same words.
    pub fn all(&self) -> Vec<String> {
        self.under("")
    }
    pub fn under(&self, name: &str) -> Vec<String> {
        let (root, mut out, mut todo) = (exact(&self.at(name)), BTreeMap::new(), vec![exact(&self.at(name))]);
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                // Some look while files are on their way out.
                let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
                let name = p.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
                let m = match std::fs::symlink_metadata(&p) {
                    Err(e) if gone(&e) => continue,
                    m => m.unwrap(),
                };
                if m.is_symlink() {
                    out.insert(name + "@", ());
                } else if m.is_dir() {
                    out.insert(name + "\\", ());
                    todo.push(p);
                } else if m.file_size() > 100 {
                    out.insert(format!("{name}:{}", m.file_size()), ());
                } else {
                    match std::fs::read(&p) {
                        Err(e) if gone(&e) => continue,
                        text => out.insert(format!("{name}={}", String::from_utf8_lossy(&text.unwrap())), ()),
                    };
                }
            }
        }
        out.into_keys().collect()
    }
    /// Where the things in the Recycle Bin were that came from here.
    pub fn bin(&self) -> Vec<String> {
        // What has been brought back leaves its entry behind, which Windows does not show.
        in_bin(&self.0).iter().filter(|b| std::fs::symlink_metadata(&b.2).is_ok()).map(|b| b.0.strip_prefix(&self.0).unwrap().to_string_lossy().into_owned()).collect()
    }
    pub fn check(&self, job: &Job) {
        let own = |p: &Path| {
            let s = p.to_string_lossy().to_lowercase();
            let dir = self.0.to_string_lossy().to_lowercase();
            let s = s.trim_start_matches(r"\\?\").replace(r"\\localhost\c$\", r"c:\");
            assert!(s.starts_with(&dir) && s.len() > dir.len() && !s.contains(r"\.."), "{s} is not ours");
        };
        match job {
            Job::Copy { what, to } | Job::Move { what, to } => {
                what.iter().for_each(|p| own(p));
                own(&to.join("x"));
            }
            Job::Recycle(what) | Job::Erase(what) => what.iter().for_each(|p| own(p)),
            Job::Rename { what, .. } => own(what),
            Job::Folder { inside, .. } => own(&inside.join("x")),
        }
    }
    pub fn begin(&self, real: &Real, job: Job, owner: isize) -> Box<dyn Task> {
        self.check(&job);
        real.begin(job, owner, Arc::new(|| {}))
    }
    /// Does it to the end, without any question.
    pub fn run(&self, real: &Real, job: Job) -> State {
        wait(&*self.begin(real, job, 0), &[])
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        // The process of the last job goes a moment later.
        empty_bin_of(&self.0);
        for _ in 0..20 {
            if std::fs::remove_dir_all(exact(&self.0)).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("{} is left", self.0.display());
    }
}

pub fn real() -> Real {
    Real::with(env!("CARGO_BIN_EXE_mantel-files").into(), vec![])
}
/// With something that goes wrong on purpose.
pub fn real_but(made: &str) -> Real {
    Real::with(env!("CARGO_BIN_EXE_mantel-files").into(), vec![("MANTEL_FILES_MADE".into(), made.into())])
}
pub fn real_with(env: &[(&str, &str)]) -> Real {
    Real::with(env!("CARGO_BIN_EXE_mantel-files").into(), env.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect())
}
pub fn close(window: isize) {
    // SAFETY: the window of the lab.
    unsafe { PostMessageW(Some(HWND(window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
}
pub static ASKED: AtomicUsize = AtomicUsize::new(0);
/// Until it is over. A question is answered with the next of these words; one too many is a mistake.
pub fn wait(task: &dyn Task, answers: &[&str]) -> State {
    let end = Instant::now() + Duration::from_secs(60);
    let mut left = answers.iter();
    loop {
        let s = task.state();
        if !matches!(s, State::Going(_)) {
            assert_eq!(left.next(), None, "not asked: {s:?}");
            return s;
        }
        if let Some(q) = question() {
            ASKED.fetch_add(1, SeqCst);
            let Some(a) = left.next() else { panic!("a question without an answer: {q:?}") };
            q.answer(a);
        }
        assert!(Instant::now() < end, "waited too long: {:?}", windows_here());
        std::thread::sleep(Duration::from_millis(20));
    }
}
pub fn undo(real: &Real, answers: &[&str]) -> State {
    let t = real.undo(None, 0, Arc::new(|| {})).expect("there is something to take back");
    wait(&*t, answers)
}
pub fn done(paths: &[PathBuf]) -> State {
    State::Done(paths.to_vec())
}

/// Shown, as its thread sees it. Windows itself says that nothing on such a station is visible.
fn shown(w: HWND) -> bool {
    // SAFETY: a plain question.
    unsafe { GetWindowLongW(w, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 }
}
/// All windows that would be seen here.
pub fn windows_here() -> Vec<(HWND, String, String)> {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        // SAFETY: the list lives through the call below.
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(w) };
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    // SAFETY: as above; the texts stay within their room.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut all as isize));
        let text = |f: &dyn Fn(&mut [u16]) -> i32| {
            let mut b = [0u16; 200];
            let n = f(&mut b) as usize;
            String::from_utf16_lossy(&b[..n])
        };
        all.into_iter().filter(|w| shown(*w)).map(|w| (w, text(&|b| GetClassNameW(w, b)), text(&|b| GetWindowTextW(w, b)))).collect()
    }
}
/// Something that can be pressed: a window of its own, or a thing drawn into one.
enum Press {
    Button(HWND),
    Drawn(IAccessible, VARIANT),
}
pub struct Question {
    pub window: HWND,
    /// The title, then what it says.
    pub texts: Vec<String>,
    presses: Vec<(String, Press)>,
}
impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?} {:?}", self.texts, self.presses.iter().map(|p| &p.0).collect::<Vec<_>>())
    }
}
impl Question {
    pub fn answer(&self, word: &str) {
        eprintln!("  question: {self:?} -> {word}");
        let p = self.presses.iter().find(|p| p.0.starts_with(word)).unwrap_or_else(|| panic!("no {word:?} in {self:?}"));
        // SAFETY: a button of a window of this hidden station.
        unsafe {
            match &p.1 {
                Press::Button(w) => PostMessageW(Some(*w), BM_CLICK, WPARAM(0), LPARAM(0)).unwrap(),
                Press::Drawn(a, v) => a.accDoDefaultAction(v).unwrap(),
            }
        }
        let end = Instant::now() + Duration::from_secs(10);
        while shown(self.window) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
fn text_of(w: HWND, class: bool) -> String {
    let (mut b, mut n) = ([0u16; 400], 0usize);
    // SAFETY: the texts stay within their room.
    unsafe {
        if class {
            n = GetClassNameW(w, &mut b) as usize;
        } else {
            SendMessageTimeoutW(w, WM_GETTEXT, WPARAM(400), LPARAM(b.as_mut_ptr() as isize), SMTO_ABORTIFHUNG, 1000, Some(&mut n));
        }
    }
    String::from_utf16_lossy(&b[..n.min(400)]).replace('&', "").trim_end_matches('\0').to_string()
}
/// What is drawn into a window, as it says itself.
fn drawn(a: &IAccessible, q: &mut Question) {
    // SAFETY: room for as many as is said.
    unsafe {
        let n = a.accChildCount().unwrap_or(0).max(0) as usize;
        let (mut all, mut got) = (vec![VARIANT::default(); n], 0);
        if n == 0 || AccessibleChildren(a, 0, &mut all, &mut got).is_err() {
            return;
        }
        for v in &all[..got as usize] {
            let (at, id) = match IDispatch::try_from(v).ok().and_then(|d| d.cast::<IAccessible>().ok()) {
                Some(c) => (c, VARIANT::from(0i32)),
                None => (a.clone(), v.clone()),
            };
            let name = at.get_accName(&id).map(|n| n.to_string()).unwrap_or_default();
            let role = at.get_accRole(&id).ok().and_then(|r| i32::try_from(&r).ok()).unwrap_or(0) as u32;
            // Its frame and those of the windows in it, which are looked at by themselves.
            if [ROLE_SYSTEM_WINDOW, ROLE_SYSTEM_TITLEBAR, ROLE_SYSTEM_SCROLLBAR, ROLE_SYSTEM_MENUBAR].contains(&role) {
                continue;
            }
            if !name.is_empty() {
                if role == ROLE_SYSTEM_PUSHBUTTON {
                    q.presses.push((name, Press::Drawn(at.clone(), id.clone())));
                } else {
                    q.texts.push(name);
                }
            }
            if at != *a {
                drawn(&at, q);
            }
        }
    }
}
/// A window that waits for an answer, once it is complete. The one that shows how far a job is, is none.
pub fn question() -> Option<Question> {
    let first = asks()?;
    std::thread::sleep(Duration::from_millis(60));
    asks().filter(|q| format!("{q:?}") == format!("{first:?}"))
}
fn asks() -> Option<Question> {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        // SAFETY: the list lives through the call below.
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(w) };
        true.into()
    }
    let window = windows_here().into_iter().find(|w| w.1 == "#32770" && !progress(&w.2))?;
    let mut q = Question { window: window.0, texts: vec![window.2], presses: vec![] };
    let mut all: Vec<HWND> = vec![];
    // SAFETY: as above.
    unsafe {
        let _ = EnumChildWindows(Some(window.0), Some(each), LPARAM(&raw mut all as isize));
        for w in all.into_iter().filter(|w| shown(*w)) {
            match text_of(w, true).as_str() {
                "Button" => q.presses.push((text_of(w, false), Press::Button(w))),
                "DirectUIHWND" => {
                    let mut a: Option<IAccessible> = None;
                    if AccessibleObjectFromWindow(w, OBJID_CLIENT.0 as u32, &IAccessible::IID, (&raw mut a).cast()).is_ok() {
                        drawn(&a?, &mut q);
                    }
                }
                _ => q.texts.extend(Some(text_of(w, false)).filter(|t| !t.is_empty())),
            }
        }
    }
    // Not finished yet.
    (!q.presses.is_empty()).then_some(q)
}
pub fn progress(title: &str) -> bool {
    title.contains("% complete") || title.contains("remaining") || ["Copying", "Moving", "Deleting", "Renaming", "Preparing", "Recycling"].iter().any(|t| title.starts_with(t))
}
/// A window like ours, for questions to belong to. On a thread that listens to it.
pub fn owner() -> isize {
    let (to, from) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
            // SAFETY: as Windows calls it.
            unsafe { DefWindowProcW(w, m, a, l) }
        }
        // SAFETY: a window of this thread, which goes on until it is closed.
        unsafe {
            let c = WNDCLASSW { lpfnWndProc: Some(procedure), lpszClassName: w!("MantelLabOwner"), ..Default::default() };
            RegisterClassW(&c);
            let w = CreateWindowExW(Default::default(), c.lpszClassName, w!("Harbour"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 900, 600, None, None, None, None).unwrap();
            to.send(w.0 as isize).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
                if !IsWindow(Some(w)).as_bool() {
                    break;
                }
            }
        }
    });
    from.recv().unwrap()
}
/// A folder that is another one. Needs no rights.
pub fn junction(at: &Path, to: &Path) {
    let done = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(at).arg(to).stdout(std::process::Stdio::null()).status().unwrap();
    assert!(done.success());
}

/// Settings of a person who does not want a Recycle Bin, beside the real ones. They go with this, or when Windows ends.
pub struct Settings(pub String);
impl Settings {
    pub fn without_bin(of: &Path) -> Settings {
        use windows::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
        use windows::Win32::System::Registry::*;
        let name = format!(r"Software\mantel-files-test-{}", std::process::id());
        let drive = HSTRING::from(format!("{}\\", &of.to_str().unwrap()[..2]));
        let mut b = [0u16; 64];
        // SAFETY: a key of our own; everything lives through the calls.
        unsafe {
            GetVolumeNameForVolumeMountPointW(&drive, &mut b).unwrap();
            let v = PCWSTR(b.as_ptr()).to_string().unwrap();
            let id = &v[v.find('{').unwrap()..=v.find('}').unwrap()];
            let mut key = HKEY::default();
            // Each step by itself, because all of them are to be gone after a restart.
            let mut path = name.clone();
            for part in ["", r"\Software", r"\Microsoft", r"\Windows", r"\CurrentVersion", r"\Explorer", r"\BitBucket", r"\Volume", &format!(r"\{id}")] {
                path += part;
                RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(&path), None, None, REG_OPTION_VOLATILE, KEY_ALL_ACCESS, None, &mut key, None).ok().unwrap();
            }
            for (n, v) in [(w!("NukeOnDelete"), 1u32), (w!("MaxCapacity"), 1000)] {
                RegSetValueExW(key, n, None, REG_DWORD, Some(&v.to_le_bytes())).ok().unwrap();
            }
        }
        Settings(name)
    }
}
impl Drop for Settings {
    fn drop(&mut self) {
        assert!(self.0.starts_with(r"Software\mantel-files-test-"));
        // SAFETY: the key made above.
        let _ = unsafe { windows::Win32::System::Registry::RegDeleteTreeW(windows::Win32::System::Registry::HKEY_CURRENT_USER, &HSTRING::from(&self.0)) };
    }
}
