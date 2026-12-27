//! For tests with a real browser (Chrome for Testing, silent, with a scratch profile) on a desktop that nobody sees, in a job that ends
//! with the test. `MANTEL_TEST_CHROME` names its `chrome.exe`.
use crate::native::{test_host, Host, VARIABLE};
use mantel_protocol::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;

const PART: &str = "MANTEL_BROWSER_PART";

/// True on the hidden desktop. Called from elsewhere, it runs the test there in a process of its own, and is false once that went well.
pub fn hidden(test: &str) -> bool {
    if std::env::var(PART).is_ok_and(|p| p == test) {
        std::env::set_var(VARIABLE, host_of(test));
        mantel_kit::window::prepare_process();
        return true;
    }
    assert!(std::env::var("MANTEL_TEST_CHROME").is_ok_and(|c| Path::new(&c).is_file()), "MANTEL_TEST_CHROME has to name the chrome.exe of Chrome for Testing");
    std::env::set_var(PART, test);
    // SAFETY: every structure lives through its call, and the handles until the process ends.
    unsafe {
        let name = format!("mantel-lab-{}-{test}", std::process::id());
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
        std::env::set_var(VARIABLE, host_of(test));
        ["miniplayer", "downloads"].iter().for_each(|m| forget(&Host(m)));
        assert!(ended == WAIT_OBJECT_0 && code == 0, "{test} failed over there");
    }
    false
}
/// Takes the entry of a test out of the registry, whoever has written it.
pub fn forget(host: &Host) {
    assert!(test_host().is_some(), "only a made-up one");
    // SAFETY: the name lives through the call.
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"Software\Chromium\NativeMessagingHosts\{}", host.name()))) };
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
/// Puts the extension of Mantel into `folder`, made for a test: with other names for the hosts, pages from this computer, and
/// whatever else is to be changed, as file, text and new text.
pub fn extension(folder: &Path, changes: &[(&str, &str, &str)]) {
    let extension = folder.join("extension");
    std::fs::create_dir_all(&extension).unwrap();
    let test = test_host().unwrap();
    let (mini, down) = (format!("'{test}.miniplayer'"), format!("'{test}.downloads'"));
    let own = [
        ("manifest.json", "\"https://*.youtube.com/*\"", "\"https://*.youtube.com/*\", \"http://127.0.0.1/*\", \"http://localhost/*\""),
        ("back.js", "'mantel.miniplayer'", mini.as_str()),
        ("downloads.js", "'mantel.downloads'", down.as_str()),
    ];
    for f in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("extension")).unwrap().flatten() {
        let mut s = std::fs::read_to_string(f.path()).unwrap();
        for (file, a, b) in own.iter().chain(changes) {
            if f.file_name() == *file {
                assert_eq!(s.matches(a).count(), 1, "{a}");
                s = s.replace(a, b);
            }
        }
        std::fs::write(extension.join(f.file_name()), s).unwrap();
    }
}
/// A new profile in `folder`. `developer`: its developer mode is on.
pub fn prepare(folder: &Path, developer: bool) {
    let profile = folder.join("profile");
    std::fs::create_dir_all(profile.join("Default")).unwrap();
    std::fs::write(profile.join("Default").join("Preferences"), json!({ "extensions": { "ui": { "developer_mode": developer } }, "download": { "default_directory": folder.join("saved"), "prompt_for_download": false }, "profile": { "default_content_setting_values": { "automatic_downloads": 1 } } }).to_string()).unwrap();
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
    /// Makes the extension, see [`extension`], and starts a silent browser that has it.
    pub fn start(folder: &Path, changes: &[(&str, &str, &str)]) -> Browser {
        extension(folder, changes);
        prepare(folder, true);
        Browser::open(folder, true)
    }
    /// The browser with the profile in `folder`. `load`: it is told where the extension is. Otherwise it knows that from before, or not at all.
    pub fn open(folder: &Path, load: bool) -> Browser {
        let profile = folder.join("profile");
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
            .args(load.then(|| format!("--load-extension={}", folder.join("extension").display())))
            // Only for `load`.
            .args((!load).then_some("--enable-unsafe-extension-debugging"))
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
    /// As a person closes it, with everything written down.
    pub fn quit(&mut self) {
        self.next += 1;
        let _ = self.write.write_all(format!("{}\0", json!({ "id": self.next, "method": "Browser.close" })).as_bytes());
        let until = Instant::now() + Duration::from_secs(10);
        while self.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < until, "it does not close");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    pub fn has(&mut self, kind: &str, part: &str) -> bool {
        let all = self.call("Target.getTargets", None, json!({}));
        all["targetInfos"].as_array().unwrap().iter().any(|t| t["type"] == kind && t["url"].as_str().unwrap().contains(part))
    }
    /// What "Load unpacked" does once a folder is chosen.
    pub fn load(&mut self, folder: &Path) {
        self.call("Extensions.loadUnpacked", None, json!({ "path": folder.join("extension") }));
    }
    pub fn end(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
    /// The page as the browser paints it.
    pub fn shot(&mut self, target: &str, name: &str) {
        let s = self.session(target);
        let r = self.call("Page.captureScreenshot", Some(&s), json!({ "format": "png" }));
        std::fs::write(pics().join(format!("{name}.png")), base64(r["data"].as_str().unwrap())).unwrap();
    }
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn call(&mut self, method: &str, session: Option<&str>, params: Value) -> Value {
        self.next += 1;
        if std::env::var_os("MANTEL_BROWSER_TRACE").is_some() {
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
    pub fn target(&mut self, kind: &str, part: &str) -> String {
        for _ in 0..200 {
            let all = self.call("Target.getTargets", None, json!({}));
            if let Some(t) = all["targetInfos"].as_array().unwrap().iter().find(|t| t["type"] == kind && t["url"].as_str().unwrap().contains(part)) {
                return t["targetId"].as_str().unwrap().into();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("no {kind} {part}")
    }
    pub fn session(&mut self, target: &str) -> String {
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

pub fn pics() -> PathBuf {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pics");
    std::fs::create_dir_all(&p).unwrap();
    p
}
fn base64(s: &str) -> Vec<u8> {
    let digit = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|d| *d == c).map(|p| p as u32);
    let d: Vec<u32> = s.bytes().filter_map(digit).collect();
    d.chunks(4).flat_map(|c| (0..c.len() - 1).map(|i| ((c[i] << (2 + 2 * i)) | (c[i + 1] >> (4 - 2 * i))) as u8)).collect()
}
