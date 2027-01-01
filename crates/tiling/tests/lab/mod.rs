//! A desktop that nobody sees, and on it windows of another program of ours. Nothing in here reaches the desktop of the person: windows of
//! one desktop can neither be seen nor listed from another.
use mantel_protocol::look::{Accent, Look, Theme};
use mantel_tiling::bubble::CLASS;
use mantel_tiling::desk::{Desk, Door};
use mantel_tiling::engine::{Hand, Id, Screen, Step, View, Wants};
use mantel_tiling::geom::{rect, Rect};
use mantel_tiling::layout::Layout;
use mantel_tiling::scene::{Role, Scene};
use mantel_tiling::store::Store;
use mantel_tiling::world::{Real, World};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PART: &str = "MANTEL_TILING_PART";
const WINDOWS: &str = "windows";

/// True on the hidden desktop. Called from elsewhere, it runs the test there in a process of its own, and is false once that went well.
pub fn hidden(test: &str) -> bool {
    match std::env::var(PART) {
        Ok(p) if p == WINDOWS => {
            windows_program();
            std::process::exit(0);
        }
        Ok(p) if p == test => {
            // SAFETY: before any window is made.
            let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            return true;
        }
        _ => {}
    }
    // SAFETY: every structure lives through its call, and the handles until the process ends.
    unsafe {
        let name = format!("mantel-tiling-{}-{test}", std::process::id());
        let _desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
        let job = CreateJobObjectW(None, None).unwrap();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).unwrap();
        let mut desk: Vec<u16> = format!("winsta0\\{name}\0").encode_utf16().collect();
        let mut line: Vec<u16> = format!("\"{}\" --exact {test} --nocapture\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
        // For this one process only: other tests run beside it.
        let mut env: Vec<u16> = vec![];
        for (k, v) in std::env::vars().filter(|(k, _)| k != PART && k != "MANTEL_TEST").chain([(PART.to_string(), test.to_string())]) {
            env.extend(format!("{k}={v}\0").encode_utf16());
        }
        env.push(0);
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
        let flags = CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT;
        CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, flags, Some(env.as_ptr().cast()), None, &start, &mut p).unwrap();
        AssignProcessToJobObject(job, p.hProcess).unwrap();
        ResumeThread(p.hThread);
        let ended = WaitForSingleObject(p.hProcess, 90_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        let _ = TerminateJobObject(job, 1);
        assert!(ended == WAIT_OBJECT_0 && code == 0, "{test} failed over there");
    }
    false
}

pub fn wait(what: &str, mut f: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(8);
    while !f() {
        assert!(Instant::now() < until, "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// --- the other program ---

/// Each word on its input is a window, and the answer is its handle.
fn windows_program() {
    // SAFETY: before any window is made.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    for line in std::io::stdin().lines().map_while(std::io::Result::ok) {
        let (to, from) = channel();
        // Each has a thread of its own, so that one can hang alone.
        std::thread::spawn(move || {
            // SAFETY: the window belongs to this thread.
            unsafe {
                let h = window(&line);
                to.send(h.0 as isize).unwrap();
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            }
        });
        // The test harness writes to standard output as well, but never such a line.
        println!("\nwindow {}", from.recv().unwrap());
    }
}
unsafe fn window(kind: &str) -> HWND {
    // SAFETY: the class and the names live through the calls.
    unsafe {
        let mut w: Vec<&str> = kind.split(' ').collect();
        let place: Vec<i32> = w.split_off(1).iter().map(|n| n.parse().unwrap()).collect();
        let name = HSTRING::from(format!("Mantel.Lab.{}", w[0]));
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        // As the apps of the Store have it: with an app in it, or left over from one.
        let frame = matches!(w[0], "frame" | "empty");
        let name = if frame { HSTRING::from("ApplicationFrameWindow") } else { name };
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: PCWSTR(name.as_ptr()), hbrBackground: CreateSolidBrush(COLORREF(0x00a06030)), ..Default::default() };
        RegisterClassW(&class);
        let (style, ex) = match w[0] {
            "fixed" => (WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU, WINDOW_EX_STYLE(0)),
            "tool" => (WS_OVERLAPPEDWINDOW, WS_EX_TOOLWINDOW),
            "top" => (WS_OVERLAPPEDWINDOW, WS_EX_TOPMOST),
            "game" => (WS_POPUP, WINDOW_EX_STYLE(0)),
            _ => (WS_OVERLAPPEDWINDOW, WINDOW_EX_STYLE(0)),
        };
        let show = if w[0] == "large" { WS_MAXIMIZE } else { WINDOW_STYLE(0) };
        let h = CreateWindowExW(ex, &name, w!("Example"), style | show | WS_VISIBLE, place[0], place[1], place[2], place[3], None, None, Some(instance), None).unwrap();
        if w[0] == "frame" {
            let app = w!("Windows.UI.Core.CoreWindow");
            RegisterClassW(&WNDCLASSW { lpszClassName: app, ..class });
            CreateWindowExW(Default::default(), app, None, WS_CHILD | WS_VISIBLE, 0, 40, 300, 200, Some(h), None, Some(instance), None).unwrap();
        }
        if w[0] == "torn" {
            // In hand from the first moment on.
            NotifyWinEvent(EVENT_SYSTEM_MOVESIZESTART, h, OBJID_WINDOW.0, 0);
        }
        h
    }
}
/// Hangs for so many milliseconds.
const HANG: u32 = WM_APP + 1;
/// Says to everybody that the person has taken hold of it, or let go.
const HAND: u32 = WM_APP + 2;
/// Hidden without being minimised, as on another virtual desktop. Only its own program may do that.
const CLOAK: u32 = WM_APP + 3;
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the structures are those that belong to the messages.
    unsafe {
        let mut class = [0u16; 64];
        let n = GetClassNameW(h, &mut class) as usize;
        let kind = String::from_utf16_lossy(&class[..n]);
        match m {
            HANG => std::thread::sleep(Duration::from_millis(w.0 as u64)),
            HAND => NotifyWinEvent(w.0 as u32, h, OBJID_WINDOW.0, 0),
            CLOAK => {
                let on = BOOL::from(w.0 != 0);
                DwmSetWindowAttribute(h, DWMWA_CLOAK, (&raw const on).cast(), size_of_val(&on) as u32).unwrap();
            }
            WM_GETMINMAXINFO if kind.ends_with("broad") => {
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize.x = 1100;
                return LRESULT(0);
            }
            // Says nothing about it, and still gets no smaller.
            WM_WINDOWPOSCHANGING if kind.ends_with("secret") => {
                let p = &mut *(l.0 as *mut WINDOWPOS);
                p.cx = p.cx.max(1000);
                return LRESULT(0);
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(h, m, w, l)
    }
}

pub struct Program {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Program {
    pub fn start() -> Program {
        let test = std::env::var(PART).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap()).args(["--exact", &test, "--nocapture"]).env(PART, WINDOWS).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        Program { input: child.stdin.take().unwrap(), output: BufReader::new(child.stdout.take().unwrap()), child }
    }
    pub fn window(&mut self, kind: &str, x: i32, y: i32, w: i32, h: i32) -> Win {
        writeln!(self.input, "{kind} {x} {y} {w} {h}").unwrap();
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "it is gone");
            if let Some(id) = line.trim().strip_prefix("window ") {
                return Win(id.parse().unwrap());
            }
        }
    }
    /// Without a word to its windows.
    pub fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Win(pub Id);
impl Win {
    pub fn h(self) -> HWND {
        HWND(self.0 as _)
    }
    pub fn seen(self) -> Rect {
        Real::default().place(self.0).unwrap()
    }
    pub fn outer(self) -> Rect {
        let mut r = RECT::default();
        // SAFETY: the rectangle lives through the call.
        unsafe { GetWindowRect(self.h(), &mut r) }.unwrap();
        rect(r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
    pub fn show(self, how: SHOW_WINDOW_CMD) {
        // SAFETY: no pointers.
        let _ = unsafe { ShowWindow(self.h(), how) };
    }
    pub fn large(self) -> bool {
        // SAFETY: no pointers.
        unsafe { IsZoomed(self.h()) }.as_bool()
    }
    pub fn small(self) -> bool {
        // SAFETY: no pointers.
        unsafe { IsIconic(self.h()) }.as_bool()
    }
    pub fn there(self) -> bool {
        // SAFETY: no pointers.
        unsafe { IsWindow(Some(self.h())).as_bool() && IsWindowVisible(self.h()).as_bool() }
    }
    pub fn close(self) {
        self.post(WM_CLOSE, 0);
    }
    pub fn hang(self, ms: usize) {
        self.post(HANG, ms);
    }
    pub fn cloak(self, on: bool) {
        // SAFETY: no pointers.
        unsafe { SendMessageW(self.h(), CLOAK, Some(WPARAM(on.into())), None) };
    }
    fn post(self, m: u32, w: usize) {
        // SAFETY: no pointers.
        unsafe { PostMessageW(Some(self.h()), m, WPARAM(w), LPARAM(0)) }.unwrap();
    }
    /// As if the person took hold of it, put it there, and let go. Only the messages that Windows sends about it, and no mouse.
    pub fn drag(self, to: Rect) {
        self.hold();
        self.put(to);
        std::thread::sleep(Duration::from_millis(80));
        self.drop();
    }
    pub fn hold(self) {
        // SAFETY: no pointers.
        unsafe { SendMessageW(self.h(), HAND, Some(WPARAM(EVENT_SYSTEM_MOVESIZESTART as usize)), None) };
        std::thread::sleep(Duration::from_millis(80));
    }
    pub fn put(self, to: Rect) {
        // SAFETY: no pointers.
        unsafe { SetWindowPos(self.h(), None, to.x, to.y, to.w, to.h, SWP_NOZORDER | SWP_NOACTIVATE) }.unwrap();
    }
    pub fn drop(self) {
        // SAFETY: no pointers.
        unsafe { SendMessageW(self.h(), HAND, Some(WPARAM(EVENT_SYSTEM_MOVESIZEEND as usize)), None) };
    }
    /// Whether Windows lets us say how the corners of a window of another program are.
    pub fn round(self) -> Result<()> {
        let how = DWMWCP_ROUND;
        // SAFETY: the value is as large as it says.
        unsafe { DwmSetWindowAttribute(self.h(), DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const how).cast(), size_of_val(&how) as u32) }
    }
}

// --- the module without Core ---

#[derive(Clone, Default)]
pub struct Pointer(Arc<Mutex<((i32, i32), bool)>>, Arc<AtomicBool>);
impl Pointer {
    pub fn go(&self, to: (i32, i32)) {
        self.0.lock().unwrap().0 = to;
    }
    pub fn shift(&self, on: bool) {
        self.0.lock().unwrap().1 = on;
    }
    pub fn button(&self, on: bool) {
        self.1.store(on, SeqCst);
    }
    fn get(&self) -> ((i32, i32), bool) {
        *self.0.lock().unwrap()
    }
}
/// The real one, with a made-up pointer and a made-up Shift. The keyboard is not listened to.
struct Made(Real, Pointer);
impl World for Made {
    fn view(&mut self, floats: &[String], known: &HashSet<Id>) -> View {
        let (pointer, shift) = self.1.get();
        View { pointer, shift, ..self.0.view(floats, known) }
    }
    fn screens(&self) -> Vec<Screen> {
        self.0.screens()
    }
    fn run(&mut self, steps: &[Step]) {
        let t = Instant::now();
        self.0.run(steps);
        println!("{} steps in {} ms", steps.len(), t.elapsed().as_millis());
        assert!(t.elapsed() < Duration::from_millis(700), "somebody was waited for");
    }
    fn place(&self, id: Id) -> Option<Rect> {
        self.0.place(id)
    }
    fn hand(&self, id: Id) -> Option<Hand> {
        let (pointer, shift) = self.1.get();
        Some(Hand { place: self.0.place(id)?, large: Win(id).large(), pointer, shift })
    }
    fn in_hand(&self, _: Id) -> bool {
        true
    }
    fn pressed(&self) -> bool {
        self.1 .1.load(SeqCst)
    }
    fn hangs(&self, id: Id) -> bool {
        self.0.hangs(id)
    }
    fn title(&self, id: Id) -> String {
        self.0.title(id)
    }
    fn keys(&self) -> bool {
        false
    }
    fn thread(&self, id: Id) -> u32 {
        self.0.thread(id)
    }
    fn program(&mut self, id: Id) -> String {
        self.0.program(id)
    }
    fn stem(&self, id: Id) -> String {
        self.0.stem(id)
    }
    fn real(&self) -> bool {
        true
    }
}

pub struct Lab {
    door: Door,
    thread: Option<std::thread::JoinHandle<()>>,
    pub pointer: Pointer,
    pub folder: PathBuf,
    /// The main screen.
    pub screen: Screen,
}
impl Lab {
    /// In columns, new windows float, and nobody asks whether it is comfortable.
    pub fn new(name: &str) -> Lab {
        Lab::with(name, Wants { layout: Layout::Columns, join: false, comfort: (0, 0), ..Wants::default() })
    }
    /// As it is if the person has changed no setting.
    pub fn today(name: &str) -> Lab {
        Lab::with(name, Wants::default())
    }
    fn with(name: &str, wants: Wants) -> Lab {
        let folder = folder(name);
        let (to, from) = channel();
        let (pointer, f) = (Pointer::default(), folder.clone());
        let p = pointer.clone();
        let thread = std::thread::spawn(move || {
            let (store, saved) = Store::open(&f).unwrap();
            let (mut d, door) = Desk::new(Box::new(Made(Real::default(), p)), store, saved).unwrap();
            d.engine.wants = wants;
            d.settle();
            to.send(door).unwrap();
            d.run();
        });
        Lab { door: from.recv().unwrap(), thread: Some(thread), pointer, folder, screen: main_screen() }
    }
    pub fn ask<T: Send + 'static>(&self, f: impl FnOnce(&mut Desk) -> T + Send + 'static) -> T {
        let (to, from) = channel();
        self.door.ask(move |d| drop(to.send(f(d))));
        from.recv_timeout(Duration::from_secs(5)).expect("it answers")
    }
    pub fn on(&self, on: bool) {
        let key = self.screen.key.clone();
        self.ask(move |d| d.change(|e| e.set_on(&key, on)));
    }
    pub fn order(&self) -> Vec<Win> {
        let key = self.screen.key.clone();
        self.ask(move |d| d.engine.windows(&key)).into_iter().map(Win).collect()
    }
    /// As the setting "New windows" has it.
    pub fn joining(&self) {
        self.ask(|d| d.engine.wants.join = true);
    }
    pub fn floating(&self) -> Vec<Win> {
        self.ask(|d| d.engine.floating()).into_iter().map(Win).collect()
    }
    /// What is shown for the window in hand.
    pub fn scene(&self) -> Option<Scene> {
        self.ask(|d| d.scene.clone())
    }
    /// Its place in there.
    pub fn shown(&self) -> Option<Rect> {
        self.scene()?.on[0].spots.iter().find(|s| s.role == Role::Hand).map(|s| s.place)
    }
    /// That of any window, on whichever screen.
    pub fn spot(&self, w: Win) -> Option<Rect> {
        self.scene()?.on.iter().flat_map(|o| &o.spots).find(|s| s.id == w.0).map(|s| s.place)
    }
    /// Until these stand beside each other from edge to edge, with the gap that is set.
    pub fn columns(&self, what: &str, all: &[Win]) {
        let (work, gap) = (self.screen.work, (8.0 * self.screen.scale).round() as i32);
        let good = || {
            let r: Vec<Rect> = all.iter().map(|w| w.seen()).collect();
            r.first().is_some_and(|f| f.x == work.x + gap)
                && r.last().is_some_and(|l| l.right() == work.right() - gap)
                && r.iter().all(|r| r.y == work.y + gap && r.bottom() == work.bottom() - gap)
                && r.windows(2).all(|p| p[1].x == p[0].right() + gap)
        };
        let until = Instant::now() + Duration::from_secs(8);
        while !good() {
            assert!(Instant::now() < until, "{what}: {:?} in {work:?} with {gap}", all.iter().map(|w| (w.seen(), w.outer())).collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        self.door.quit();
        let _ = self.thread.take().map(|t| t.join());
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
/// The window of the preview, if it can be seen: its style, and the window right above it.
pub fn bubble() -> Option<(WINDOW_EX_STYLE, Rect, Win)> {
    // SAFETY: no pointers.
    unsafe {
        let w = *seen(CLASS).first()?;
        Some((WINDOW_EX_STYLE(GetWindowLongPtrW(w.h(), GWL_EXSTYLE) as u32), w.outer(), Win(GetWindow(w.h(), GW_HWNDPREV).ok()?.0 as Id)))
    }
}
/// Where all of them are that can be seen.
pub fn bubbles() -> Vec<Rect> {
    seen(CLASS).into_iter().map(Win::outer).collect()
}
/// The windows of this class that can be seen.
pub fn seen(class: &str) -> Vec<Win> {
    let (name, mut last, mut n) = (HSTRING::from(class), None, vec![]);
    // SAFETY: the name lives through the calls.
    unsafe {
        while let Ok(h) = FindWindowExW(None, last, &name, None) {
            if IsWindowVisible(h).as_bool() {
                n.push(Win(h.0 as Id));
            }
            last = Some(h);
        }
    }
    n
}
/// So that what is shown does not depend on the settings of this PC.
pub fn look(moves: bool) -> Look {
    Look { theme: Theme::Dark, accent: Accent([0x4c, 0x8d, 0xff]), reduced_motion: !moves, transparency: true, corners: 100 }
}
pub fn folder(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("mantel-tiling-{name}-{}", std::process::id()))
}
pub fn main_screen() -> Screen {
    Real::default().screens().into_iter().find(|s| s.area.x == 0 && s.area.y == 0).unwrap()
}
