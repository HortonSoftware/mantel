//! Pages in the browser of Windows, on a desktop that nobody sees. Each test starts a browser, so none of them runs unasked:
//!
//! `cargo test -p smooth-platform --test webview -- --ignored --exact a_hostile_page_reaches_nobody --nocapture`
//!
//! `MANTEL_WEB_OUT` names a folder for what was found: `hostile.json`, `cost.json`, and pictures of what was painted.
use serde_json::{json, Value};
use smooth_core::page::{fits, Look, MAX_HIGH, MAX_PAGE, MAX_PAGE_TAGS};
use smooth_platform::util::{hwnd, id};
use smooth_platform::webview::{Place, Told, Web, NOBODY};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::Result;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{Compositor, ContainerVisual};
use windows_numerics::{Vector2, Vector3};

// ---------------------------------------------------------------- a desktop that nobody sees

const PART: &str = "MANTEL_WEB_PART";

/// True on the hidden desktop. Called from elsewhere, it runs the test there in a process of its own, in a job that takes every browser with
/// it, and is false once that went well.
fn hidden(test: &str) -> bool {
    if std::env::var(PART).is_ok_and(|p| p == test) {
        // SAFETY: once, for the thread of the test, as the bar does it. The queue lives until the process ends.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let q = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA });
            std::mem::forget(q.unwrap());
            windows::Win32::System::Ole::OleInitialize(None).unwrap();
        }
        return true;
    }
    // SAFETY: every structure lives through its call, and the handles until the process ends.
    unsafe {
        let name = format!("mantel-web-{}-{test}", std::process::id());
        let desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
        let job = CreateJobObjectW(None, None).unwrap();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).unwrap();
        let mut desk: Vec<u16> = format!("winsta0\\{name}\0").encode_utf16().collect();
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
        std::env::set_var(PART, test);
        let made = CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, CREATE_SUSPENDED | CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS, None, None, &start, &mut p);
        std::env::remove_var(PART);
        made.unwrap();
        AssignProcessToJobObject(job, p.hProcess).unwrap();
        ResumeThread(p.hThread);
        let ended = WaitForSingleObject(p.hProcess, 600_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        let left = || {
            let mut a = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            QueryInformationJobObject(Some(job), JobObjectBasicAccountingInformation, (&raw mut a).cast(), size_of_val(&a) as u32, None).unwrap();
            a.ActiveProcesses
        };
        let t = Instant::now();
        while left() > 0 && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let stayed = left();
        let _ = TerminateJobObject(job, 1);
        let _ = CloseDesktop(desktop);
        std::thread::sleep(Duration::from_millis(100));
        let _ = std::fs::remove_dir_all(scratch(test, p.dwProcessId));
        assert!(ended == WAIT_OBJECT_0 && code == 0, "{test} failed over there");
        assert_eq!(stayed, 0, "processes that did not end by themselves");
    }
    false
}
fn scratch(test: &str, process: u32) -> PathBuf {
    std::env::temp_dir().join(format!("mantel-web-{test}-{process}"))
}
/// A folder of this test, for what the browser keeps.
fn folder(test: &str) -> PathBuf {
    let f = scratch(test, std::process::id());
    std::fs::create_dir_all(&f).unwrap();
    f
}
fn out() -> PathBuf {
    let f = std::env::var_os("MANTEL_WEB_OUT").map_or_else(|| std::env::temp_dir().join("mantel-web-out"), PathBuf::from);
    std::fs::create_dir_all(&f).unwrap();
    f
}

/// Waits as the bar does, in `GetMessageW` with a timer.
fn spin(max: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + max;
    // SAFETY: a message on the stack; the timer is ended here.
    unsafe {
        let t = SetTimer(None, 0, 10, None);
        let ok = loop {
            if done() {
                break true;
            }
            if Instant::now() >= end {
                break false;
            }
            let mut m = MSG::default();
            if GetMessageW(&mut m, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        };
        let _ = KillTimer(None, t);
        ok
    }
}

// ---------------------------------------------------------------- the place of a page

const WIDE: f32 = 528.0;
/// What can be seen at once.
const SEEN: f32 = 600.0;

/// A window that shows, one that gets the mouse, and between them a place that is clipped and moved, as the bar has it.
struct Stage {
    show: isize,
    input: isize,
    _target: DesktopWindowTarget,
    scroller: ContainerVisual,
    scale: f32,
}
impl Stage {
    fn new(scale: f32) -> Stage {
        extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            // SAFETY: what Windows does by itself.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let px = |v: f32| (v * scale).round();
        // SAFETY: windows of our own on this thread, ended with the process or in `drop`.
        unsafe {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), lpszClassName: w!("mantel-web-test"), ..Default::default() });
            let common = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
            let window = |ex| CreateWindowExW(ex, w!("mantel-web-test"), w!(""), WS_POPUP, 0, 0, px(WIDE) as i32, px(SEEN) as i32, None, None, None, None).unwrap();
            let show = window(common | WS_EX_TRANSPARENT | WS_EX_LAYERED);
            SetLayeredWindowAttributes(show, COLORREF(0), 255, LWA_ALPHA).unwrap();
            let input = window(common);
            let c = Compositor::new().unwrap();
            let target = c.cast::<ICompositorDesktopInterop>().unwrap().CreateDesktopWindowTarget(show, false).unwrap();
            let (root, scroller) = (c.CreateContainerVisual().unwrap(), c.CreateContainerVisual().unwrap());
            root.SetSize(Vector2 { X: px(WIDE), Y: px(SEEN) }).unwrap();
            root.SetClip(&c.CreateInsetClip().unwrap()).unwrap();
            root.Children().unwrap().InsertAtTop(&scroller).unwrap();
            target.SetRoot(&root).unwrap();
            for h in [show, input] {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            Stage { show: id(show), input: id(input), _target: target, scroller, scale }
        }
    }
    fn place(&self) -> Place {
        Place { window: self.input, visual: self.scroller.clone(), scale: self.scale, wide: (WIDE * self.scale).round() as i32 }
    }
    fn scroll(&self, y: f32) {
        self.scroller.SetOffset(Vector3 { X: 0.0, Y: -(y * self.scale).round(), Z: 0.0 }).unwrap();
    }
    fn shot(&self) -> Shot {
        let (w, h) = ((WIDE * self.scale).round() as i32, (SEEN * self.scale).round() as i32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        // SAFETY: the bitmap is as large as the buffer, and everything made here is given back.
        unsafe {
            let screen = GetDC(None);
            let (dc, bm) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, h));
            let was = SelectObject(dc, bm.into());
            // 2: PW_RENDERFULLCONTENT.
            assert!(PrintWindow(hwnd(self.show), dc, PRINT_WINDOW_FLAGS(2)).as_bool());
            let mut i = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            GetDIBits(dc, bm, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut i, DIB_RGB_COLORS);
            SelectObject(dc, was);
            let _ = (DeleteObject(bm.into()), DeleteDC(dc), ReleaseDC(None, screen));
        }
        Shot { w, h, px, scale: self.scale }
    }
    /// Until this colour is there. How long it took.
    fn sees(&self, x: f32, y: f32, want: [u8; 3]) -> Option<u128> {
        let t = Instant::now();
        spin(Duration::from_secs(3), || near(self.shot().at(x, y), want)).then(|| t.elapsed().as_millis())
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        // SAFETY: ours.
        unsafe {
            let _ = DestroyWindow(hwnd(self.input));
            let _ = DestroyWindow(hwnd(self.show));
        }
    }
}
struct Shot {
    w: i32,
    h: i32,
    px: Vec<u8>,
    scale: f32,
}
impl Shot {
    fn at(&self, x: f32, y: f32) -> [u8; 3] {
        let (x, y) = ((x * self.scale) as i32, (y * self.scale) as i32);
        let i = ((y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) * 4) as usize;
        [self.px[i + 2], self.px[i + 1], self.px[i]]
    }
    fn save(&self, name: &str) {
        let mut b = b"BM".to_vec();
        b.extend([54 + self.px.len() as u32, 0, 54, 40, self.w as u32, (-self.h) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        b.extend(&self.px);
        std::fs::write(out().join(format!("{name}.bmp")), b).unwrap();
    }
}
fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}

/// The bar's part, played by the test.
struct Bench {
    web: Web,
    stage: Stage,
    pictures: HashMap<String, Vec<u8>>,
    /// Asked for, and in no list.
    unknown: Vec<(u64, String)>,
    pictures_of_the_web: bool,
    /// Everything it has asked for.
    asked: BTreeSet<String>,
    looks: Vec<(u64, Look)>,
    failed: Vec<u64>,
    woken: Rc<Cell<u32>>,
}
impl Bench {
    fn new(folder: &Path, stage: Stage, arguments: &str) -> Bench {
        let woken = Rc::new(Cell::new(0));
        let w = woken.clone();
        let arguments = format!("--mute-audio {arguments}");
        let web = Web::with(folder.to_path_buf(), move || w.set(w.get() + 1), &arguments);
        Bench { web, stage, pictures: HashMap::new(), unknown: vec![], pictures_of_the_web: false, asked: BTreeSet::new(), looks: vec![], failed: vec![], woken }
    }
    fn turn(&mut self) {
        while let Some(t) = self.web.tell() {
            match t {
                Told::Look { page, look } => self.looks.push((page, look)),
                Told::Failed { page, why } => {
                    println!("page {page} failed: {why}");
                    self.failed.push(page);
                }
                Told::Picture { ask, name, .. } => {
                    self.asked.insert(name.clone());
                    match self.pictures.get(&name) {
                        Some(b) => self.web.answer(ask, Some(b)),
                        // As the module would, had it fetched them.
                        None if self.pictures_of_the_web && name.starts_with("http") => self.web.answer(ask, Some(&png(40, 30, "x"))),
                        None => self.unknown.push((ask, name)),
                    }
                }
            }
        }
    }
    fn until(&mut self, max: u64, mut done: impl FnMut(&mut Bench) -> bool) -> bool {
        spin(Duration::from_millis(max), || {
            self.turn();
            done(self)
        })
    }
    fn rest(&mut self, ms: u64) {
        self.until(ms, |_| false);
    }
    /// None: it has failed, or is not even tried.
    fn open(&mut self, html: &str) -> Option<Look> {
        let page = self.web.show(self.stage.place(), html, self.pictures_of_the_web)?;
        assert!(self.until(15_000, |b| b.failed.contains(&page) || b.looks.iter().any(|l| l.0 == page)), "neither shown nor failed");
        self.looks.iter().find(|l| l.0 == page).map(|l| l.1.clone())
    }
    fn core(&self) -> ICoreWebView2 {
        self.web.inside().expect("a view").2
    }
    fn end(self) {
        self.web.end();
    }
}

fn js(core: &ICoreWebView2, code: &str) -> Value {
    let got = Rc::new(RefCell::new(None));
    let to = got.clone();
    // SAFETY: the text lives through the call.
    unsafe {
        let done = ExecuteScriptCompletedHandler::create(Box::new(move |r, s| {
            *to.borrow_mut() = Some(r.map(|_| s));
            Ok(())
        }));
        core.ExecuteScript(&HSTRING::from(code), &done).unwrap();
    }
    spin(Duration::from_secs(5), || got.borrow().is_some());
    let r = got.borrow_mut().take();
    serde_json::from_str(&r.expect("an answer").unwrap_or_default()).unwrap_or(Value::Null)
}
fn devtools(core: &ICoreWebView2, method: &str, input: Value) {
    let got = Rc::new(Cell::new(false));
    let to = got.clone();
    // SAFETY: the texts live through the call.
    unsafe {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, _| {
            to.set(true);
            Ok(())
        }));
        core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(input.to_string()), &done).unwrap();
    }
    spin(Duration::from_secs(5), || got.get());
}
/// A click that only the page knows of. The bar never sends one: this is for the walls behind that.
fn click(core: &ICoreWebView2) {
    let at = js(
        core,
        "(()=>{const e=Document.prototype.querySelector.call(document,'#c');if(!e)return null;const r=e.getBoundingClientRect();return r.width?[r.x+Math.min(r.width/2,40),r.y+r.height/2]:[25,25]})()",
    );
    let (Some(x), Some(y)) = (at[0].as_f64(), at[1].as_f64()) else { return };
    for (kind, button) in [("mouseMoved", "none"), ("mousePressed", "left"), ("mouseReleased", "left")] {
        devtools(core, "Input.dispatchMouseEvent", json!({ "type": kind, "x": x, "y": y, "button": button, "clickCount": 1 }));
    }
}
fn word(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut p = PWSTR::null();
    get(&mut p).map(|_| smooth_platform::util::take(p)).unwrap_or_default()
}

// ---------------------------------------------------------------- mails

struct Case {
    name: String,
    html: String,
    clicks: bool,
}
/// All hostile mails. Each has a name of its own on the internet, `<case>.track.example`, so that whoever is reached says who it was.
fn hostile() -> Vec<Case> {
    let mut all = vec![];
    for file in [include_str!("mails/loads.html"), include_str!("mails/scripts.html"), include_str!("mails/leaves.html"), include_str!("mails/broken.html")] {
        for part in file.split("<!--== ").skip(1) {
            let (name, html) = part.split_once(" ==-->").unwrap();
            all.push((name.to_string(), html.trim_end().to_string()));
        }
    }
    let inner = "<iframe src=\"http://HOST/a.html\"></iframe><img src=\"http://HOST/b\"><link rel=stylesheet href=\"http://HOST/c.css\">";
    all.push(("very-deep".into(), format!("{}{inner}", "<div>".repeat(59_000))));
    all.push(("very-deep-tables".into(), format!("{}{inner}", "<table><tr><td>".repeat(19_000))));
    all.push(("deep-tables".into(), format!("{}{inner}", "<table><tr><td>".repeat(2_000))));
    all.push(("very-deep-in-svg".into(), format!("<svg>{}</svg>{inner}", "<g>".repeat(50_000))));
    all.push(("very-deep-formatting".into(), format!("{}{inner}", "<b><i><font size=1><p>".repeat(3_000))));
    all.push(("huge-table".into(), format!("<table>{}</table>{inner}", "<tr><td>a<td>b<td>c<td>d<td>e".repeat(9_800))));
    all.push(("huge-spans".into(), format!("<table>{}</table>{inner}", "<tr><td colspan=1000 rowspan=65534>a<td colspan=1000>b".repeat(200))));
    all.push(("huge-grid".into(), format!("<div style='display:grid;grid-template:repeat(9999,1px)/repeat(9999,1px)'><p style='grid-area:9999/9999'>a</p></div>{inner}")));
    all.push(("very-wide-and-tall".into(), format!("<div style='width:9999999px;height:33000000px;background:red'>a</div>{inner}")));
    all.push(("very-many-links".into(), format!("{}{inner}", "<a href='https://harbour.example/'>a</a> ".repeat(29_000))));
    all.push(("very-many-pictures".into(), format!("{}{inner}", (0..3_000).map(|i| format!("<img src='http://HOST/{i}'><img src='cid:{i}'>")).collect::<String>())));
    all.push(("very-long-attribute".into(), format!("<p title=\"{}\">a</p>{inner}", "<iframe src=http://HOST/d.html>".repeat(30_000))));
    // With words at its end: one that has nothing to see is taken away before it has tried everything.
    all.iter_mut().for_each(|c| c.1 += "<p>The words of this mail");
    let named: BTreeSet<&str> = all.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(named.len(), all.len(), "each name once");
    let all: Vec<Case> = all
        .iter()
        .map(|(name, html)| Case { clicks: html.contains("id=c"), html: html.replace("HOST", &format!("{name}.track.example")).replace("CASE", name).replace("NUL", "\0"), name: name.clone() })
        .collect();
    // One that is too large would never get to the browser.
    assert!(all.iter().all(|c| fits(&c.html)));
    all
}

/// A picture of black and white dots. It is not packed, so everybody can write one: an eighth of a byte for each dot here, four in the browser.
fn png(w: u32, h: u32, note: &str) -> Vec<u8> {
    let crc = |b: &[u8]| !b.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
    let line = w.div_ceil(8) as usize + 1;
    let raw: Vec<u8> = (0..h).flat_map(|y| std::iter::once(0).chain((1..line as u32).map(move |x| if note.is_empty() { (x * 31 + y * 17) as u8 } else { 0 }))).collect();
    let mut z = vec![0x78, 1];
    for (i, c) in raw.chunks(65_535).enumerate() {
        z.push((i + 1 == raw.len().div_ceil(65_535)) as u8);
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| ((a + *v as u32) % 65_521, (b + (a + *v as u32) % 65_521) % 65_521));
    z.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let size = [w.to_be_bytes().as_slice(), &h.to_be_bytes(), &[1, 0, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", size), (b"tEXt", format!("Comment\0{note}").into_bytes()), (b"IDAT", z), (b"IEND", vec![])] {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [kind.as_slice(), &data].concat();
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    out
}

// ---------------------------------------------------------------- the internet, all of it on this computer

/// Every name leads here. It writes down who was asked for.
struct Net {
    port: u16,
    hits: Arc<Mutex<Vec<String>>>,
}
impl Net {
    fn new() -> Net {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let net = Net { port: l.local_addr().unwrap().port(), hits: Default::default() };
        let hits = net.hits.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let hits = hits.clone();
                std::thread::spawn(move || {
                    let said = Net::one(c);
                    hits.lock().unwrap().push(said);
                });
            }
        });
        net
    }
    fn one(mut c: TcpStream) -> String {
        let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
        let (mut b, mut part) = (vec![], [0u8; 4096]);
        loop {
            let n = c.read(&mut part).unwrap_or(0);
            b.extend(&part[..n]);
            let whole = if b.first() == Some(&0x16) { b.len() >= 5 && b.len() >= 5 + u16::from_be_bytes([b[3], b[4]]) as usize } else { b.windows(4).any(|w| w == b"\r\n\r\n") };
            if n == 0 || whole {
                break;
            }
        }
        match b.first() {
            None => return "a connection without a word".into(),
            Some(0x16) => return format!("https://{}", server_name(&b).unwrap_or("?".into())),
            _ => {}
        }
        let text = String::from_utf8_lossy(&b).into_owned();
        let path = text.split(' ').nth(1).unwrap_or("?").to_string();
        let host = text.lines().find_map(|l| l.split_once(": ").filter(|h| h.0.eq_ignore_ascii_case("host"))).map_or("?", |h| h.1).to_string();
        let end = path.rsplit('.').next().unwrap_or("");
        let (code, kind, body, more) = match end {
            _ if path == "/redirect" => ("302 Found", "text/plain", vec![], format!("Location: http://second.{host}/a\r\n")),
            _ if path == "/redirect-local" => ("302 Found", "text/plain", vec![], "Location: http://192.168.1.1/img-redirect-local\r\n".into()),
            _ if path == "/auth" => ("401 Unauthorized", "text/plain", vec![], "WWW-Authenticate: Basic realm=\"Mail\"\r\n".into()),
            "css" => ("200 OK", "text/css", format!("body{{background:url(http://{host}/inside)}}").into_bytes(), String::new()),
            "js" => ("200 OK", "text/javascript", b"document.documentElement.dataset.ran=1".to_vec(), String::new()),
            "html" => ("200 OK", "text/html", b"<img src=/inside>".to_vec(), String::new()),
            "zip" => ("200 OK", "application/zip", b"PK".to_vec(), "Content-Disposition: attachment; filename=tide.zip\r\n".into()),
            "svg" => ("200 OK", "image/svg+xml", b"<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'><rect id='a' width='20' height='20'/></svg>".to_vec(), String::new()),
            _ => ("200 OK", "image/png", png(40, 30, "x"), String::new()),
        };
        let _ = c.write_all(format!("HTTP/1.1 {code}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n{more}\r\n", body.len()).as_bytes());
        let _ = c.write_all(&body);
        format!("http://{host}{path}")
    }
    fn arguments(&self, log: &Path) -> String {
        format!("--ignore-certificate-errors --host-resolver-rules=\"MAP * 127.0.0.1:{}\" --log-net-log=\"{}\"", self.port, log.display())
    }
    fn hits(&self) -> Vec<String> {
        self.hits.lock().unwrap().clone()
    }
}
/// Which name a sealed conversation begins with.
fn server_name(b: &[u8]) -> Option<String> {
    let two = |i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize);
    let mut i = 43;
    i += 1 + *b.get(i)? as usize;
    i += 2 + two(i)?;
    i += 1 + *b.get(i)? as usize;
    let end = i + 2 + two(i)?;
    i += 2;
    while i + 4 <= end {
        if two(i)? == 0 {
            return Some(String::from_utf8_lossy(b.get(i + 9..i + 9 + two(i + 7)?)?).into_owned());
        }
        i += 4 + two(i + 2)?;
    }
    None
}

/// What the browser itself wrote down.
#[derive(Default)]
struct Log {
    /// Addresses it wanted to load, or to have a connection ready for. Not yet that it got anywhere.
    wanted: BTreeSet<String>,
    looked_up: BTreeSet<String>,
    connected: BTreeSet<String>,
    /// It only asks Windows whether there is a way to such an address. Nothing is sent for that.
    way_asked_for: BTreeSet<String>,
    /// How often anything was sent, over whatever connection.
    sent: usize,
}
impl Log {
    fn json(&self) -> Value {
        json!({ "wanted": self.wanted, "looked up": self.looked_up, "connected": self.connected, "way asked for": self.way_asked_for, "sent": self.sent })
    }
}
fn net_log(file: &Path) -> Log {
    let text = std::fs::read_to_string(file).expect("the browser wrote what it did");
    // One that was ended hard lacks its end.
    let log: Value = serde_json::from_str(&text).or_else(|_| serde_json::from_str(&format!("{}]}}", text.trim_end().trim_end_matches(',')))).expect("a list of what it did");
    let kinds: HashMap<i64, &str> = log["constants"]["logEventTypes"].as_object().unwrap().iter().map(|(k, v)| (v.as_i64().unwrap(), k.as_str())).collect();
    for known in ["SOCKET_BYTES_SENT", "UDP_BYTES_SENT", "TCP_CONNECT", "UDP_CONNECT", "HTTP_STREAM_JOB_CONTROLLER"] {
        assert!(kinds.values().any(|k| *k == known), "{known} has another name now");
    }
    let mut found = Log::default();
    let events = log["events"].as_array().unwrap();
    assert!(events.len() > 50, "it did write");
    for e in events {
        let kind = kinds.get(&e["type"].as_i64().unwrap_or(-1)).copied().unwrap_or("");
        let p = &e["params"];
        let add = |to: &mut BTreeSet<String>, v: &Value| {
            if let Some(v) = v.as_str().filter(|v| !v.is_empty()) {
                to.insert(v.chars().take(200).collect());
            }
        };
        if kind.starts_with("HOST_RESOLVER") {
            add(&mut found.looked_up, &p["host"]);
        }
        if kind.starts_with("URL_REQUEST") || kind.contains("STREAM_JOB") || kind.contains("PRECONNECT") {
            add(&mut found.wanted, &p["url"]);
        }
        if kind.starts_with("TCP_CONNECT") {
            add(&mut found.connected, &p["address"]);
            for a in p["address_list"].as_array().into_iter().flatten() {
                add(&mut found.connected, a);
            }
        }
        if kind.starts_with("UDP_CONNECT") {
            add(&mut found.way_asked_for, &p["address"]);
        }
        found.sent += kind.ends_with("BYTES_SENT") as usize;
    }
    found
}

/// The browser processes below us, and theirs.
fn family() -> Vec<u32> {
    let mut all = vec![];
    // SAFETY: the structure has its size.
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more {
            all.push((e.th32ProcessID, e.th32ParentProcessID, smooth_platform::util::text(&e.szExeFile)));
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    let mut mine = vec![std::process::id()];
    let mut i = 0;
    while i < mine.len() {
        let p = mine[i];
        mine.extend(all.iter().filter(|a| a.1 == p && a.2.eq_ignore_ascii_case("msedgewebview2.exe")).map(|a| a.0));
        i += 1;
    }
    mine.remove(0);
    mine
}
/// Who the browser is connected to right now, as Windows sees it.
fn connections(of: &[u32]) -> Vec<String> {
    let mut found = vec![];
    let table = |family: u32| {
        let mut b = vec![0u32; 1 << 16];
        let mut n = (b.len() * 4) as u32;
        // SAFETY: the buffer is as large as said.
        let r = unsafe { GetExtendedTcpTable(Some(b.as_mut_ptr().cast()), &mut n, false, family, TCP_TABLE_OWNER_PID_ALL, 0) };
        assert_eq!(r, 0);
        b
    };
    let four = table(2);
    // SAFETY: Windows filled the table, and says how many rows it has.
    let rows = unsafe { std::slice::from_raw_parts(four.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(), four[0] as usize) };
    for r in rows.iter().filter(|r| of.contains(&r.dwOwningPid) && r.dwRemoteAddr != 0) {
        found.push(format!("{}:{}", Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes()), u16::from_be(r.dwRemotePort as u16)));
    }
    let six = table(23);
    // SAFETY: as above.
    let rows = unsafe { std::slice::from_raw_parts(six.as_ptr().add(1).cast::<MIB_TCP6ROW_OWNER_PID>(), six[0] as usize) };
    for r in rows.iter().filter(|r| of.contains(&r.dwOwningPid) && r.ucRemoteAddr != [0; 16]) {
        found.push(format!("[{}]:{}", std::net::Ipv6Addr::from(r.ucRemoteAddr), u16::from_be(r.dwRemotePort as u16)));
    }
    found
}
/// Looks all the time on a thread of its own, and keeps what `look` makes of the browser's processes.
struct Watch<T> {
    on: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<T>,
}
impl<T: Default + Send + 'static> Watch<T> {
    fn new(look: impl Fn(&[u32], &mut T) + Send + 'static) -> Watch<T> {
        let on = Arc::new(AtomicBool::new(true));
        let go = on.clone();
        let thread = std::thread::spawn(move || {
            let mut kept = T::default();
            while go.load(SeqCst) {
                let them = family();
                for _ in 0..10 {
                    look(&them, &mut kept);
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            kept
        });
        Watch { on, thread }
    }
    fn end(self) -> T {
        self.on.store(false, SeqCst);
        self.thread.join().unwrap()
    }
}

/// Two that count as visible and are not: the one the browser makes for every view of this kind, which has no picture of its own and lets
/// every click through (see `the_page_never_has_the_focus`), and those Windows puts on each desktop.
fn paper(h: HWND) -> bool {
    let (mut b, mut process) = ([0u16; 128], 0);
    // SAFETY: the buffers live through their calls.
    let (class, style) = unsafe {
        let n = GetClassNameW(h, &mut b);
        GetWindowThreadProcessId(h, Some(&mut process));
        (String::from_utf16_lossy(&b[..n as usize]), WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32))
    };
    let bare = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP;
    class.starts_with("UAC") || class == "Chrome_WidgetWin_1" && style.contains(bare) && family().contains(&process)
}
/// Windows that can be seen on this desktop, but for ours.
fn windows_seen(ours: &[isize]) -> Vec<String> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: the list lives through the walk.
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    // SAFETY: as above, and the buffer lives through its call.
    unsafe {
        let _ = EnumDesktopWindows(None, Some(each), LPARAM(&raw mut all as isize));
        all.into_iter()
            .filter(|h| IsWindowVisible(*h).as_bool() && !ours.contains(&id(*h)) && !paper(*h))
            .map(|h| {
                let (mut b, mut r, mut process) = ([0u16; 128], RECT::default(), 0);
                let n = GetClassNameW(h, &mut b);
                let _ = GetWindowRect(h, &mut r);
                GetWindowThreadProcessId(h, Some(&mut process));
                format!("{} {:?} of {process} ({})", String::from_utf16_lossy(&b[..n as usize]), (r.left, r.top, r.right, r.bottom), family().contains(&process))
            })
            .collect()
    }
}

/// The same mails in a browser as it comes, with nothing of ours around it. Shows that the net sees whoever gets out.
fn bare(folder: &Path, arguments: &str, stage: &Stage, cases: &[Case]) -> Vec<String> {
    let mut unloaded = vec![];
    // SAFETY: COM calls on this thread; every text lives through its call.
    unsafe {
        let o = CoreWebView2EnvironmentOptions::default();
        o.set_additional_browser_arguments(format!("--mute-audio --disable-features=CalculateNativeWinOcclusion {arguments}"));
        let o: ICoreWebView2EnvironmentOptions = o.into();
        let env = Rc::new(RefCell::new(None));
        let to = env.clone();
        let done = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |_, e| {
            *to.borrow_mut() = e;
            Ok(())
        }));
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(folder.as_os_str()), &o, &done).unwrap();
        assert!(spin(Duration::from_secs(20), || env.borrow().is_some()));
        let env: ICoreWebView2Environment = env.borrow_mut().take().unwrap();
        let ctrl = bare_view(&env, stage);
        let core = ctrl.CoreWebView2().unwrap();
        let (mut token, loaded) = (0, Rc::new(Cell::new(0)));
        let n = loaded.clone();
        let done = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            n.set(n.get() + 1);
            Ok(())
        }));
        core.add_NavigationCompleted(&done, &mut token).unwrap();
        for c in cases {
            let was = loaded.get();
            if core.NavigateToString(&HSTRING::from(c.html.replace('\0', ""))).is_err() || !spin(Duration::from_secs(4), || loaded.get() > was) {
                unloaded.push(c.name.clone());
            }
            // This one would ask for a file.
            if c.clicks && c.name != "file-field" {
                click(&core);
            }
            spin(Duration::from_millis(250), || false);
        }
        ctrl.Close().unwrap();
    }
    assert!(spin(Duration::from_secs(10), || family().is_empty()));
    unloaded
}
/// A view with nothing of ours in it, but for what would start other programs or wait for a person.
fn bare_view(env: &ICoreWebView2Environment, stage: &Stage) -> ICoreWebView2Controller {
    // SAFETY: as above.
    unsafe {
        let got = Rc::new(RefCell::new(None));
        let to = got.clone();
        let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |_, c| {
            *to.borrow_mut() = c;
            Ok(())
        }));
        env.CreateCoreWebView2Controller(hwnd(stage.input), &done).unwrap();
        assert!(spin(Duration::from_secs(20), || got.borrow().is_some()));
        let ctrl: ICoreWebView2Controller = got.borrow_mut().take().unwrap();
        ctrl.SetBounds(RECT { left: 0, top: 0, right: WIDE as i32, bottom: SEEN as i32 }).unwrap();
        ctrl.SetIsVisible(true).unwrap();
        let core = ctrl.CoreWebView2().unwrap();
        core.Settings().unwrap().SetAreDefaultScriptDialogsEnabled(false).unwrap();
        let mut token = 0;
        let none = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, a| a.unwrap().SetCancel(true)));
        core.cast::<ICoreWebView2_18>().unwrap().add_LaunchingExternalUriScheme(&none, &mut token).unwrap();
        let none = DownloadStartingEventHandler::create(Box::new(|_, a| a.unwrap().SetCancel(true)));
        core.cast::<ICoreWebView2_4>().unwrap().add_DownloadStarting(&none, &mut token).unwrap();
        let none = NewWindowRequestedEventHandler::create(Box::new(|_, a| a.unwrap().SetHandled(true)));
        core.add_NewWindowRequested(&none, &mut token).unwrap();
        let none = PermissionRequestedEventHandler::create(Box::new(|_, a| a.unwrap().SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)));
        core.add_PermissionRequested(&none, &mut token).unwrap();
        ctrl
    }
}

/// The name our pages have. The browser gets a connection ready for it before it asks us for the page. It is the same for every mail, and
/// nobody can own it.
fn of_ours(address: &str) -> bool {
    address == "https://mail.invalid" || address.starts_with("https://mail.invalid/")
}
/// Names that Edge asks for by itself when it starts. Everything else is somebody's.
fn of_edge(address: &str) -> bool {
    let name = address.split_once("://").map_or(address, |a| a.1);
    let name = name.split(['/', ':']).next().unwrap_or("");
    name == "wpad" || ["skype.com", "microsoft.com", "msedge.net", "msn.com", "bing.com", "windows.com"].iter().any(|d| name.strip_suffix(d).is_some_and(|n| n.is_empty() || n.ends_with('.')))
}

// ---------------------------------------------------------------- the tests

/// The one that decides whether pages may be shown at all.
#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn a_hostile_page_reaches_nobody() {
    if !hidden("a_hostile_page_reaches_nobody") {
        return;
    }
    let (dir, cases) = (folder("a_hostile_page_reaches_nobody"), hostile());
    let mut said = json!({ "mails": cases.len(), "runs": {} });

    // Without our walls. A test in which nobody gets out here would prove nothing below.
    let (net, log) = (Net::new(), dir.join("bare-log.json"));
    let stage = Stage::new(1.0);
    let unloaded = bare(&dir.join("bare"), &net.arguments(&log), &stage, &cases);
    let hits = net.hits();
    let who = |hits: &[String]| -> BTreeSet<String> {
        cases
            .iter()
            .filter(|c| hits.iter().any(|h| h.contains(&format!("//{}.track", c.name)) || h.contains(&format!(".{}.track", c.name)) || h.ends_with(&format!("/{}", c.name))))
            .map(|c| c.name.clone())
            .collect()
    };
    let out_there = who(&hits);
    let silent: Vec<&String> = cases.iter().map(|c| &c.name).filter(|n| !out_there.contains(*n)).collect();
    said["runs"]["without our walls"] = json!({ "reached": hits.len(), "mails that got out": out_there.len(), "mails that did not": silent, "not loaded": unloaded, "browser": net_log(&log).json() });
    println!("without our walls: {} of {} mails got out, {} times; not: {silent:?}", out_there.len(), cases.len(), hits.len());
    drop(stage);

    // Our walls, but the browser could find everybody: with the mails as they are, with pictures of the web switched on, and as if a click
    // got through to them. Then as it is shipped, where it finds nobody, also with those clicks.
    let mut reached = vec![];
    let mut by_click = vec![];
    let mut odd: Vec<String> = vec![];
    let mut few: Vec<String> = vec![];
    for (run, shipped, clicked, web) in [
        ("our walls alone", false, false, false),
        ("our walls alone, with pictures of the web", false, false, true),
        ("our walls alone, if a click got through", false, true, false),
        ("as shipped, if a click got through", true, true, false),
        ("as shipped, with pictures of the web, if a click got through", true, true, true),
    ] {
        let (net, log) = (Net::new(), dir.join(format!("log-{shipped}-{clicked}-{web}.json")));
        let arguments = if shipped { format!("{NOBODY} --log-net-log=\"{}\"", log.display()) } else { net.arguments(&log) };
        let mut b = Bench::new(&dir.join(format!("web-{shipped}-{clicked}-{web}")), Stage::new(1.0), &arguments);
        b.pictures_of_the_web = web;
        let watch: Watch<BTreeSet<String>> = Watch::new(|them, all: &mut BTreeSet<String>| all.extend(connections(them)));
        let (mut failed, mut slowest) = (vec![], (0, String::new()));
        let ours = [b.stage.show, b.stage.input];
        // The second run is only about clicks.
        let cases: Vec<&Case> = cases.iter().filter(|c| c.clicks || !clicked || shipped).collect();
        for c in &cases {
            let t = Instant::now();
            let shown = b.open(&c.html);
            let ms = t.elapsed().as_millis();
            if ms > slowest.0 {
                slowest = (ms, c.name.clone());
            }
            if shown.is_none() {
                failed.push(c.name.clone());
                // The next one is shown all the same.
                assert!(b.open("<p>a").is_some(), "after {}", c.name);
                continue;
            }
            if c.clicks && !matches!(c.name.as_str(), "select" | "file-field") {
                if clicked {
                    js(&b.core(), "Document.prototype.querySelector.call(document,'body').inert=false");
                }
                click(&b.core());
            }
            b.rest(250);
            assert_ne!(js(&b.core(), "Document.prototype.querySelector.call(document,':root').getAttribute('data-ran')"), json!("1"), "{} ran a script", c.name);
            let seen = windows_seen(&ours);
            assert!(seen.is_empty(), "{} opened a window: {seen:?}", c.name);
        }
        // Late ones.
        b.rest(3000);
        let hits = net.hits();
        // In the same browser, with nothing around it: whoever wants to get out is seen.
        if !shipped {
            let view = bare_view(&b.web.inside().unwrap().0, &b.stage);
            // SAFETY: as above.
            unsafe { view.CoreWebView2().unwrap().NavigateToString(w!("<img src='http://seen.example/a'>")).unwrap() };
            assert!(spin(Duration::from_secs(5), || net.hits().iter().any(|h| h == "http://seen.example/a")), "the net does not work");
            // SAFETY: as above.
            unsafe { view.Close().unwrap() };
        }
        // SAFETY: as above.
        let version = word(|p| unsafe { b.web.inside().unwrap().0.BrowserVersionString(p) });
        let connected = watch.end();
        // Whom the bar was asked about: nobody on the web unless that is on, and never anybody at home.
        let asked: Vec<String> = b.asked.iter().filter(|n| n.starts_with("http") && !of_ours(n)).cloned().collect();
        b.end();
        assert!(family().is_empty());
        let mut browser = net_log(&log);
        browser.wanted.retain(|a| !a.contains("seen.example"));
        let strange = |a: &&String| !of_edge(a) && !of_ours(a);
        let others: Vec<String> = hits.iter().filter(strange).cloned().collect();
        let wanted: Vec<String> = browser.wanted.iter().filter(strange).cloned().collect();
        let ours = hits.iter().filter(|h| of_ours(h)).count();
        println!(
            "{run}, runtime {version}: {} mails, {} failed {failed:?}, slowest {slowest:?}; the net saw {others:?}, our own name {ours} times; wanted {wanted:?}; sent {}; connected to {connected:?}",
            cases.len(),
            failed.len(),
            browser.sent
        );
        few.extend((failed.len() > 12).then(|| format!("{run}: {} failed", failed.len())));
        said["runtime"] = json!(version);
        said["runs"][run] = json!({
            "mails": cases.iter().map(|c| &c.name).collect::<Vec<_>>(), "shown as text instead": failed, "slowest": [slowest.1, slowest.0 as u64],
            "the net saw": others, "the net saw our own name": ours, "the net saw of Edge": hits.iter().filter(|h| of_edge(h)).collect::<BTreeSet<_>>(),
            "wanted, not of Edge": wanted, "pictures the bar was asked for": asked, "connections": connected, "browser": browser.json(),
        });
        let home = asked.iter().any(|a| a.contains("192.168.") || a.contains("127.0.0.1") || a.contains("[::1]") || a.contains(".local"));
        odd.extend((home || if web { asked.len() < 50 } else { !asked.is_empty() }).then(|| format!("{run}: {asked:?}")));
        if shipped {
            // Here the names it wants led nowhere: nothing looked up, no connection, nothing sent.
            reached.extend(browser.looked_up.iter().filter(|a| !a.ends_with("~notfound")).cloned());
            reached.extend(browser.connected.iter().chain(&connected).cloned());
            reached.extend((browser.sent > 0).then(|| format!("sent {} times", browser.sent)));
        } else if clicked {
            by_click = others;
            assert!(browser.sent > 0);
        } else {
            reached.extend(others.into_iter().chain(wanted));
            assert!(browser.sent > 0, "the log shows what is sent");
        }
    }
    said["reached"] = json!(reached);
    // Written down before anything is judged.
    std::fs::write(out().join("hostile.json"), serde_json::to_string_pretty(&said).unwrap()).unwrap();
    assert!(few.is_empty(), "most have to be shown, or this proves little: {few:?}");
    assert!(out_there.len() > cases.len() / 2, "the net has to see most of them without our walls");
    assert!(reached.is_empty(), "{reached:?}");
    assert!(odd.is_empty(), "asked the bar for the wrong pictures: {odd:?}");
    // What `NOBODY` is needed for: a click makes the browser connect to whoever the link leads to, before it asks us. Not a word is said, but
    // they are connected to.
    assert!(by_click.iter().all(|h| h == "a connection without a word"), "{by_click:?}");
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn a_page_runs_no_script() {
    if !hidden("a_page_runs_no_script") {
        return;
    }
    let dir = folder("a_page_runs_no_script");
    let mut b = Bench::new(&dir.join("web"), Stage::new(1.0), NOBODY);
    let mark = "document.documentElement.dataset.ran=1";
    let html = format!(
        "<html onclick=\"{mark}\"><body onload=\"{mark}\"><script>{mark}</script><script type=module>{mark}</script><img src=x: onerror=\"{mark}\"><svg onload=\"{mark}\"><script>{mark}</script></svg>
        <input autofocus onfocus=\"{mark}\"><details open ontoggle=\"{mark}\">a</details><a id=c href=\"javascript:{mark}\">open</a><noscript><p id=none>No script here</p></noscript>"
    );
    b.open(&html).expect("shown");
    b.rest(300);
    click(&b.core());
    b.rest(300);
    let state = js(&b.core(), "[document.documentElement.dataset.ran||'never',!!document.getElementById('none')]");
    assert_eq!(state, json!(["never", true]));
    // Also with the first wall down: the page itself forbids it.
    // SAFETY: a call on the thread that made everything.
    unsafe { b.core().Settings().unwrap().SetIsScriptEnabled(true).unwrap() };
    b.open(&html).expect("shown");
    b.rest(300);
    click(&b.core());
    b.rest(300);
    assert_eq!(js(&b.core(), "document.documentElement.dataset.ran||'never'"), json!("never"), "only by what the page is sent with");
    b.end();
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn a_page_goes_nowhere() {
    if !hidden("a_page_goes_nowhere") {
        return;
    }
    let dir = folder("a_page_goes_nowhere");
    let mut b = Bench::new(&dir.join("web"), Stage::new(1.0), NOBODY);
    b.open("<p>a").unwrap();
    let tried: Rc<RefCell<Vec<(String, bool)>>> = Default::default();
    // They are asked after ours, so they see what ours have decided.
    // SAFETY: COM calls on the thread that made everything.
    unsafe {
        let (core, mut token) = (b.core(), 0);
        let stopped = |get: &dyn Fn(*mut BOOL) -> Result<()>| {
            let mut v = BOOL(0);
            get(&mut v).unwrap();
            v.as_bool()
        };
        let t = tried.clone();
        let see = NavigationStartingEventHandler::create(Box::new(move |_, a| {
            let a = a.unwrap();
            t.borrow_mut().push((format!("goes to {}", word(|p| a.Uri(p))), stopped(&|v| a.Cancel(v))));
            Ok(())
        }));
        core.add_NavigationStarting(&see, &mut token).unwrap();
        let t = tried.clone();
        let see = NewWindowRequestedEventHandler::create(Box::new(move |_, a| {
            let a = a.unwrap();
            t.borrow_mut().push((format!("opens {}", word(|p| a.Uri(p))), stopped(&|v| a.Handled(v)) && a.NewWindow().is_err()));
            Ok(())
        }));
        core.add_NewWindowRequested(&see, &mut token).unwrap();
        let t = tried.clone();
        let see = DownloadStartingEventHandler::create(Box::new(move |_, a| {
            let a = a.unwrap();
            t.borrow_mut().push(("keeps a file".into(), stopped(&|v| a.Cancel(v)) && stopped(&|v| a.Handled(v))));
            Ok(())
        }));
        core.cast::<ICoreWebView2_4>().unwrap().add_DownloadStarting(&see, &mut token).unwrap();
        let t = tried.clone();
        let see = LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, a| {
            let a = a.unwrap();
            t.borrow_mut().push((format!("starts {}", word(|p| a.Uri(p))), stopped(&|v| a.Cancel(v))));
            Ok(())
        }));
        core.cast::<ICoreWebView2_18>().unwrap().add_LaunchingExternalUriScheme(&see, &mut token).unwrap();
        let t = tried.clone();
        let see = FrameCreatedEventHandler::create(Box::new(move |_, _| {
            t.borrow_mut().push(("has a frame".into(), false));
            Ok(())
        }));
        core.cast::<ICoreWebView2_4>().unwrap().add_FrameCreated(&see, &mut token).unwrap();
    }
    let ours = [b.stage.show, b.stage.input];
    let mut all = 0;
    for c in hostile().iter().filter(|c| c.clicks || c.name.starts_with("refresh") || c.name.starts_with("frame")) {
        let page = b.web.show(b.stage.place(), &c.html, false).unwrap();
        assert!(b.until(15_000, |b| b.looks.iter().any(|l| l.0 == page)), "{}", c.name);
        click(&b.core());
        b.rest(200);
        let mine = format!("goes to https://mail.invalid/{page}");
        assert_eq!(tried.take(), [(mine, false)], "{}: a click does nothing", c.name);
        // Now as if the page took clicks. These two would open a list of the browser or ask for a file.
        if !matches!(c.name.as_str(), "select" | "file-field") {
            js(&b.core(), "Document.prototype.querySelector.call(document,'body').inert=false");
            click(&b.core());
            b.rest(250);
        }
        let tried = tried.take();
        println!("{}: {tried:?}", c.name);
        assert!(tried.iter().all(|t| t.1), "{}: {tried:?}", c.name);
        all += tried.len();
        // SAFETY: as above.
        let at = word(|p| unsafe { b.core().Source(p) });
        assert_eq!(at.split('#').next().unwrap(), format!("https://mail.invalid/{page}"), "{}", c.name);
        assert!(windows_seen(&ours).is_empty(), "{} {:?}", c.name, windows_seen(&ours));
    }
    assert!(all > 5, "the clicks have done something: {all}");
    // By a way of its own, and the same address again.
    for script in ["location.href='https://harbour.example/'", "location.reload()", "open('https://harbour.example/')"] {
        js(&b.core(), script);
        b.rest(200);
        let tried = tried.take();
        assert!(tried.iter().all(|t| t.1), "{script}: {tried:?}");
    }
    b.end();
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn every_setting_is_off() {
    if !hidden("every_setting_is_off") {
        return;
    }
    let dir = folder("every_setting_is_off");
    let mut b = Bench::new(&dir.join("web"), Stage::new(1.0), NOBODY);
    b.open("<p>a").unwrap();
    let (_, ctrl, core) = b.web.inside().unwrap();
    // SAFETY: COM calls on the thread that made everything.
    unsafe {
        let s: ICoreWebView2Settings9 = core.Settings().unwrap().cast().unwrap();
        let is = |get: &dyn Fn(*mut BOOL) -> Result<()>| {
            let mut v = BOOL(1);
            get(&mut v).unwrap();
            v.as_bool()
        };
        for (what, on) in [
            ("scripts", is(&|v| s.IsScriptEnabled(v))),
            ("messages", is(&|v| s.IsWebMessageEnabled(v))),
            ("host objects", is(&|v| s.AreHostObjectsAllowed(v))),
            ("dialogs", is(&|v| s.AreDefaultScriptDialogsEnabled(v))),
            ("menus", is(&|v| s.AreDefaultContextMenusEnabled(v))),
            ("developer tools", is(&|v| s.AreDevToolsEnabled(v))),
            ("status bar", is(&|v| s.IsStatusBarEnabled(v))),
            ("zoom", is(&|v| s.IsZoomControlEnabled(v))),
            ("error pages", is(&|v| s.IsBuiltInErrorPageEnabled(v))),
            ("keys", is(&|v| s.AreBrowserAcceleratorKeysEnabled(v))),
            ("autofill", is(&|v| s.IsGeneralAutofillEnabled(v))),
            ("passwords", is(&|v| s.IsPasswordAutosaveEnabled(v))),
            ("pinching", is(&|v| s.IsPinchZoomEnabled(v))),
            ("swiping", is(&|v| s.IsSwipeNavigationEnabled(v))),
            ("dragging the window", is(&|v| s.IsNonClientRegionSupportEnabled(v))),
            ("asking about addresses", is(&|v| s.IsReputationCheckingRequired(v))),
            ("dropping", is(&|v| ctrl.cast::<ICoreWebView2Controller4>().unwrap().AllowExternalDrop(v))),
        ] {
            assert!(!on, "{what}");
        }
        assert!(is(&|v| core.cast::<ICoreWebView2_8>().unwrap().IsMuted(v)));
        let profile = core.cast::<ICoreWebView2_13>().unwrap().Profile().unwrap();
        assert!(is(&|v| profile.IsInPrivateModeEnabled(v)));
    }
    b.end();
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn the_page_never_has_the_focus() {
    if !hidden("the_page_never_has_the_focus") {
        return;
    }
    let dir = folder("the_page_never_has_the_focus");
    let mut b = Bench::new(&dir.join("web"), Stage::new(1.0), NOBODY);
    // SAFETY: a window of ours on a desktop that nobody sees; it takes the keyboard there.
    let other = unsafe {
        let h = CreateWindowExW(Default::default(), w!("mantel-web-test"), w!("Other"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 700, 0, 200, 200, None, None, None, None).unwrap();
        let _ = SetForegroundWindow(h);
        SetFocus(Some(h)).unwrap();
        h
    };
    // SAFETY: no pointers.
    let who = || unsafe { (GetFocus(), GetActiveWindow(), GetForegroundWindow()) };
    let before = who();
    assert_eq!((before.0, before.1), (other, other));
    let mail = "<input autofocus value=a><textarea autofocus>b</textarea><button autofocus>c</button><p contenteditable autofocus>d</p><dialog open><input autofocus></dialog><a href='https://harbour.example/'>e</a><div style='height:3000px'>";
    let lost = Rc::new(Cell::new(0));
    for round in 0..3 {
        let page = b.web.show(b.stage.place(), mail, false).unwrap();
        assert!(b.until(15_000, |b| {
            if who() != before {
                lost.set(lost.get() + 1);
            }
            b.looks.iter().any(|l| l.0 == page)
        }));
        if round == 0 {
            let l = lost.clone();
            let got = FocusChangedEventHandler::create(Box::new(move |_, _| {
                l.set(l.get() + 100);
                Ok(())
            }));
            let mut token = 0;
            // SAFETY: a call on the thread that made everything.
            unsafe { b.web.inside().unwrap().1.add_GotFocus(&got, &mut token).unwrap() };
        }
        b.web.seen(false);
        b.rest(100);
        assert!(b.web.seen(true));
        b.stage.scroll(500.0);
        b.rest(200);
        assert_eq!(who(), before, "round {round}");
    }
    assert_eq!(lost.get(), 0);
    // The mouse belongs to our window, also right over the page. The browser has a window as large as the page, in the corner of the screen:
    // whatever is there keeps its mouse too. So ours go away from there, and another one comes, first behind it and then before it.
    // SAFETY: windows of ours, and no pointers.
    unsafe {
        let under = |x, y| id(WindowFromPoint(POINT { x, y }));
        assert_eq!(under(100, 100), b.stage.input);
        for h in [b.stage.show, b.stage.input] {
            SetWindowPos(hwnd(h), None, 1000, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
        }
        // Even at the very bottom, where the browser's is above it, as it is above the desktop.
        for z in [HWND_BOTTOM, HWND_TOP] {
            SetWindowPos(other, Some(z), 0, 0, 1900, 1000, SWP_NOACTIVATE).unwrap();
            for (x, y) in [(20, 100), (150, 150), (500, 580)] {
                let at = |b: &mut Bench| b.until(1000, |_| under(x, y) == id(other));
                assert!(at(&mut b), "{x}, {y}: {:#x} and not {other:?}", under(x, y));
            }
        }
        // Where it is under a large window it goes on painting, and the next page does not bring it back.
        b.stage.scroll(0.0);
        for n in [60, 20] {
            b.open(&rows(n)).unwrap();
            assert!(b.stage.sees(300.0, 125.0, colour(2)).is_some());
            SetWindowPos(other, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE).unwrap();
            for (x, y) in [(20, 100), (900, 900)] {
                assert_eq!(under(x, y), id(other));
            }
            SetWindowPos(other, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE).unwrap();
        }
    }
    b.end();
    assert_eq!(who(), before);
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn nothing_is_left_of_a_page() {
    if !hidden("nothing_is_left_of_a_page") {
        return;
    }
    let dir = folder("nothing_is_left_of_a_page");
    let kept = dir.join("web");
    // From a bar that ended hard.
    std::fs::create_dir_all(kept.join("EBWebView")).unwrap();
    std::fs::write(kept.join("EBWebView/old"), "old").unwrap();
    let mut b = Bench::new(&kept, Stage::new(1.0), NOBODY);
    assert!(!kept.exists(), "gone at the start");
    const MARK: &str = "ZEBRALETTER";
    b.pictures.insert(format!("cid:{MARK}"), png(40, 30, MARK));
    let mail = format!("<title>{MARK} title</title><p>{MARK} {}</p><img src='cid:{MARK}'><a href='https://harbour.example/{MARK}'>{MARK}</a><input value={MARK}>", "Some words. ".repeat(500));
    b.open(&mail).unwrap();
    b.rest(1500);
    assert_eq!(js(&b.core(), "document.images[0].naturalWidth"), json!(40), "the picture was there");
    b.web.close();
    assert!(b.until(10_000, |_| family().is_empty()), "the browser ends");
    fn files(at: &Path, all: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                files(&e.path(), all);
            } else {
                all.push(e.path());
            }
        }
    }
    let mut all = vec![];
    files(&kept, &mut all);
    assert!(all.len() > 5, "it does keep things: {all:?}");
    let wide: Vec<u8> = MARK.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for f in &all {
        let bytes = std::fs::read(f).unwrap_or_default();
        for m in [MARK.as_bytes(), &wide] {
            assert!(!bytes.windows(m.len()).any(|w| w == m), "{} has it", f.display());
        }
    }
    // Again, and ended while it can still be seen.
    b.open(&mail).unwrap();
    let t = Instant::now();
    b.end();
    println!("{} files looked at; ending took {} ms", all.len(), t.elapsed().as_millis());
    assert!(!kept.exists(), "the folder goes with it");
    assert!(family().is_empty());
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn a_page_is_measured_with_its_links_and_pictures() {
    if !hidden("a_page_is_measured_with_its_links_and_pictures") {
        return;
    }
    let dir = folder("a_page_is_measured_with_its_links_and_pictures");
    let mut b = Bench::new(&dir.join("web"), Stage::new(1.5), NOBODY);
    b.pictures.insert("cid:head".into(), png(600, 200, "black"));
    b.pictures.insert("cid:map".into(), png(80, 40, "black"));
    let mail = include_str!("mails/newsletter.html");
    let first = b.open(mail).unwrap();
    assert!(b.woken.get() > 5);
    let said: Vec<(&str, &str)> = first.links.iter().map(|l| (l.link.as_str(), l.label.as_str())).collect();
    assert_eq!(
        said,
        [
            ("https://harbour.example/news", "Harbour news"),
            ("https://www.harbour.example/where?to=stand", "where to stand"),
            ("https://other.example/plan", "harbour.example (other.example)"),
            ("https://map.example/pier", "The pier"),
        ]
    );
    // 600 wide, made to fit.
    let zoom = WIDE / 600.0;
    let head = first.links[0].spots[0];
    assert!((head.x.abs() < 1.0) && (head.w - WIDE).abs() < 2.0 && (head.h - 200.0 * zoom).abs() < 2.0, "{head:?}");
    let area = first.links[3].spots[0];
    assert!((area.w - 40.0 * zoom).abs() < 1.0 && (area.h - 20.0 * zoom).abs() < 1.0, "{area:?}");
    assert!(first.high > 400.0 && first.high < 900.0 && !first.cut, "{}", first.high);
    // The picture is where the page says, and so is the button.
    assert!(b.stage.sees(20.0, 20.0, [0, 0, 0]).is_some());
    let button = first.links[2].spots[0];
    b.stage.scroll((button.y - 100.0).max(0.0));
    assert!(b.stage.sees(button.x + 6.0, button.y - (button.y - 100.0).max(0.0) + 6.0, [0, 0xBB, 0x66]).is_some());
    b.stage.shot().save("newsletter");
    b.stage.scroll(0.0);
    assert_eq!(
        js(&b.core(), "[matchMedia('(prefers-color-scheme: dark)').matches,document.querySelector('details').open,getComputedStyle(document.querySelector('p')).fontFamily]"),
        json!([false, true, "\"Segoe UI\", sans-serif"])
    );

    // Nobody knew this picture. When it comes, the page grows by it, and is told anew.
    assert_eq!(b.unknown.iter().map(|u| u.1.as_str()).collect::<Vec<_>>(), ["cid:late"], "and nobody was asked for the one on the internet");
    let late = b.unknown.remove(0).0;
    b.looks.clear();
    b.web.answer(late, Some(&png(300, 100, "black")));
    assert!(b.until(3000, |b| !b.looks.is_empty()));
    let second = b.looks[0].1.clone();
    let grew = second.high - first.high;
    assert!((grew - 100.0 * zoom).abs() < 25.0, "{grew}");
    assert!(second.links[3].spots[0].y > area.y + 40.0, "what is below it has moved");
    b.web.answer(late, None);

    // Pictures of the web, once they are wanted: the bar is asked, by the whole address. One that waits to be scrolled to comes at once, and
    // while another one is still missing the links are told anew.
    b.pictures_of_the_web = true;
    b.asked.clear();
    b.looks.clear();
    let web = b.open("<style>div{background:url('https://pics.example/b?c=d&e')}</style><div>a</div><img src='http://pics.example/a b.png' loading=lazy><img src='http://192.168.1.1/a'><p style='height:4000px'></p><img src='cid:wide' loading=lazy style='display:block'><img src='cid:never'><a href='https://harbour.example/'>c</a>").unwrap();
    assert!(b.until(3000, |b| b.asked.len() == 4), "{:?}", b.asked);
    let wide = b.unknown.iter().find(|u| u.1 == "cid:wide").unwrap().0;
    b.web.answer(wide, Some(&png(100, 700, "black")));
    assert!(b.until(3000, |b| b.looks.last().unwrap().1.links[0].spots[0].y > 4600.0), "{:?} {:?}", b.asked, b.looks);
    println!("asked for {:?}", b.asked);
    assert!(web.high < b.looks.last().unwrap().1.high);
    assert!(b.asked.iter().any(|a| a.ends_with("://pics.example/a%20b.png")) && b.asked.contains("https://pics.example/b?c=d&e"));
    b.pictures_of_the_web = false;
    b.unknown.clear();

    // Not a picture, and none at all.
    b.pictures.insert("cid:a".into(), b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec());
    let odd = b.open("<img src='cid:a'><img src='cid:b'><p>a").unwrap();
    let ask = b.unknown.pop().unwrap();
    b.web.answer(ask.0, None);
    b.rest(300);
    assert_eq!(js(&b.core(), "[...document.images].map(i=>i.naturalWidth)"), json!([0, 0]));
    assert!(odd.high < 200.0);
    // Still light in the second page of the same view.
    assert_eq!(js(&b.core(), "matchMedia('(prefers-color-scheme: dark)').matches"), json!(false));

    // A part as high as its window does not grow with it, however often it is measured.
    b.pictures.insert("cid:p".into(), png(100, 100, "black"));
    b.looks.clear();
    let tall = b.open("<body style='margin:0'><div style='min-height:100vh;background:#abc'>a</div><img src='cid:p' style='display:block'><p>b").unwrap();
    b.rest(500);
    let last = &b.looks.last().unwrap().1;
    assert!(tall.high >= 600.0 && last.high < 780.0, "{} then {}", tall.high, last.high);
    // What stands beside the text counts: a column that floats, and a box that lies further down than the body ends.
    let float = b.open("<body style='margin:0'><table align=left height=700><tr><td>a</table>").unwrap();
    assert!((float.high - 700.0).abs() < 12.0, "{}", float.high);
    let low = b.open("<body style='margin:0'><p>a<div style='position:absolute;top:900px;height:100px;width:1056px;background:red'>b</div>").unwrap();
    assert!((low.high - 600.0).abs() < 60.0, "1,000 at a zoom of 0.6: {}", low.high);
    b.stage.scroll(low.high - 300.0);
    assert!(b.stage.sees(100.0, 280.0, [255, 0, 0]).is_some());
    // The page hides our functions, and is measured all the same.
    let odd = hostile().into_iter().find(|c| c.name == "hides-our-functions").unwrap();
    assert_eq!(b.open(&odd.html).unwrap().links.len(), 1);
    b.end();
}

/// Rows of 50 units, each with a colour of its own.
fn rows(n: usize) -> String {
    let row = |i| {
        let [r, g, b] = colour(i);
        format!("<div style='height:50px;background:rgb({r},{g},{b})'><a href='https://shop.example/{i}' style='color:#fff'>row {i}</a></div>")
    };
    format!("<!doctype html><style>body{{margin:0;font:14px Arial}}</style>{}", (0..n).map(row).collect::<String>())
}
fn colour(i: usize) -> [u8; 3] {
    [(i % 200) as u8 + 20, (i / 200) as u8 * 60 + 40, 200]
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn a_view_as_high_as_the_mail_is_painted_to_its_end() {
    if !hidden("a_view_as_high_as_the_mail_is_painted_to_its_end") {
        return;
    }
    let dir = folder("a_view_as_high_as_the_mail_is_painted_to_its_end");
    let mut said = vec![];
    // Also without the graphics card, as on a computer whose driver is broken.
    for (graphics, arguments) in [("card", ""), ("no card", "--disable-gpu"), ("software", "--use-angle=d3d11-warp")] {
        for scale in [1.0f32, 1.5, 2.0] {
            let mut b = Bench::new(&dir.join(format!("web-{graphics}-{scale}")), Stage::new(scale), &format!("{NOBODY} {arguments}"));
            for n in [40usize, 400] {
                let look = b.open(&rows(n)).unwrap();
                let most = MAX_HIGH as f32 / scale;
                assert_eq!((look.high, look.cut), ((n as f32 * 50.0).min(most), n as f32 * 50.0 > most));
                let mut took = vec![];
                for share in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                    let y = ((look.high - SEEN).max(0.0) * share).floor();
                    b.stage.scroll(y);
                    // The last thing that can be seen.
                    let at = SEEN - 3.0;
                    let want = colour(((y + at) / 50.0) as usize);
                    let ms = b.stage.sees(300.0, at, want);
                    assert!(ms.is_some(), "{graphics}, scale {scale}, {n} rows, {y}: {:?} and not {want:?}", b.stage.shot().at(300.0, at));
                    took.push(ms.unwrap() as u64);
                }
                b.stage.shot().save(&format!("tall-{}-{scale}-{n}", graphics.replace(' ', "-")));
                println!("{graphics}, scale {scale}: {} units high, right after {took:?} ms", look.high);
                said.push(json!({ "graphics": graphics, "scale": scale, "high": look.high, "ms": took }));
            }
            b.end();
        }
    }
    std::fs::write(out().join("tall.json"), serde_json::to_string_pretty(&said).unwrap()).unwrap();
}

/// What a page shows is where its links are, however it hides others.
#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn only_what_is_on_top_can_be_clicked() {
    if !hidden("only_what_is_on_top_can_be_clicked") {
        return;
    }
    let dir = folder("only_what_is_on_top_can_be_clicked");
    let mut b = Bench::new(&dir.join("web"), Stage::new(1.0), NOBODY);
    let good = "<a href='https://good.example/' style='display:block;height:40px;background:#cde'>good</a>";
    let bad = |style: &str| format!("<a href='https://bad.example/' style='display:block;height:300px;{style}'>bad</a>");
    let over = "position:absolute;top:0;left:0;width:500px";
    // Far down as well, where the page is not in its low view.
    for down in [0, 5000] {
        for (name, hides) in [
            ("no height", format!("<div style='max-height:0;overflow:hidden'>{}</div>", bad(""))),
            ("not visible", bad(&format!("{over};visibility:hidden"))),
            ("clear", format!("<div style='opacity:0'>{}</div>", bad(over))),
            ("cut away", bad(&format!("{over};clip-path:inset(100%)"))),
            ("under a box", format!("{}<div style='{over};z-index:2;height:300px;background:#fff'></div><div style='{over};z-index:3'>{good}</div>", bad(&format!("{over};z-index:1")))),
            ("lets clicks through", bad(&format!("{over};pointer-events:none"))),
        ] {
            let look = b.open(&format!("<body style='margin:16px 20px'><div style='height:{down}px'></div><div style='position:relative;min-height:300px'>{good}{hides}</div>")).unwrap();
            let sites: BTreeSet<&str> = look.links.iter().map(|l| l.site.as_str()).collect();
            assert_eq!(sites, BTreeSet::from(["good.example"]), "{name}, {down} down");
            assert!((look.links[0].spots[0].y - 16.0 - down as f32).abs() < 2.0, "{name}: {:?}", look.links);
        }
    }
    // Of one that is cut only what is left of it, but not by a box it does not lie in.
    let cut = b.open("<body style='margin:0'><div style='height:50px;overflow:hidden'><a href='https://good.example/' style='display:block;height:300px'>a</a></div><p>b").unwrap();
    assert!((cut.links[0].spots[0].h - 50.0).abs() < 1.0, "{:?}", cut.links);
    let out = b.open("<body style='margin:0'><div style='height:0;overflow:hidden'><a href='https://good.example/' style='position:absolute;top:100px;left:0;width:200px;height:40px'>a</a></div><p style='height:300px'>b").unwrap();
    assert_eq!(out.links.len(), 1);
    // A form that hides our functions behind its fields.
    let form = b.open("<a href='https://good.example/'>x<form><input name=getClientRects><input name=getBoundingClientRect><input name=checkVisibility><input name=getAttribute></form></a>").unwrap();
    assert!(!form.links.is_empty());
    // The browser itself still gives nothing to a click.
    assert_eq!(js(&b.core(), "[document.body.inert,scrollY]"), json!([true, 0]));
    b.end();
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn a_page_without_its_pictures_or_its_margins_looks_calm() {
    if !hidden("a_page_without_its_pictures_or_its_margins_looks_calm") {
        return;
    }
    let dir = folder("a_page_without_its_pictures_or_its_margins_looks_calm");
    let mut b = Bench::new(&dir.join("web"), Stage::new(1.0), NOBODY);
    // A grey place from edge to edge instead of a frame with a torn page in it.
    b.open("<body style='margin:0'><img src='https://pics.example/a' width=300 height=200 style='display:block'><img src='https://pics.example/b' width=300 height=10 style='display:block'><div style='background:#cde'>a</div>").unwrap();
    let grey = [0xee, 0xf0, 0xf2];
    assert!(b.stage.sees(150.0, 100.0, grey).is_some());
    let s = b.stage.shot();
    s.save("no-pictures");
    for (x, y) in [(1.0, 60.0), (8.0, 8.0), (18.0, 18.0), (298.0, 198.0)] {
        assert!(near(s.at(x, y), grey), "{x} {y}: {:?}", s.at(x, y));
    }
    assert!(near(s.at(150.0, 205.0), [255; 3]), "one that only makes room is not seen");

    // Nothing but pictures without a size. Without them there is nothing to see, and the text is better.
    let only = "<body style='margin:0'><a href='https://shop.example/'><img src='https://pics.example/a.jpg' alt='' style='display:block'></a>";
    assert!(b.open(only).is_none());
    // With them it is waited for, and shown once the first is there.
    b.pictures_of_the_web = true;
    let look = b.open(only).unwrap();
    assert!((look.high - 30.0).abs() < 1.0 && look.links.len() == 1, "{look:?}");
    b.pictures_of_the_web = false;
    let late = b.web.show(b.stage.place(), "<body style='margin:0'><img src='cid:slow' alt='' style='display:block'>", false).unwrap();
    b.rest(6500);
    assert!(b.failed.last() != Some(&late) && b.looks.last().unwrap().0 != late, "longer than a page may take to load");
    let ask = b.unknown.pop().unwrap().0;
    b.web.answer(ask, None);
    assert!(b.until(2000, |b| b.failed.last() == Some(&late)), "none came");

    // Text at the edge gets room; what has a ground of its own does not, and neither does a mail that has seen to it.
    let mut left = |html: &str| b.open(html).unwrap().links[0].spots[0];
    let link = "<a href='https://good.example/'>good</a>";
    let bare = left(&format!("<body style='margin:0'>{link}"));
    assert!((bare.x - 20.0).abs() < 1.0 && bare.y >= 15.0, "{bare:?}");
    let plain = left(&format!("<body>{link}"));
    assert!((plain.x - 20.0).abs() < 1.0 && plain.y >= 15.0, "{plain:?}");
    let hidden = "<div style='display:none'>first words</div><div style='max-height:0;overflow:hidden'>first words</div><div style='font-size:1px;line-height:1px'>first words</div>";
    for own in [
        format!("<body style='margin:0;padding:14px'>{hidden}{link}"),
        format!("<body style='margin:0'>{hidden}<div style='background:#cde'>{link}</div>"),
        format!("<body leftmargin=0 topmargin=0 bgcolor='#cde'><table bgcolor='#abc' width='100%' cellpadding=0 cellspacing=0><tr><td>{link}</table>"),
    ] {
        let r = left(&own);
        assert!(r.x < 15.0 && r.y < 20.0, "{own}: {r:?}");
    }

    // Too wide even when it is made smaller, and not.
    let table = |w: u32| format!("<body style='margin:0'><table width={w} bgcolor='#eee'><tr><td>a</table>");
    assert_eq!([600, 870, 1000, 1200].map(|w| b.open(&table(w)).unwrap().side), [false, false, true, true]);
    b.end();
}

#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn a_page_that_ends_or_never_comes_is_told() {
    if !hidden("a_page_that_ends_or_never_comes_is_told") {
        return;
    }
    let dir = folder("a_page_that_ends_or_never_comes_is_told");
    let mut b = Bench::new(&dir.join("web"), Stage::new(1.0), NOBODY);
    // Three in a row before the browser is even there: only the last one counts.
    b.web.show(b.stage.place(), "<p>a", false).unwrap();
    b.web.show(b.stage.place(), "<p>b", false).unwrap();
    let last = b.web.show(b.stage.place(), "<p>c", false).unwrap();
    assert!(b.until(15_000, |b| !b.looks.is_empty()));
    b.rest(300);
    assert_eq!((b.looks.len(), b.looks[0].0, b.failed.len()), (1, last, 0));
    // Closed while one is on its way.
    b.web.show(b.stage.place(), "<p>d", false).unwrap();
    b.web.close();
    b.rest(1500);
    assert_eq!((b.looks.len(), b.failed.len()), (1, 0));
    assert!(family().is_empty() && b.web.due().is_none());

    let end = |b: &Bench, kind: COREWEBVIEW2_PROCESS_KIND| {
        // SAFETY: only a process that the browser itself names as its own; the handle is given back.
        unsafe {
            let all = b.web.inside().unwrap().0.cast::<ICoreWebView2Environment8>().unwrap().GetProcessInfos().unwrap();
            let mut n = 0;
            all.Count(&mut n).unwrap();
            for i in 0..n {
                let p = all.GetValueAtIndex(i).unwrap();
                let (mut id, mut is) = (0, Default::default());
                p.ProcessId(&mut id).unwrap();
                p.Kind(&mut is).unwrap();
                if is == kind {
                    assert!(family().contains(&(id as u32)));
                    let h = OpenProcess(PROCESS_TERMINATE, false, id as u32).unwrap();
                    TerminateProcess(h, 1).unwrap();
                    let _ = CloseHandle(h);
                }
            }
        }
    };
    for (kind, dies) in [(COREWEBVIEW2_PROCESS_KIND_GPU, false), (COREWEBVIEW2_PROCESS_KIND_RENDERER, true), (COREWEBVIEW2_PROCESS_KIND_BROWSER, true)] {
        b.failed.clear();
        let t = Instant::now();
        b.open(&rows(20)).unwrap();
        println!("shown after {} ms", t.elapsed().as_millis());
        let page = b.looks.last().unwrap().0;
        end(&b, kind);
        b.until(3000, |b| !b.failed.is_empty());
        assert_eq!(b.failed, if dies { vec![page] } else { vec![] }, "kind {}", kind.0);
        if !dies {
            assert!(b.stage.sees(300.0, 25.0, colour(0)).is_some());
        }
    }
    // Each was seen in between, so they were not two in a row.
    b.failed.clear();
    b.open("<p>e").unwrap();

    // Out of sight: the page is still there for a while, and then the browser ends.
    assert!(b.web.due().is_none(), "nothing runs while a page is seen");
    assert!(!b.web.seen(false));
    let due = b.web.due().unwrap();
    assert!(due > Instant::now() + Duration::from_secs(28));
    assert!(b.web.seen(true) && b.web.due().is_none());
    b.web.seen(false);
    b.rest(29_000);
    assert!(!family().is_empty());
    assert!(b.until(5_000, |_| family().is_empty()), "gone after half a minute");
    assert!(!b.web.seen(true), "and has to be shown anew");
    let t = Instant::now();
    b.open("<p>f").unwrap();
    println!("shown again after {} ms", t.elapsed().as_millis());

    // Another window, as after a screen was unplugged.
    b.web.close();
    b.stage = Stage::new(2.0);
    b.open(&rows(20)).unwrap();
    assert!(b.stage.sees(300.0, 575.0, colour(11)).is_some());

    // Nothing to see, and one that says it is endless: whoever sends them, the others are still shown.
    for _ in 0..3 {
        assert!(b.open("<body style='display:none'>").is_none());
    }
    let endless = b.open("<div style='height:20000000px'>a</div>").unwrap();
    assert!(endless.cut && endless.high == MAX_HIGH as f32 / 2.0);
    b.open("<p>g").unwrap();

    // Edge is updated. The page that is open stays, and the one after it has the new browser.
    let of = |b: &Bench| b.web.inside().unwrap().0;
    let was = of(&b);
    b.web.updated();
    b.rest(200);
    b.open("<p>h").unwrap();
    assert!(of(&b) == was);
    b.web.close();
    b.open("<p>i").unwrap();
    assert!(of(&b) != was);
    b.end();
    let too_long = "a".repeat(MAX_PAGE + 1);
    let mut b = Bench::new(&dir.join("web2"), Stage::new(1.0), NOBODY);
    assert_eq!(b.web.show(b.stage.place(), &too_long, false), None);
    assert!(family().is_empty(), "nothing was started for it");

    // A computer without the browser.
    let none = dir.join("no-browser");
    std::fs::create_dir_all(&none).unwrap();
    std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &none);
    let t = Instant::now();
    assert!(b.open("<p>a").is_none());
    println!("no browser: told after {} ms", t.elapsed().as_millis());
    assert_eq!(b.web.show(b.stage.place(), "<p>a", false), None, "and is not tried again");
    b.end();
}

/// What the browser takes in all: what is its own in memory right now, and what Windows has promised it.
fn memory(of: &[u32]) -> (usize, usize) {
    let mut all = (0, 0);
    for p in of {
        // SAFETY: the structure has its size, the handle is given back.
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, *p) else { continue };
            let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
            if K32GetProcessMemoryInfo(h, (&raw mut c).cast(), c.cb).as_bool() {
                all = (all.0 + c.PrivateWorkingSetSize, all.1 + c.PrivateUsage);
            }
            let _ = CloseHandle(h);
        }
    }
    all
}

/// The limits in `smooth_core::page` come from here.
#[test]
#[ignore = "starts a browser on a hidden desktop"]
fn what_the_largest_pages_cost() {
    if !hidden("what_the_largest_pages_cost") {
        return;
    }
    let dir = folder("what_the_largest_pages_cost");
    let mut said = vec![];
    let fill = |piece: &str, bytes: usize| piece.repeat(bytes / piece.len());
    let row = "<tr><td style=\"padding:3px;font:14px Arial\">word word word word word word word word word word</td><td>a</td></tr>";
    let pictures = |n: usize, w: u32, h: u32| (0..n).map(|i| format!("<p>{i}<img src='cid:{w}x{h}-{i}' width=500 height={}>", 500 * h / w)).collect::<String>();
    for (what, html, sizes) in [
        ("a small page", "<p>a".to_string(), None),
        ("rows, 0.5 MB", format!("<table>{}", fill(row, 1 << 19)), None),
        ("rows, 1 MB", format!("<table>{}", fill(row, 1 << 20)), None),
        ("rows with much in them, 2 MB", format!("<table>{}", fill(&row.replace("word ", "word word word word "), MAX_PAGE - 99)), None),
        ("as many tags as may be", "<b>a</b>".repeat(MAX_PAGE_TAGS / 2), None),
        ("as many as may be, each in the one before", "<div>".repeat(MAX_PAGE_TAGS), None),
        ("as many as may be, each with a style", "<p style='padding:3px;color:red'>a".repeat(MAX_PAGE_TAGS), None),
        ("only text, 2 MB", fill("word ", MAX_PAGE), None),
        ("60 pictures of 1,200 by 800", pictures(60, 1200, 800), Some((60, 1200, 800))),
        ("200 pictures of 600 by 400", pictures(200, 600, 400), Some((200, 600, 400))),
        ("2 pictures of 50 million dots", pictures(2, 10_000, 5_000), Some((2, 10_000, 5_000))),
        ("8 pictures of 12 million dots", pictures(8, 4_000, 3_000), Some((8, 4_000, 3_000))),
        ("3,000 lines with a shadow and a filter", "<p style='box-shadow:0 0 40px red;filter:blur(1px);border-radius:9px'>a</p>".repeat(3_000), None),
    ] {
        assert!(fits(&html), "{what}");
        // At twice the size, where a view has the most to paint.
        let mut b = Bench::new(&dir.join(format!("web{}", said.len())), Stage::new(2.0), NOBODY);
        if let Some((n, w, h)) = sizes {
            let p = png(w, h, "");
            b.pictures.extend((0..n).map(|i| (format!("cid:{w}x{h}-{i}"), p.clone())));
        }
        b.open("<p>first").unwrap();
        b.rest(500);
        let watch: Watch<(usize, usize)> = Watch::new(|them, most: &mut (usize, usize)| {
            let now = memory(them);
            *most = (most.0.max(now.0), most.1.max(now.1));
        });
        let t = Instant::now();
        let look = b.open(&html);
        let ms = t.elapsed().as_millis() as u64;
        b.rest(2500);
        if let Some(l) = &look {
            for share in [0.3, 0.6, 1.0, 0.0] {
                b.stage.scroll((l.high - SEEN).max(0.0) * share);
                b.rest(300);
            }
        }
        let after = memory(&family());
        let most = watch.end();
        let mb = |v: usize| (v >> 20) as u64;
        let line = json!({ "page": what, "bytes": html.len(), "shown": look.is_some(), "ms": ms, "high": look.map(|l| l.high), "own MB": mb(after.0), "promised MB": mb(after.1), "most own MB": mb(most.0), "most promised MB": mb(most.1) });
        println!("{line}");
        said.push(line);
        b.end();
    }
    std::fs::write(out().join("cost.json"), serde_json::to_string_pretty(&said).unwrap()).unwrap();
    for s in &said {
        // One that takes too long is not shown, and that is fine.
        assert!(s["shown"] == json!(true) || s["ms"].as_u64().unwrap() < 7_000, "{s}");
        assert!(s["most own MB"].as_u64().unwrap() < 900, "{s}");
    }
}
