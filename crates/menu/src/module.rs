//! The menu as a module of Core: its settings, and the command with which another program asks for one.
use crate::desk::{self, Around, Door, Settings, Setup, Wanted};
use crate::explorer::Nowhere;
use crate::hook::Real;
use crate::pidl::{Pidl, What};
use mantel_protocol::look::Look;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::names::{ModuleState, Modules};
use mantel_protocol::phone::ToPhone;
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use serde::Deserialize;
use std::error::Error;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Threading::{CreateProcessW, CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_CONSOLE, PROCESS_INFORMATION, STARTUPINFOW};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const SHORT: Duration = Duration::from_secs(5);
/// The module that sends files.
const SEND: &str = "send";
/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

pub fn settings(data: &Value) -> Settings {
    let hidden = data["hidden"].as_array().into_iter().flatten().filter_map(|v| Some(v.as_str()?.to_string())).collect();
    Settings { on: data["on"].as_bool().unwrap_or(false), hidden }
}

/// What `show` is given: either things that all lie in one folder, or a folder for its own menu.
#[derive(Deserialize)]
struct Show {
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    folder: Option<String>,
    x: i32,
    y: i32,
    #[serde(default)]
    extended: bool,
}
fn what(s: &Show) -> Option<What> {
    // Only what is there with its whole name, so nothing else can be meant.
    let one = |p: &String| Some(p).filter(|p| Path::new(p).is_absolute() && Path::new(p).exists()).and_then(|p| Pidl::parse(p));
    match &s.folder {
        Some(f) if s.paths.is_empty() => one(f).map(What::background),
        None if !s.paths.is_empty() => What::items(&s.paths.iter().map(one).collect::<Option<Vec<_>>>()?),
        _ => None,
    }
}

struct Side {
    door: Door,
    module: String,
    phone: Arc<ToPhone>,
}
impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        conn.subscribe(names::MODULES);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, conn: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if self.phone.changed(conn, topic, data) {
            self.door.can_phone(self.phone.there());
        }
        if topic == names::LOOK {
            self.door.look(Look::read(data));
        } else if topic == names::MODULES {
            let all = Modules::deserialize(&**data).unwrap_or_default();
            self.door.can_send(all.get(SEND).is_some_and(|m| m.state == ModuleState::On));
        } else if topic == names::settings_topic(&self.module) {
            self.door.settings(settings(data));
        }
    }
    fn topic_closed(&self, _: &Connection, topic: &str, _: &str, _: &str) {
        if self.phone.closed(topic) {
            self.door.can_phone(false);
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        if call.command != "show" {
            return reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "The menu has no such command."));
        }
        let Ok(show) = Show::deserialize(&call.input) else { return reply.finish(Outcome::failed("failed", "It is not clear what the menu is for.")) };
        if quiet() {
            return reply.finish(Outcome::unavailable("No menu is shown in a test."));
        }
        let door = self.door.clone();
        // The shell is asked for the things, and they may lie on a computer that sleeps.
        crate::explorer::away(move || match what(&show) {
            Some(what) => {
                let done = Box::new(move |shown| reply.finish(if shown { Outcome::ok(Value::Null) } else { Outcome::failed("failed", "The menu could not be made.") }));
                door.show(Wanted { what, at: (show.x, show.y), extended: show.extended, place: Arc::new(Nowhere), done });
            }
            None => reply.finish(Outcome::failed("failed", "These things are not there, or not all in one folder.")),
        });
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
    }
    fn unsubscribe(&self, _: &Connection, _: &str) {}
    fn visible(&self, _: &Connection, _: Vec<ItemRef>) {}
    fn stop(&self, conn: &Connection, _: Stop) {
        self.door.quit();
        conn.close();
    }
    fn ended(&self, _: &Connection, _: Ended) {
        self.door.quit();
    }
}

type Line = Arc<OnceLock<Connection>>;
/// The real computer, and Core.
struct Computer {
    core: Line,
    module: String,
    phone: Arc<ToPhone>,
}
impl Around for Computer {
    fn front(&self, w: HWND) {
        desk::front(w);
    }
    fn copy(&self, text: &str) {
        let _ = copy(text);
    }
    fn terminal(&self, folder: PathBuf) {
        // The folder is never part of the line: a semicolon in its name would begin a second command there. Outside of our job, or the
        // terminal would close with the module.
        let new = Command::new("wt.exe").args(["-d", "."]).current_dir(&folder).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn();
        if new.is_err() {
            let _ = powershell(&folder);
        }
    }
    fn open(&self, address: &'static str) {
        // SAFETY: the text lives through the call.
        unsafe { ShellExecuteW(None, None, &HSTRING::from(address), None, None, SW_SHOWNORMAL) };
    }
    fn send(&self, paths: Vec<PathBuf>) {
        let Some(c) = self.core.get().cloned() else { return };
        let paths: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
        // Choosing the entry is the word of the person. The code for the other side is then in its window.
        let call = Call::new(SEND, "send", json!({ "paths": paths })).confirmed();
        c.clone().call_then(call, move |u| {
            if matches!(u, Update::Done(Outcome::Ok { .. })) {
                c.call_then(Call::new(SEND, "open", json!({ "page": "send" })), |_| {});
            }
        });
    }
    fn to_phone(&self, paths: Vec<PathBuf>) {
        // The module Phone shows how it goes.
        self.phone.send(&paths, |_| {});
    }
    fn hidden(&self, all: Vec<String>) {
        if let Some(c) = self.core.get() {
            c.call_then(Call::new(names::CORE, names::SETTINGS_SET, json!({ "module": self.module, "key": "hidden", "value": all })), |_| {});
        }
    }
}
/// Not with [`Command`]: that hands on our own input, which is at its end, and the window would close at once.
fn powershell(folder: &Path) -> windows::core::Result<()> {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let program = HSTRING::from(format!(r"{windows}\System32\WindowsPowerShell\v1.0\powershell.exe"));
    let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut p = PROCESS_INFORMATION::default();
    // SAFETY: the texts and structures live through the call, and both handles are ours to close.
    unsafe {
        CreateProcessW(&program, None, None, None, false, CREATE_NEW_CONSOLE | CREATE_BREAKAWAY_FROM_JOB, None, &HSTRING::from(folder), &start, &mut p)?;
        let _ = CloseHandle(p.hThread);
        CloseHandle(p.hProcess)
    }
}
fn copy(text: &str) -> windows::core::Result<()> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is as large as the text, and belongs to Windows once it is on the clipboard.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2)?;
        let p = GlobalLock(h) as *mut u16;
        if p.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
        let _ = GlobalUnlock(h);
        // Another program may have it open just now.
        let open = (0..10).any(|i| {
            std::thread::sleep(Duration::from_millis(10 * i.min(1)));
            OpenClipboard(None).is_ok()
        });
        if !open {
            return Err(windows::core::Error::from_thread());
        }
        let r = EmptyClipboard().and_then(|_| SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0))));
        let _ = CloseClipboard();
        r.map(|_| ())
    }
}
/// In a test nothing of the computer is listened to, and nothing is shown.
fn quiet() -> bool {
    std::env::var_os("MANTEL_TEST").is_some()
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let core: Line = Arc::default();
    let phone = Arc::<ToPhone>::default();
    let around = Box::new(Computer { core: core.clone(), module: launch.module.clone(), phone: phone.clone() });
    let setup = Setup { program: std::env::current_exe()?, env: vec![], folder: Path::new(&launch.data).join("warm"), around, hands: (!quiet()).then_some(|| Box::new(Real)), real: true, warm: false };
    let failed: Arc<Mutex<Option<Box<dyn Error + Send + Sync>>>> = Arc::default();
    let f = failed.clone();
    desk::run(setup, move |door| {
        let opened = (|| -> Result<Connection, Box<dyn Error + Send + Sync>> {
            let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
            let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
            let side = Side { door: door.clone(), module: launch.module.clone(), phone };
            Ok(Connection::open(stream.ends()?, &Hello::new("Right-click menu", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?)
        })();
        match opened {
            Ok(c) => drop(core.set(c)),
            Err(e) => {
                *f.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                door.quit();
            }
        }
    })?;
    let why = failed.lock().unwrap_or_else(|e| e.into_inner()).take();
    why.map_or(Ok(()), |e| Err(e as Box<dyn Error>))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_of_the_manifest_are_the_ones_that_are_read() {
        let (m, found) = Manifest::read(MANIFEST).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let all: serde_json::Map<String, Value> = m.settings.iter().map(|s| (s.key.clone(), s.default.clone())).collect();
        assert_eq!((all.len(), settings(&Value::Object(all))), (2, Settings::default()), "it is off until the person wants it");
        assert_eq!(settings(&json!({ "on": true, "hidden": ["Print", 3] })), Settings { on: true, hidden: vec!["Print".into()] });
        assert_eq!(settings(&json!({ "on": "yes" })), Settings::default());
    }
    #[test]
    fn a_menu_is_only_made_for_things_that_are_there() {
        let _apart = crate::explorer::Apart::new();
        let dir = std::env::temp_dir().join(format!("mantel-menu-show-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("harbour")).unwrap();
        std::fs::write(dir.join("sail.txt"), "").unwrap();
        let path = |s: &str| dir.join(s).to_string_lossy().into_owned();
        let of = |v: Value| what(&serde_json::from_value(v).unwrap());
        let two = of(json!({ "paths": [path("harbour"), path("sail.txt")], "x": 0, "y": 0 })).unwrap();
        assert_eq!(two.paths(), [dir.join("harbour"), dir.join("sail.txt")]);
        assert!(of(json!({ "folder": path("harbour"), "x": 0, "y": 0 })).unwrap().items.is_empty());
        assert!(!two.only_files(), "one is a folder");
        std::fs::write(dir.join("boat.zip"), "").unwrap();
        assert!(of(json!({ "paths": [path("boat.zip"), path("sail.txt")], "x": 0, "y": 0 })).unwrap().only_files());
        assert!(!of(json!({ "folder": path("harbour"), "x": 0, "y": 0 })).unwrap().only_files());
        assert!(of(json!({ "paths": [path("gone.txt")], "x": 0, "y": 0 })).is_none());
        assert!(of(json!({ "paths": ["sail.txt"], "x": 0, "y": 0 })).is_none(), "from where?");
        assert!(of(json!({ "paths": [path("harbour")], "folder": path("harbour"), "x": 0, "y": 0 })).is_none());
        assert!(of(json!({ "x": 0, "y": 0 })).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
