//! Pages for the browser of `mantel_browser::lab`, and the two ways to run the module.
pub use mantel_browser::lab::{hidden, wait};
use mantel_browser::lab::{pics, Browser};
use mantel_browser::native;
use mantel_miniplayer::dress::{windows_of, Small};
use mantel_miniplayer::place::Rect;
use mantel_miniplayer::player::{Hand, Player};
use mantel_miniplayer::store::Store;
use mantel_miniplayer::{module, HOST};
use mantel_protocol::message::ItemRef;
use mantel_protocol::pipe::{Listener, PipeName};
use mantel_protocol::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn toggle(p: &Player) -> std::result::Result<(), String> {
    let (to, from) = channel();
    p.toggle(Box::new(move |r| drop(to.send(r))));
    from.recv_timeout(Duration::from_secs(10)).expect("there always is an answer")
}

/// A pointer that is wherever the test says.
#[derive(Clone, Default)]
pub struct Made(Arc<Mutex<((i32, i32), bool)>>, Arc<AtomicBool>);
impl Made {
    pub fn press(&self, at: (i32, i32)) {
        *self.0.lock().unwrap() = (at, true);
        self.1.store(false, SeqCst);
    }
    /// Waits until the module has heard of the pull and looked where the hand is: from there it counts.
    pub fn taken(&self) {
        wait("the module holds the window", || self.1.load(SeqCst));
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
        self.1.store(true, SeqCst);
        self.0.lock().unwrap().0
    }
    fn holds(&self) -> bool {
        self.0.lock().unwrap().1
    }
}

pub struct Picture {
    pub w: i32,
    pub h: i32,
    px: Vec<u8>,
}
impl Picture {
    /// How many points outside of this part of the window have something painted on them.
    pub fn around(&self, page: Rect) -> usize {
        let out = |x: i32, y: i32| x < page.x || y < page.y || x >= page.right() || y >= page.bottom();
        let all = self.px.chunks_exact(4).enumerate();
        all.filter(|(i, c)| out(*i as i32 % self.w, *i as i32 / self.w) && c[..3] != [0; 3]).count()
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
        let folder = std::env::temp_dir().join(format!("mantel-mini-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        native::register(&HOST, Path::new(env!("CARGO_BIN_EXE_mantel-miniplayer")), &folder).unwrap();

        let hits = Arc::new(AtomicUsize::new(0));
        let site = serve(&folder, hits.clone());
        // A silent browser says of no tab that it is heard.
        let mut browser = Browser::start(&folder, &[("back.js", "const heard = tab => tab.audible;", "const heard = tab => tab.status === 'complete' || tab.audible;")]);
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
        let player = Player::start(&HOST, store, Box::new(hand.clone()), |_| {}).unwrap();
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
    /// What is left of the window after the cut, on the screen. In the very moment in which one shape takes the place of another Windows
    /// has none to tell; one that stays away for 20 ms is really gone.
    pub fn shown_part(&self, w: Small) -> Rect {
        let since = Instant::now();
        loop {
            let r = self.shape_now(w);
            if r.w > 0 || since.elapsed() > Duration::from_millis(20) {
                return r;
            }
        }
    }
    /// The same in a single look, so it may be empty.
    pub fn shape_now(&self, w: Small) -> Rect {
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
    /// Where the small window was last, as it was written down.
    pub fn kept(&self) -> Option<Value> {
        serde_json::from_slice(&std::fs::read(self.folder.join("miniplayer.json")).ok()?).map(|v: Value| v["screens"].clone()).ok()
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
        self.browser.shot(&self.page.clone(), name);
    }
    /// The window as Windows has it, with all that is drawn around it, as blue, green, red and one unused. Black
    /// is where nothing is: Windows says no more than that.
    pub fn picture(&self, w: Small) -> Picture {
        let a = w.area();
        let mut px = vec![0u8; (a.w * a.h * 4) as usize];
        // SAFETY: the bitmap is as large as the buffer, and everything made here is given back.
        unsafe {
            let screen = GetDC(None);
            let (dc, bm) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, a.w, a.h));
            let was = SelectObject(dc, bm.into());
            // 2: with what the graphics card has painted.
            assert!(PrintWindow(HWND(w.0 as _), dc, PRINT_WINDOW_FLAGS(2)).as_bool());
            let mut i = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: a.w, biHeight: -a.h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            GetDIBits(dc, bm, 0, a.h as u32, Some(px.as_mut_ptr().cast()), &mut i, DIB_RGB_COLORS);
            SelectObject(dc, was);
            let _ = (DeleteObject(bm.into()), DeleteDC(dc), ReleaseDC(None, screen));
        }
        Picture { w: a.w, h: a.h, px }
    }
    /// The same as a file, on a made-up wall.
    pub fn capture(&self, w: Small, name: &str) {
        let (mut p, page, all) = (self.picture(w), self.shown_part(w), w.area());
        let page = Rect { x: page.x - all.x, y: page.y - all.y, ..page };
        for (i, c) in p.px.chunks_exact_mut(4).enumerate() {
            let at = |x: i32, y: i32| x >= page.x && x < page.right() && y >= page.y && y < page.bottom();
            let (x, y) = (i as i32 % p.w, i as i32 / p.w);
            // The corners are cut from the page too.
            let corner = (x - page.x).min(page.right() - 1 - x) < 12 && (y - page.y).min(page.bottom() - 1 - y) < 12;
            if c[..3] == [0; 3] && (!at(x, y) || corner) {
                c.copy_from_slice(&[0x6a, 0x4f, 0x3a, 255]);
            }
        }
        let mut b = b"BM".to_vec();
        b.extend([54 + p.px.len() as u32, 0, 54, 40, p.w as u32, (-p.h) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        b.extend(p.px);
        std::fs::write(pics().join(format!("{name}.bmp")), b).unwrap();
    }
    /// Takes away the shape of the window, from outside, as the browser or another program may.
    pub fn unshape(&self, w: Small) {
        // SAFETY: no pointers but none.
        unsafe { SetWindowRgn(HWND(w.0 as _), None, true) };
    }
    /// Lets Windows draw its frame and its backdrop again.
    pub fn frame(&self, w: Small) {
        for (what, v) in [(DWMWA_NCRENDERING_POLICY, DWMNCRP_ENABLED.0), (DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW.0)] {
            // SAFETY: the value lives through the call.
            unsafe { DwmSetWindowAttribute(HWND(w.0 as _), what, (&raw const v).cast(), 4) }.unwrap();
        }
    }
    /// Only to a window of our own browser.
    pub fn post(&self, w: Small, message: u32, a: usize) {
        // SAFETY: no pointers.
        unsafe { PostMessageW(Some(HWND(w.0 as _)), message, WPARAM(a), LPARAM(0)) }.unwrap();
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
        native::unregister(&HOST, &self.folder);
        self.browser.end();
        for _ in 0..40 {
            if std::fs::remove_dir_all(&self.folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Two pages and a video, from this computer only. The video lies deep in the page, where filling the window is not easy.
pub fn serve(folder: &Path, hits: Arc<AtomicUsize>) -> String {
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
    pub fn start(data: &Path) -> Core {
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
