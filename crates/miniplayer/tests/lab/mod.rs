//! A desktop that nobody sees, a browser on it, pages for it, and the two ways to run the module.
use mantel_miniplayer::dress::{windows_of, Small};
use mantel_miniplayer::place::Rect;
use mantel_miniplayer::player::{Hand, Player};
use mantel_miniplayer::store::Store;
use mantel_miniplayer::{module, native};
use mantel_protocol::message::ItemRef;
use mantel_protocol::pipe::{Listener, PipeName};
use mantel_protocol::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PART: &str = "MANTEL_MINI_PART";

/// True on the hidden desktop. Called from elsewhere, it runs the test there in a process of its own, and is false once that went well.
pub fn hidden(test: &str) -> bool {
    if std::env::var(PART).is_ok_and(|p| p == test) {
        mantel_kit::window::prepare_process();
        return true;
    }
    assert!(std::env::var("MANTEL_TEST_CHROME").is_ok_and(|c| Path::new(&c).is_file()), "MANTEL_TEST_CHROME has to name the chrome.exe of Chrome for Testing");
    std::env::set_var(PART, test);
    // SAFETY: every structure lives through its call, and the handles until the process ends.
    unsafe {
        let name = format!("mantel-mini-{}-{test}", std::process::id());
        let _desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
        let job = CreateJobObjectW(None, None).unwrap();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).unwrap();
        let mut desk: Vec<u16> = format!("winsta0\\{name}\0").encode_utf16().collect();
        let mut line: Vec<u16> = format!("\"{}\" --exact {test} --ignored --nocapture\0", std::env::current_exe().unwrap().display()).encode_utf16().collect();
        let out = |h| {
            let h = windows::Win32::System::Console::GetStdHandle(h).unwrap();
            let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
            h
        };
        use windows::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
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
        let ended = WaitForSingleObject(p.hProcess, 120_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        let _ = TerminateJobObject(job, 1);
        // Whatever happened in there, nothing stays in the registry.
        let host = format!(r"Software\Chromium\NativeMessagingHosts\{}", host_of(test));
        let _ = windows::Win32::System::Registry::RegDeleteTreeW(windows::Win32::System::Registry::HKEY_CURRENT_USER, &HSTRING::from(host));
        assert!(ended == WAIT_OBJECT_0 && code == 0, "{test} failed over there");
    }
    false
}
/// Browsers allow small letters, digits, dots and lines.
fn host_of(test: &str) -> String {
    format!("test.mantel.{test}")
}

pub fn wait(what: &str, f: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < until, "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
pub fn toggle(p: &Player) -> std::result::Result<(), String> {
    let (to, from) = channel();
    p.toggle(Box::new(move |r| drop(to.send(r))));
    from.recv_timeout(Duration::from_secs(10)).expect("there always is an answer")
}

/// A pointer that is wherever the test says.
#[derive(Clone, Default)]
pub struct Made(Arc<Mutex<((i32, i32), bool)>>);
impl Made {
    pub fn press(&self, at: (i32, i32)) {
        *self.0.lock().unwrap() = (at, true);
    }
    pub fn go(&self, at: (i32, i32)) {
        self.0.lock().unwrap().0 = at;
    }
    pub fn release(&self) {
        self.0.lock().unwrap().1 = false;
    }
}
impl Hand for Made {
    fn at(&self) -> (i32, i32) {
        self.0.lock().unwrap().0
    }
    fn holds(&self) -> bool {
        self.0.lock().unwrap().1
    }
}

/// The DevTools protocol over two pipes.
pub struct Browser {
    child: Child,
    write: std::fs::File,
    read: BufReader<std::fs::File>,
    next: u64,
    sessions: HashMap<String, String>,
}
impl Browser {
    fn start(folder: &Path, extension: &Path) -> Browser {
        let profile = folder.join("profile");
        std::fs::create_dir_all(profile.join("Default")).unwrap();
        std::fs::write(profile.join("Default").join("Preferences"), r#"{"extensions":{"ui":{"developer_mode":true}}}"#).unwrap();
        // SAFETY: the ends for the browser are handed down, ours are not.
        let ((their_read, write), (read, their_write)) = unsafe {
            let pipe = |ours_writes: bool| {
                let (mut r, mut w) = (HANDLE::default(), HANDLE::default());
                let all = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
                CreatePipe(&mut r, &mut w, Some(&all), 0).unwrap();
                SetHandleInformation(if ours_writes { w } else { r }, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)).unwrap();
                (OwnedHandle::from_raw_handle(r.0), OwnedHandle::from_raw_handle(w.0))
            };
            (pipe(true), pipe(false))
        };
        let child = Command::new(std::env::var("MANTEL_TEST_CHROME").unwrap())
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(format!("--load-extension={}", extension.display()))
            .arg("--remote-debugging-pipe")
            .arg(format!("--remote-debugging-io-pipes={},{}", their_read.as_raw_handle() as usize, their_write.as_raw_handle() as usize))
            .args([
                "--mute-audio",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-notifications",
                "--disable-infobars",
                "--autoplay-policy=no-user-gesture-required",
                "--disable-features=HardwareMediaKeyHandling",
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Browser { child, write: write.into(), read: BufReader::new(read.into()), next: 0, sessions: HashMap::new() }
    }
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn call(&mut self, method: &str, session: Option<&str>, params: Value) -> Value {
        self.next += 1;
        if std::env::var_os("MINI_TRACE").is_some() {
            println!("{method} {}", params["expression"].as_str().unwrap_or_default());
        }
        let mut m = json!({ "id": self.next, "method": method, "params": params });
        if let Some(s) = session {
            m["sessionId"] = json!(s);
        }
        self.write.write_all(format!("{m}\0").as_bytes()).unwrap();
        loop {
            let mut b = vec![];
            assert!(self.read.read_until(0, &mut b).unwrap() > 0, "the browser is gone");
            b.pop();
            let v: Value = serde_json::from_slice(&b).unwrap();
            if v["id"] == self.next {
                assert!(v["error"].is_null(), "{method}: {}", v["error"]);
                return v["result"].clone();
            }
        }
    }
    fn target(&mut self, kind: &str, part: &str) -> String {
        for _ in 0..200 {
            let all = self.call("Target.getTargets", None, json!({}));
            if let Some(t) = all["targetInfos"].as_array().unwrap().iter().find(|t| t["type"] == kind && t["url"].as_str().unwrap().contains(part)) {
                return t["targetId"].as_str().unwrap().into();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("no {kind} {part}")
    }
    fn session(&mut self, target: &str) -> String {
        if let Some(s) = self.sessions.get(target) {
            return s.clone();
        }
        let s: String = self.call("Target.attachToTarget", None, json!({ "targetId": target, "flatten": true }))["sessionId"].as_str().unwrap().into();
        self.sessions.insert(target.into(), s.clone());
        s
    }
    pub fn eval(&mut self, target: &str, js: &str) -> Value {
        let s = self.session(target);
        let r = self.call("Runtime.evaluate", Some(&s), json!({ "expression": js, "awaitPromise": true, "returnByValue": true }));
        assert!(r["exceptionDetails"].is_null(), "{js}: {}", r["exceptionDetails"]);
        r["result"]["value"].clone()
    }
}

pub struct Lab {
    folder: PathBuf,
    pub browser: Browser,
    pub worker: String,
    pub page: String,
    /// The window and its tabs, the video in the middle.
    pub window: i64,
    pub tabs: Vec<i64>,
    hits: Arc<AtomicUsize>,
}
impl Lab {
    /// `page` is one of ours, or an address.
    pub fn new(name: &str, page: &str) -> Lab {
        std::env::set_var(native::VARIABLE, host_of(&std::env::var(PART).unwrap()));
        let folder = std::env::temp_dir().join(format!("mantel-mini-{name}-{}", std::process::id()));
        let extension = folder.join("extension");
        std::fs::create_dir_all(&extension).unwrap();
        // The real one, but for the name of the host, the pages it may see, and what a silent browser cannot say.
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("extension");
        let put = |file: &str, changes: &[(&str, &str)]| {
            let mut s = std::fs::read_to_string(ours.join(file)).unwrap();
            for (a, b) in changes {
                assert_eq!(s.matches(a).count(), 1, "{a}");
                s = s.replace(a, b);
            }
            std::fs::write(extension.join(file), s).unwrap();
        };
        put("manifest.json", &[("\"https://*.youtube.com/*\"", "\"https://*.youtube.com/*\", \"http://127.0.0.1/*\", \"http://localhost/*\"")]);
        put("back.js", &[("'mantel.miniplayer'", &format!("'{}'", native::host())), ("const heard = tab => tab.audible;", "const heard = tab => tab.status === 'complete' || tab.audible;")]);
        put("page.js", &[]);
        native::register(Path::new(env!("CARGO_BIN_EXE_mantel-miniplayer")), &folder).unwrap();

        let hits = Arc::new(AtomicUsize::new(0));
        let site = serve(&folder, hits.clone());
        let mut browser = Browser::start(&folder, &extension);
        let worker = browser.target("service_worker", "/back.js");
        // A worker that is spoken to while the browser is still starting sometimes never answers.
        browser.target("page", "about:blank");
        std::thread::sleep(Duration::from_millis(1000));
        let url = if page.contains("://") { page.to_string() } else { format!("{site}/{page}") };
        let made = browser.eval(&worker, &format!(
            "(async () => {{ const w = (await chrome.windows.getAll())[0]; await chrome.windows.update(w.id, {{ left: 40, top: 40, width: 1200, height: 800 }}); const o = [];
              for (const u of ['a', 'b', 'play', 'c', 'd']) o.push((await chrome.tabs.create({{ windowId: w.id, url: u === 'play' ? '{url}' : 'data:text/html,<title>' + u + '</title>', active: u === 'play' }})).id);
              return [w.id, o]; }})()"
        ));
        let page = browser.target("page", url.split('?').next().unwrap());
        std::thread::sleep(Duration::from_millis(1500));
        let mut l = Lab { folder, browser, worker, page, window: made[0].as_i64().unwrap(), tabs: made[1].as_array().unwrap().iter().map(|t| t.as_i64().unwrap()).collect(), hits };
        if !url.contains("youtube") {
            l.page_state("window.scrollTo(0, 150)");
        }
        l
    }
    /// The module without Core, in this process.
    pub fn player(&mut self) -> (Player, Made) {
        let hand = Made::default();
        let store = Arc::new(Mutex::new(Store::open(&self.folder)));
        let player = Player::start(&native::pipe().unwrap(), store, Box::new(hand.clone()), |_| {}).unwrap();
        self.dial();
        (player, hand)
    }
    /// The program, with somebody in the place of Core.
    pub fn core(&mut self) -> Core {
        let core = Core::start(&self.folder);
        self.dial();
        core
    }
    /// What the alarm of the extension does after half a minute.
    pub fn dial(&mut self) {
        let w = self.worker.clone();
        // If it has just tried in vain, it still has to notice that.
        self.browser.eval(&w, "new Promise(r => setTimeout(() => { connect(); r(); }, 300))");
    }
    pub fn hits(&self) -> usize {
        self.hits.load(SeqCst)
    }
    pub fn page_state(&mut self, js: &str) -> Value {
        let p = self.page.clone();
        self.browser.eval(&p, js)
    }
    /// Every tab with its place, what is active, and its group by name.
    pub fn order(&mut self) -> Value {
        let w = self.worker.clone();
        self.browser.eval(&w, "Promise.all([chrome.tabs.query({}), chrome.tabGroups.query({})]).then(([t, g]) => t.map(t => [t.windowId, t.index, t.id, t.active, t.pinned, g.find(g => g.id === t.groupId)?.title ?? null]))")
    }
    pub fn windows(&self) -> Vec<Small> {
        windows_of(self.browser.pid()).into_iter().filter(|w| w.there()).collect()
    }
    pub fn new_window(&self, before: &[Small]) -> Small {
        let new: Vec<_> = self.windows().into_iter().filter(|w| !before.contains(w)).collect();
        assert_eq!(new.len(), 1, "one small window");
        new[0]
    }
    /// What is left of the window after the cut, on the screen.
    pub fn shown_part(&self, w: Small) -> Rect {
        let (a, mut r) = (w.area(), RECT::default());
        // SAFETY: the rectangle lives through the call.
        unsafe { GetWindowRgnBox(HWND(w.0 as _), &mut r) };
        Rect { x: a.x + r.left, y: a.y + r.top, w: r.right - r.left, h: r.bottom - r.top }
    }
    /// Whether this window is what lies at this point of the screen.
    pub fn is_at(&self, w: Small, x: i32, y: i32) -> bool {
        // SAFETY: no pointers.
        unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == HWND(w.0 as _) }
    }
    pub fn styles(&self, w: Small) -> u32 {
        // SAFETY: no pointers.
        unsafe { GetWindowLongPtrW(HWND(w.0 as _), GWL_EXSTYLE) as u32 }
    }
    /// Of the thread of the browser. Nothing else can be asked on a desktop without a foreground.
    pub fn active_window(&self) -> isize {
        let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: the structure knows its size.
        unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(HWND(self.windows()[0].0 as _), None), &mut i) }.unwrap();
        i.hwndActive.0 as isize
    }
    /// Only into our own browser, and only through DevTools.
    pub fn mouse(&mut self, kind: &str, x: i32, y: i32, clicks: u32) {
        let (button, held) = if clicks > 0 { ("left", u32::from(kind != "mouseReleased")) } else { ("none", 0) };
        let (p, down) = (self.page.clone(), kind == "mouseMoved" && clicks > 0);
        let s = self.browser.session(&p);
        self.browser.call("Input.dispatchMouseEvent", Some(&s), json!({ "type": kind, "x": x, "y": y, "button": button, "buttons": held | u32::from(down), "clickCount": clicks }));
    }
    pub fn click(&mut self, x: i32, y: i32) {
        self.mouse("mouseMoved", x, y, 0);
        self.mouse("mousePressed", x, y, 1);
        self.mouse("mouseReleased", x, y, 1);
    }
    /// Pressed and moved a little, and not let go.
    pub fn drag(&mut self, x: i32, y: i32) {
        self.mouse("mouseMoved", x, y, 0);
        self.mouse("mousePressed", x, y, 1);
        self.mouse("mouseMoved", x + 10, y + 5, 1);
        self.mouse("mouseMoved", x + 20, y + 10, 1);
    }
    /// The page as the browser paints it, before the corners are cut.
    pub fn shot(&mut self, name: &str) {
        let p = self.page.clone();
        let s = self.browser.session(&p);
        let r = self.browser.call("Page.captureScreenshot", Some(&s), json!({ "format": "png" }));
        std::fs::write(pics().join(format!("{name}.png")), base64(r["data"].as_str().unwrap())).unwrap();
    }
    /// The window as Windows has it, with the cut, on a made-up wall.
    pub fn capture(&self, w: Small, name: &str) {
        let a = w.area();
        let mut px = vec![0u8; (a.w * a.h * 4) as usize];
        // SAFETY: the bitmap is as large as the buffer, and everything made here is given back.
        unsafe {
            let screen = GetDC(None);
            let (dc, bm) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, a.w, a.h));
            let was = SelectObject(dc, bm.into());
            let wall = CreateSolidBrush(COLORREF(0x006a4f3a));
            FillRect(dc, &RECT { left: 0, top: 0, right: a.w, bottom: a.h }, wall);
            // 2: with what the graphics card has painted.
            let done = PrintWindow(HWND(w.0 as _), dc, PRINT_WINDOW_FLAGS(2));
            println!("{name}: picture of the window {}", done.as_bool());
            let mut i = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: a.w, biHeight: -a.h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            GetDIBits(dc, bm, 0, a.h as u32, Some(px.as_mut_ptr().cast()), &mut i, DIB_RGB_COLORS);
            SelectObject(dc, was);
            let _ = (DeleteObject(wall.into()), DeleteObject(bm.into()), DeleteDC(dc), ReleaseDC(None, screen));
        }
        let mut b = b"BM".to_vec();
        b.extend([54 + px.len() as u32, 0, 54, 40, a.w as u32, (-a.h) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        b.extend(px);
        std::fs::write(pics().join(format!("{name}.bmp")), b).unwrap();
    }
    pub fn kill_relays(&self) {
        let ours = Path::new(env!("CARGO_BIN_EXE_mantel-miniplayer")).file_name().unwrap().to_string_lossy().into_owned();
        // SAFETY: the size is set. Only processes below our own browser are ended.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
            let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snap, &mut p);
            let mut ended = 0;
            while more.is_ok() {
                let name = String::from_utf16_lossy(&p.szExeFile);
                if name.trim_end_matches('\0') == ours && native::browser_of(p.th32ProcessID) == Some(self.browser.pid()) {
                    let h = OpenProcess(PROCESS_TERMINATE, false, p.th32ProcessID).unwrap();
                    TerminateProcess(h, 1).unwrap();
                    let _ = CloseHandle(h);
                    ended += 1;
                }
                more = Process32NextW(snap, &mut p);
            }
            let _ = CloseHandle(snap);
            assert_eq!(ended, 1);
        }
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        native::unregister(&self.folder);
        let _ = self.browser.child.kill();
        let _ = self.browser.child.wait();
        for _ in 0..40 {
            if std::fs::remove_dir_all(&self.folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn pics() -> PathBuf {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pics");
    std::fs::create_dir_all(&p).unwrap();
    p
}
fn base64(s: &str) -> Vec<u8> {
    let digit = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|d| *d == c).map(|p| p as u32);
    let d: Vec<u32> = s.bytes().filter_map(digit).collect();
    d.chunks(4).flat_map(|c| (0..c.len() - 1).map(|i| ((c[i] << (2 + 2 * i)) | (c[i + 1] >> (4 - 2 * i))) as u8)).collect()
}

/// Two pages and a video, from this computer only. The video lies deep in the page, where filling the window is not easy.
fn serve(folder: &Path, hits: Arc<AtomicUsize>) -> String {
    let video = folder.join("v.mp4");
    let made = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "gradients=s=1280x720:c0=0x1b3a5c:c1=0xd98a5b:c2=0x5a3a63:n=3:speed=0.01:r=24,format=yuv420p",
            "-f",
            "lavfi",
            "-i",
            "sine=f=220",
            "-t",
            "60",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ])
        .arg(&video)
        .status()
        .expect("ffmpeg is in the path");
    assert!(made.success());
    let video = Arc::new(std::fs::read(video).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let (video, hits) = (video.clone(), hits.clone());
            std::thread::spawn(move || drop(answer(s, port, &video, &hits)));
        }
    });
    format!("http://127.0.0.1:{port}")
}
const PLAY: &str = "<!doctype html><title>Trial</title><style>body{height:3000px;margin:0}.deep{margin:200px;transform:translateX(40px);overflow:hidden;width:640px;height:360px;contain:paint;opacity:.99}video{width:640px;height:360px;border-radius:12px}</style>
<div class=deep><video id=v src=/v.mp4 loop autoplay></video></div><div style='position:fixed;top:0;right:0;z-index:2147483647;background:red'>sticky</div>
<script>self.born = Math.random(); self.ev = []; for (const n of ['pause', 'waiting', 'seeking', 'emptied', 'loadstart']) v.addEventListener(n, () => ev.push(n)); addEventListener('focus', () => ev.push('focus'));</script>";
fn answer(mut s: TcpStream, port: u16, video: &[u8], hits: &AtomicUsize) -> std::io::Result<()> {
    let (mut line, mut range, mut r) = (String::new(), None, BufReader::new(s.try_clone()?));
    r.read_line(&mut line)?;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? <= 2 {
            break;
        }
        if let Some(v) = h.to_lowercase().strip_prefix("range: bytes=") {
            range = v.trim().split('-').next().and_then(|n| n.parse::<usize>().ok());
        }
    }
    hits.fetch_add(1, SeqCst);
    // The frame comes from another site.
    let outer = format!("<!doctype html><title>Outer</title><style>iframe{{border:0;width:640px;height:360px;margin:120px}}body{{height:2000px}}</style><iframe id=f src=http://localhost:{port}/frame.html></iframe><script>self.born = Math.random()</script>");
    let frame = PLAY.replace("margin:200px;transform:translateX(40px)", "margin:0");
    let (kind, body): (_, &[u8]) = match line.split(' ').nth(1).unwrap_or_default() {
        "/play.html" => ("text/html", PLAY.as_bytes()),
        "/outer.html" => ("text/html", outer.as_bytes()),
        "/frame.html" => ("text/html", frame.as_bytes()),
        "/v.mp4" => ("video/mp4", video),
        _ => return write!(s, "HTTP/1.1 404 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
    };
    let from = range.unwrap_or(0).min(body.len());
    match range {
        Some(_) => write!(s, "HTTP/1.1 206 Part\r\nContent-Range: bytes {from}-{}/{}\r\n", body.len() - 1, body.len())?,
        None => write!(s, "HTTP/1.1 200 OK\r\n")?,
    }
    write!(s, "Content-Type: {kind}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len() - from)?;
    s.write_all(&body[from..])
}

/// In the place of Core: it listens, starts the program, and hears its items.
pub struct Core {
    child: Child,
    conn: Connection,
    items: Arc<Mutex<Value>>,
    _listener: Listener,
}
struct Ears(Arc<Mutex<Value>>);
impl Handler for Ears {
    fn started(&self, conn: &Connection) {
        conn.subscribe("miniplayer/items");
    }
    fn changed(&self, _: &Connection, _: &str, _: u64, data: &Arc<Value>) {
        *self.0.lock().unwrap() = Value::clone(data);
    }
    fn call(&self, _: &Connection, _: Call, _: Reply) {}
    fn subscribe(&self, _: &Connection, _: &str) {}
    fn unsubscribe(&self, _: &Connection, _: &str) {}
    fn visible(&self, _: &Connection, _: Vec<ItemRef>) {}
    fn stop(&self, _: &Connection, _: message::Stop) {}
    fn ended(&self, _: &Connection, _: Ended) {}
}
impl Core {
    fn start(data: &Path) -> Core {
        let pipe = PipeName::for_test("mini");
        let items = Arc::<Mutex<Value>>::default();
        let ears = Arc::new(Ears(items.clone()));
        let mut listener = Listener::bind(&pipe).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mantel-miniplayer")).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let launch = Launch { module: "miniplayer".into(), token: Token::from_text("made-up"), pipe: pipe.as_str().into(), data: data.to_string_lossy().into_owned() };
        launch.write(child.stdin.take().unwrap()).unwrap();
        let ends = listener.accept().unwrap().ends().unwrap();
        let conn = Connection::accept(ends, &Hello::new("Core", "0.1.0", Role::Core), Duration::from_secs(5), |_| Ok(ears)).unwrap_or_else(|_| panic!("it says hello"));
        assert!(module::MANIFEST.contains("mantel-miniplayer.exe"));
        Core { child, conn, items, _listener: listener }
    }
    pub fn items(&self) -> Value {
        self.items.lock().unwrap().clone()
    }
    pub fn toggle(&self) -> Value {
        json!(self.conn.call(Call::new("miniplayer", "toggle", json!({}))).wait_for(Duration::from_secs(10)))["status"].clone()
    }
    /// Without a word.
    pub fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}
