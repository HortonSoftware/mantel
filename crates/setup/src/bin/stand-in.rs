//! Plays Mantel, its Core, Smooth and Toru for the tests, by the name it is called. It shows nothing: "hidden taskbar" is a file, and the
//! only window is one that Toru has as well and nobody can see. What it should do wrong stands in `how.txt` beside it.
#![windows_subsystem = "windows"]
use mantel_setup::places::Places;
use mantel_setup::procs;
use mantel_setup::running::{self, UP};
use mantel_setup::takeover::App;
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Me {
    p: Places,
    file: PathBuf,
    how: String,
    version: String,
    quit: HANDLE,
}

fn event(file: &Path) -> HANDLE {
    let id = file.to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    unsafe { CreateEventW(None, true, false, &HSTRING::from(format!("Local\\mantel-stand-in-{id:016x}"))) }.unwrap()
}
impl Me {
    fn log(&self, s: &str) {
        use std::io::Write;
        let path = self.p.root.as_ref().unwrap().join("log.txt");
        for _ in 0..50 {
            if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(f, "{s}");
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn wait(&self, time: u32) -> bool {
        unsafe { WaitForSingleObject(self.quit, time) == WAIT_OBJECT_0 }
    }
    fn hide(&self, note: &Path) {
        fs::create_dir_all(note.parent().unwrap()).unwrap();
        fs::write(note, "2").unwrap();
        procs::start(&self.p, &self.file, &format!("--guard {}", std::process::id()), None).unwrap();
    }
    /// Asks the other one with this file to end, and waits for it.
    fn ask_to_quit(&self) {
        unsafe { SetEvent(self.quit) }.unwrap();
        let until = Instant::now() + Duration::from_secs(1);
        while running::main_of(&self.file).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    fn guard(&self, id: u32, note: &Path) {
        if let Some(p) = procs::of(&self.file).into_iter().find(|p| p.id == id) {
            p.gone(Duration::from_secs(600));
        }
        if running::main_of(&self.file).is_none() {
            let _ = fs::remove_file(note);
        }
        std::thread::sleep(Duration::from_millis(60));
    }

    fn bar(&self, args: &[String]) -> i32 {
        let first = args.first().map_or("", String::as_str);
        let (note, config) = (self.p.hidden(), self.p.data().join("config.toml"));
        match first {
            "--version" => println!("Mantel {}", if self.how == "liar" { "9.9.9" } else { &self.version }),
            "--guard" => self.guard(args[1].parse().unwrap(), &note),
            "--quit" => self.ask_to_quit(),
            "--restore" => drop(fs::remove_file(note)),
            "--adopt" => {
                self.log("adopt");
                if self.how == "no-adopt" {
                    return 1;
                }
                if !config.exists() {
                    let _ = fs::create_dir_all(self.p.data());
                    return fs::copy(Path::new(&args[1]).join("config.toml"), config).is_err() as i32;
                }
            }
            "--forget" => {
                self.log(&args.join(" "));
                if args.len() > 1 {
                    let _ = fs::remove_file(config);
                }
            }
            _ => {
                if App::Smooth.runs(&self.p).is_some() {
                    self.log("both");
                    return 1;
                }
                if self.how == "dies" {
                    return 1;
                }
                // Whoever answers here would have to be of another version.
                if running::core(&self.p) {
                    self.log("old core");
                }
                self.hide(&note);
                if self.how != "no-core" {
                    procs::start(&self.p, &self.p.core(), "", None).unwrap();
                }
                if self.how == "mute" {
                    self.wait(INFINITE);
                    return 0;
                }
                if let Ok(name) = std::env::var(UP) {
                    unsafe {
                        if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) {
                            let _ = SetEvent(e);
                        }
                    }
                }
                if self.how == "opens" {
                    // For the person, and without saying where it is to start.
                    let other = self.p.root.as_ref().unwrap().join(r"Other\other.exe");
                    std::process::Command::new(other).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
                }
                if self.how == "hangs" {
                    unsafe {
                        let class = WNDCLASSW { lpfnWndProc: Some(door), lpszClassName: w!("MantelShellHost"), ..Default::default() };
                        RegisterClassW(&class);
                        CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
                    }
                    std::thread::sleep(Duration::from_secs(600));
                }
                if self.how == "falls" {
                    std::thread::sleep(Duration::from_millis(40));
                    return 101;
                }
                self.log(&format!("up {}", self.version));
                if self.how == "stuck" {
                    std::thread::sleep(Duration::from_secs(600));
                }
                self.wait(INFINITE);
                let _ = procs::ask(&self.p, &self.p.core(), "quit", Duration::from_secs(3), &[]);
                let _ = fs::remove_file(note);
            }
        }
        0
    }
    fn core(&self, args: &[String]) -> i32 {
        match args.first().map_or("", String::as_str) {
            "status" => return if procs::of(&self.file).len() > 1 { 0 } else { 3 },
            "busy" => print!("{}", fs::read_to_string(self.p.data().join("busy.txt")).unwrap_or_default()),
            "quit" => {
                unsafe { SetEvent(self.quit) }.unwrap();
                let until = Instant::now() + Duration::from_secs(1);
                while procs::of(&self.file).len() > 1 && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
            _ => {
                let _ = fs::create_dir_all(self.p.data());
                let _held = fs::OpenOptions::new().create(true).truncate(false).write(true).share_mode(0).open(self.p.data().join("core.lock"));
                self.wait(INFINITE);
            }
        }
        0
    }
    fn smooth(&self, args: &[String]) -> i32 {
        let note = self.p.local.join("Smooth").join("taskbar.txt");
        match args.first().map_or("", String::as_str) {
            "--guard" => self.guard(args[1].parse().unwrap(), &note),
            "--quit" => self.ask_to_quit(),
            _ => {
                if running::bar(&self.p) {
                    self.log("both");
                }
                self.log(&format!("smooth {}", args.join(" ")));
                self.hide(&note);
                if self.how == "stuck" {
                    std::thread::sleep(Duration::from_secs(600));
                }
                self.wait(INFINITE);
                if self.how == "slow" {
                    std::thread::sleep(Duration::from_millis(4500));
                }
                let _ = fs::remove_file(note);
            }
        }
        0
    }
    fn toru(&self, args: &[String]) -> i32 {
        if args.first().is_some_and(|a| a == "mcp") {
            self.wait(60_000);
            return 0;
        }
        self.log(&format!("toru {}", args.join(" ")));
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(door), lpszClassName: w!("WailsWebviewWindow"), ..Default::default() };
            RegisterClassW(&class);
            CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, w!("__wails_hidden_mainthread"), WS_DISABLED, 0, 0, 0, 0, None, None, None, None).unwrap();
            STUCK.store(self.how == "stuck", std::sync::atomic::Ordering::SeqCst);
            SLOW.store(self.how == "slow", std::sync::atomic::Ordering::SeqCst);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
        }
        0
    }
}
static STUCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SLOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
unsafe extern "system" fn door(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_CLOSE if STUCK.load(std::sync::atomic::Ordering::SeqCst) => LRESULT(0),
        WM_CLOSE if SLOW.swap(false, std::sync::atomic::Ordering::SeqCst) => {
            std::thread::sleep(Duration::from_millis(3000));
            DefWindowProcW(h, m, wp, lp)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn main() {
    let p = Places::current().unwrap();
    let file = std::env::current_exe().unwrap();
    // Without a scratch root it would stand among the real ones.
    if p.root.as_ref().is_none_or(|r| !file.starts_with(r)) {
        std::process::exit(2);
    }
    let beside = |n: &str| fs::read_to_string(file.with_file_name(n)).unwrap_or_default().trim().to_string();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let me = Me { how: beside("how.txt"), version: beside("version.txt"), quit: event(&file), p, file };
    let name = procs::name(&me.file);
    let starts = !args.first().is_some_and(|a| a.starts_with("--quit") || a == "quit" || a == "status" || a == "busy" || a.starts_with("--guard") || a.starts_with("--version"));
    if starts && !(name == "mantel.exe" && !args.is_empty()) {
        let _ = unsafe { ResetEvent(me.quit) };
    }
    std::process::exit(match name.as_str() {
        "mantel.exe" => me.bar(&args),
        "mantel-core.exe" => me.core(&args),
        "smooth.exe" => me.smooth(&args),
        "toru.exe" => me.toru(&args),
        // Anything that a person opens.
        "other.exe" => {
            std::thread::sleep(Duration::from_secs(60));
            0
        }
        _ => 2,
    });
}
