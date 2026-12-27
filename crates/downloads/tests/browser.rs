//! The whole way with a real browser: extension, native host, engine. The browser is a silent Chrome for Testing of its own on a desktop
//! that nobody sees, and the files come from this computer.
//!
//! MANTEL_TEST_CHROME=<chrome.exe of Chrome for Testing> cargo test -p mantel-downloads --test browser -- --ignored --test-threads=1
//!
//! In the real extension "downloads" is asked for on a press; `the_person_is_asked_by_the_browser` tries that. The others begin after it.
use mantel_browser::lab::{hidden, wait, Browser};
use mantel_browser::native::{register, unregister};
use mantel_downloads::book::{Load, State};
use mantel_downloads::engine::{Engine, Face, Wishes};
use mantel_downloads::out::Out;
use mantel_downloads::HOST;
use mantel_protocol::{json, Outcome, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LARGE: usize = 3_000_000;
const ALLOWED: &[(&str, &str, &str)] = &[("manifest.json", "\"optional_permissions\": [\"downloads\"],", ""), ("manifest.json", "\"alarms\"", "\"downloads\", \"alarms\"")];

struct Lab {
    folder: PathBuf,
    browser: Browser,
    worker: String,
    page: String,
    site: String,
    engine: Option<Engine>,
    seen: Arc<Mutex<(Vec<Load>, Face)>>,
    opened: Arc<Mutex<Vec<Out>>>,
}
impl Lab {
    fn new(name: &str, changes: &[(&str, &str, &str)]) -> Lab {
        let folder = std::env::temp_dir().join(format!("mantel-down-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        register(&HOST, Path::new(env!("CARGO_BIN_EXE_mantel-downloads")), &folder).unwrap();
        let mut browser = Browser::start(&folder, changes);
        let worker = browser.target("service_worker", "/back.js");
        browser.target("page", "about:blank");
        std::thread::sleep(Duration::from_millis(1000));
        let site = serve();
        browser.eval(&worker, &format!("chrome.tabs.create({{ url: '{site}/' }}).then(() => 0)"));
        let page = browser.target("page", &site);
        let mut l = Lab { folder, browser, worker, page, site, engine: None, seen: Default::default(), opened: Default::default() };
        l.start();
        l
    }
    fn start(&mut self) {
        let (s, o) = (self.seen.clone(), self.opened.clone());
        let opens = Box::new(move |out: &Out| {
            o.lock().unwrap().push(out.clone());
            Ok(())
        });
        self.engine = Some(Engine::start(&HOST, Wishes::default(), opens, move |b, f| *s.lock().unwrap() = (b.all.clone(), f)).unwrap());
        let w = self.worker.clone();
        self.browser.eval(&w, "new Promise(r => setTimeout(() => { downloads.connect(); r(0); }, 300))");
    }
    fn get(&mut self, file: &str) {
        let (p, url) = (self.page.clone(), format!("{}/{file}", self.site));
        self.browser.eval(&p, &format!("(() => {{ const a = document.createElement('a'); a.href = '{url}'; a.download = ''; document.body.append(a); a.click(); }})()"));
    }
    fn face(&self) -> Face {
        self.seen.lock().unwrap().1
    }
    fn find(&self, name: &str) -> Option<Load> {
        self.seen.lock().unwrap().0.iter().find(|l| l.news.name == name).cloned()
    }
    fn state(&self, name: &str) -> Option<State> {
        self.find(name).map(|l| l.news.state)
    }
    fn call(&self, command: &str, id: u64) -> Value {
        let (to, from) = channel();
        self.engine.as_ref().unwrap().call(command, id, Box::new(move |o: Outcome| drop(to.send(json!(o)))));
        from.recv_timeout(Duration::from_secs(5)).unwrap()["status"].clone()
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        unregister(&HOST, &self.folder);
        self.browser.end();
        for _ in 0..40 {
            if std::fs::remove_dir_all(&self.folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
#[ignore = "needs Chrome for Testing"]
fn downloads_come_go_on_and_are_over() {
    if !hidden("downloads_come_go_on_and_are_over") {
        return;
    }
    let mut l = Lab::new("whole", ALLOWED);
    wait("the browser may tell", || l.face().allowed);
    l.engine.as_ref().unwrap().seen(true, false);
    l.get("harbour.zip");
    wait("it is there", || l.state("harbour.zip") == Some(State::Running));
    wait("its speed is known", || l.find("harbour.zip").is_some_and(|d| d.speed.is_some_and(|s| s > 100_000.0) && d.left().is_some()));
    let d = l.find("harbour.zip").unwrap();
    println!("{} of {:?}, {:?} bytes in a second", d.news.got, d.news.all, d.speed);
    assert_eq!(d.news.all, Some(LARGE as u64));
    assert_eq!(l.call("open", d.id), "failed", "it is not whole");

    assert_eq!(l.call("pause", d.id), "ok");
    wait("it waits", || l.state("harbour.zip") == Some(State::Paused));
    assert_eq!(l.call("resume", d.id), "ok");
    wait("it goes on", || l.state("harbour.zip") == Some(State::Running));
    // Another one, taken away again.
    l.get("garden.zip");
    wait("both are there", || l.state("garden.zip") == Some(State::Running));
    assert_eq!(l.call("cancel", l.find("garden.zip").unwrap().id), "ok");
    wait("it is gone", || l.find("garden.zip").is_none());

    // Nobody looks any more, and still the end is told.
    l.engine.as_ref().unwrap().seen(false, false);
    wait("it is done", || l.state("harbour.zip") == Some(State::Done));
    let d = l.find("harbour.zip").unwrap();
    assert!(d.told.is_some());
    assert_eq!(d.news.got, LARGE as u64);
    let file = d.news.path.clone().unwrap();
    assert_eq!(std::fs::metadata(&file).unwrap().len(), LARGE as u64);
    assert_eq!(l.call("show", d.id), "ok");
    assert_eq!(*l.opened.lock().unwrap(), [Out::Folder(file)]);
    wait("the notice is gone, because it was seen", || l.find("harbour.zip").is_none());

    // The other side hangs up in the middle.
    l.get("broken.zip");
    wait("it has failed", || l.state("broken.zip") == Some(State::Failed));
    // A small one is over at once.
    l.get("small.txt");
    wait("the small one", || l.state("small.txt") == Some(State::Done));
    // The person looks at the panel, so nothing is told.
    l.engine.as_ref().unwrap().seen(true, true);
    l.get("again.txt");
    wait("it is in the panel", || l.find("again.txt").is_some_and(|d| d.news.state == State::Done && d.told.is_none()));
    // No address in anything that was said.
    assert!(!format!("{:?}", l.seen.lock().unwrap().0).contains("127.0.0.1"));
}

#[test]
#[ignore = "needs Chrome for Testing"]
fn the_person_is_asked_by_the_browser() {
    if !hidden("the_person_is_asked_by_the_browser") {
        return;
    }
    let mut l = Lab::new("asked", &[]);
    wait("the browser may not tell", || l.face().refused);
    l.get("small.txt");
    std::thread::sleep(Duration::from_millis(500));
    assert!(l.find("small.txt").is_none(), "nothing is told before");
    l.engine.as_ref().unwrap().ask();
    let page = l.browser.target("page", "/allow.html");
    std::thread::sleep(Duration::from_millis(500));
    l.browser.shot(&page, "downloads-allow");
    let on = l.browser.eval(&page, "[...document.querySelectorAll('input')].map(i => i.checked)");
    assert_eq!(on, json!([false, false]));
    // A press as the browser wants it, then its own question.
    let s = l.browser.session(&page);
    let at = l.browser.eval(&page, "(r => [r.x + r.width / 2, r.y + r.height / 2])(document.getElementById('downloads').getBoundingClientRect())");
    let before = windows_of(l.browser.pid());
    for kind in ["mousePressed", "mouseReleased"] {
        l.browser.call("Input.dispatchMouseEvent", Some(&s), json!({ "type": kind, "x": at[0], "y": at[1], "button": "left", "clickCount": 1 }));
    }
    wait("the browser asks", || windows_of(l.browser.pid()).iter().any(|w| !before.contains(w)));
    assert!(!l.face().allowed);
    // It does not listen in the first moment, so that nobody answers by mistake.
    std::thread::sleep(Duration::from_millis(1500));
    let asks: Vec<_> = windows_of(l.browser.pid()).into_iter().filter(|w| !before.contains(w)).collect();
    println!("answered: {}", asks.iter().any(|w| press(*w, "Allow")));
    wait("the browser may tell", || l.face().allowed);
    assert_eq!(l.browser.eval(&page, "[...document.querySelectorAll('input')].map(i => i.checked)"), json!([true, false]));
    l.browser.shot(&page, "downloads-allowed");
    l.get("small.txt");
    wait("it is told", || l.state("small.txt").is_some() || l.state("small (1).txt").is_some());
    // Taken back.
    l.browser.eval(&page, "document.getElementById('downloads').click()");
    wait("it may not tell any more", || l.face().refused);
    // And allowed again, which the browser does not ask about a second time.
    let again = json!({ "expression": "chrome.permissions.request({ permissions: ['downloads'] })", "userGesture": true, "awaitPromise": true, "returnByValue": true });
    assert_eq!(l.browser.call("Runtime.evaluate", Some(&s), again)["result"]["value"], true);
    wait("it may tell again", || l.face().allowed);
    l.get("later.txt");
    wait("the end is told again", || l.state("later.txt") == Some(State::Done));
    // Asked twice, it is one window.
    for _ in 0..2 {
        let w = l.worker.clone();
        l.browser.eval(&w, "chrome.permissions.remove({ permissions: ['downloads'] }).then(() => 0)");
        wait("it may not tell", || l.face().refused);
        l.engine.as_ref().unwrap().ask();
        std::thread::sleep(Duration::from_millis(700));
    }
    let w = l.worker.clone();
    assert_eq!(l.browser.eval(&w, "chrome.windows.getAll({ windowTypes: ['popup'] }).then(all => all.length)"), 1);
}

#[test]
#[ignore = "needs Chrome for Testing"]
fn one_that_stands_still_has_no_speed() {
    if !hidden("one_that_stands_still_has_no_speed") {
        return;
    }
    let mut l = Lab::new("still", ALLOWED);
    wait("the browser may tell", || l.face().allowed);
    l.engine.as_ref().unwrap().seen(true, false);
    l.get("still.zip");
    wait("it is fast", || l.find("still.zip").is_some_and(|d| d.speed.is_some_and(|s| s > 100_000.0)));
    wait("nothing arrives any more", || l.find("still.zip").is_some_and(|d| d.news.state == State::Running && d.speed.is_some_and(|s| s < 20_000.0)));
}

#[test]
#[ignore = "needs Chrome for Testing"]
fn it_finds_its_way_back_after_the_module_was_away() {
    if !hidden("it_finds_its_way_back_after_the_module_was_away") {
        return;
    }
    let mut l = Lab::new("away", ALLOWED);
    wait("the browser may tell", || l.face().allowed);
    l.get("harbour.zip");
    wait("it is there", || l.state("harbour.zip") == Some(State::Running));
    // The program in between dies. What it had under way is not known any more, and then again.
    let ended = std::process::Command::new("taskkill").args(["/F", "/PID", &relay(l.browser.pid()).to_string()]).output().unwrap();
    assert!(ended.status.success());
    wait("nobody is there", || !l.face().joined && l.find("harbour.zip").is_none());
    let w = l.worker.clone();
    l.browser.eval(&w, "new Promise(r => setTimeout(() => { downloads.connect(); r(0); }, 300))");
    wait("it is there again", || l.state("harbour.zip") == Some(State::Running));
}

/// The program of ours that this browser has started.
fn relay(browser: u32) -> u32 {
    use mantel_browser::native::browser_of;
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    let (mut all, mut n) = (vec![0u32; 8192], 0);
    // SAFETY: the list is as large as said.
    unsafe { EnumProcesses(all.as_mut_ptr(), all.len() as u32 * 4, &mut n) }.unwrap();
    let name = |p: u32| {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::*;
        // SAFETY: the buffer is as large as said, and the process is closed.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p).ok()?;
            let (mut b, mut n) = ([0u16; 1024], 1024u32);
            let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n);
            let _ = CloseHandle(h);
            r.ok().map(|()| String::from_utf16_lossy(&b[..n as usize]))
        }
    };
    let ours = Path::new(env!("CARGO_BIN_EXE_mantel-downloads")).file_name().unwrap().to_string_lossy().into_owned();
    all.into_iter().take(n as usize / 4).find(|p| *p != 0 && name(*p).is_some_and(|n| n.ends_with(&ours)) && browser_of(*p) == Some(browser)).expect("the program in between")
}
/// The windows on this desktop that belong to our own browser and can be seen.
fn windows_of(process: u32) -> Vec<isize> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> BOOL {
        let (process, all) = unsafe { &mut *(to.0 as *mut (u32, Vec<isize>)) };
        let mut p = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
        if p == *process && unsafe { IsWindowVisible(h) }.as_bool() {
            all.push(h.0 as isize);
        }
        true.into()
    }
    let mut found = (process, vec![]);
    // SAFETY: the list lives through the call.
    let _ = unsafe { EnumWindows(Some(one), LPARAM(&raw mut found as isize)) };
    found.1
}
/// Presses a button of a window of our own browser through its accessibility, not with a pointer.
fn press(window: isize, name: &str) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::*;
    // SAFETY: only interfaces that count themselves.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(ui) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_ALL) else { return false };
        for _ in 0..10 {
            let Ok(root) = ui.ElementFromHandle(HWND(window as _)) else { return false };
            let what = ui.CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(name)).unwrap();
            if let Ok(b) = root.FindFirst(TreeScope_Descendants, &what) {
                if b.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).is_ok_and(|p| p.Invoke().is_ok()) {
                    return true;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }
}

/// Files from this computer: large ones slowly.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            std::thread::spawn(move || drop(answer(s)));
        }
    });
    site
}
fn answer(mut s: TcpStream) -> std::io::Result<()> {
    let (mut line, mut from, mut r) = (String::new(), 0, BufReader::new(s.try_clone()?));
    r.read_line(&mut line)?;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? <= 2 {
            break;
        }
        if let Some(v) = h.to_lowercase().strip_prefix("range: bytes=") {
            from = v.trim().split('-').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
        }
    }
    let path = line.split(' ').nth(1).unwrap_or_default();
    let size = match path {
        "/" => return write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 24\r\nConnection: close\r\n\r\n<!doctype html><p>Files."),
        p if p.ends_with(".txt") => 12,
        p if p.ends_with(".zip") => LARGE,
        _ => return write!(s, "HTTP/1.1 404 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
    };
    if from > 0 {
        write!(s, "HTTP/1.1 206 Part\r\nContent-Range: bytes {from}-{}/{size}\r\n", size - 1)?;
    } else {
        write!(s, "HTTP/1.1 200 OK\r\n")?;
    }
    write!(s, "Content-Type: application/octet-stream\r\nETag: \"1\"\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", size - from)?;
    let part = vec![b'.'; 30_000];
    while from < size {
        if path == "/broken.zip" && from > size / 8 {
            // Without the rest of it.
            return Ok(());
        }
        if path == "/still.zip" && from > size / 2 {
            std::thread::sleep(Duration::from_secs(60));
            return Ok(());
        }
        let n = part.len().min(size - from);
        s.write_all(&part[..n])?;
        from += n;
        std::thread::sleep(Duration::from_millis(if size > 100 { 50 } else { 0 }));
    }
    Ok(())
}
