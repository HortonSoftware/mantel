//! Real programs with real windows, on a desktop that nobody sees. The programs are copies of this very file under other names, and all
//! of them end with the job that they are in. `cargo test -p mantel-workspaces --test windows -- <name>` runs those with that name.
use mantel_workspaces::desk::{Real, World};
use mantel_workspaces::geom::{area, Area, Screen};
use mantel_workspaces::matching::{Seen, Target};
use mantel_workspaces::set::{State, What};
use mantel_workspaces::store::Store;
use mantel_workspaces::watch::{start, Pace};
use mantel_workspaces::work::Work;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PART: &str = "MANTEL_WORKSPACES_PART";
type Test = (&'static str, fn(&Lab));
const TESTS: [Test; 5] = [
    ("a_window_goes_where_it_is_told", a_window_goes_where_it_is_told),
    ("a_set_comes_back_after_everything_was_closed", a_set_comes_back_after_everything_was_closed),
    ("what_is_there_is_used_and_not_opened_twice", what_is_there_is_used_and_not_opened_twice),
    ("windows_that_are_moved_are_heard_of", windows_that_are_moved_are_heard_of),
    ("one_that_never_shows_a_window_has_an_end", one_that_never_shows_a_window_has_an_end),
];

fn main() {
    let me = std::env::current_exe().unwrap();
    let name = me.file_stem().unwrap().to_string_lossy().into_owned();
    if matches!(name.as_str(), "boat" | "splash" | "late" | "single" | "still" | "mute") {
        mantel_kit::window::prepare_process();
        return program(&name).unwrap();
    }
    if let Ok(part) = std::env::var(PART) {
        mantel_kit::window::prepare_process();
        let t = TESTS.iter().find(|t| t.0 == part).unwrap();
        return (t.1)(&Lab::new(&me));
    }
    let wanted: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).collect();
    let mut bad = 0;
    for (name, _) in TESTS.iter().filter(|t| wanted.is_empty() || wanted.iter().any(|w| t.0.contains(w.as_str()))) {
        let well = elsewhere(&me, name);
        println!("test {name} ... {}", if well { "ok" } else { "FAILED" });
        bad += !well as i32;
    }
    std::process::exit(bad);
}

/// Runs one test in a process of its own on a hidden desktop. Whatever it starts lands there too, and ends with it.
fn elsewhere(me: &Path, test: &str) -> bool {
    std::env::set_var(PART, test);
    // SAFETY: every structure lives through its call, and the handles until this process ends.
    unsafe {
        let name = format!("mantel-workspaces-{}-{test}", std::process::id());
        let _desktop = CreateDesktopW(&HSTRING::from(&name), None, None, Default::default(), GENERIC_ALL.0, None).unwrap();
        let job = CreateJobObjectW(None, None).unwrap();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).unwrap();
        let mut desk: Vec<u16> = format!("winsta0\\{name}\0").encode_utf16().collect();
        let mut line: Vec<u16> = format!("\"{}\"\0", me.display()).encode_utf16().collect();
        use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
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
        let ended = WaitForSingleObject(p.hProcess, 120_000);
        let mut code = 1;
        let _ = GetExitCodeProcess(p.hProcess, &mut code);
        let _ = TerminateJobObject(job, 1);
        // Its folder can only go when nothing runs from it any more.
        let dir = folder(p.dwProcessId);
        for _ in 0..40 {
            if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        ended == WAIT_OBJECT_0 && code == 0
    }
}
fn folder(pid: u32) -> PathBuf {
    std::env::temp_dir().join(format!("mantel-workspaces-lab-{pid}"))
}

// The small programs.

const MORE: u32 = WM_APP + 1;
const BIG: WINDOW_STYLE = WS_OVERLAPPEDWINDOW;

unsafe extern "system" fn procedure(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        // One more window, asked for by a second start.
        MORE => {
            let _ = open("Single two", BIG, area(60, 60, 500, 400));
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: it is ours.
            let _ = unsafe { DestroyWindow(w) };
            LRESULT(0)
        }
        // SAFETY: as it came.
        _ => unsafe { DefWindowProcW(w, m, wp, lp) },
    }
}
fn open(title: &str, style: WINDOW_STYLE, a: Area) -> Result<HWND> {
    // SAFETY: the class is registered by `program` on this thread.
    unsafe {
        let w = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Mantel.Test"), &HSTRING::from(title), style, a.x, a.y, a.w, a.h, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
        let _ = ShowWindow(w, SW_SHOWNA);
        Ok(w)
    }
}
fn pump(until: Option<Duration>) {
    let end = until.map(|d| Instant::now() + d);
    let mut m = MSG::default();
    // SAFETY: the message lives through every call.
    unsafe {
        while end.is_none_or(|e| Instant::now() < e) {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = DispatchMessageW(&m);
            }
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}
fn program(kind: &str) -> Result<()> {
    let first = area(200, 150, 620, 440);
    // SAFETY: every window is ours, and so is the class.
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: GetModuleHandleW(None)?.into(), lpszClassName: w!("Mantel.Test"), ..Default::default() };
        RegisterClassW(&class);
        match kind {
            "boat" => {
                let document = std::env::args().nth(1).map(|d| Path::new(&d).file_name().unwrap().to_string_lossy().into_owned());
                open(&document.map_or("Boat".into(), |d| format!("{d} - Boat")), BIG, first)?;
            }
            "splash" => {
                let s = open("Splash", WS_POPUP, area(500, 300, 300, 200))?;
                pump(Some(Duration::from_millis(900)));
                let w = open("Splash main", BIG, first)?;
                let _ = DestroyWindow(s);
                pump(Some(Duration::from_millis(500)));
                // Where it was the last time, it thinks.
                let _ = SetWindowPos(w, None, 20, 20, 500, 380, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            "late" => {
                pump(Some(Duration::from_millis(1200)));
                let w = open("Loading", BIG, first)?;
                pump(Some(Duration::from_millis(600)));
                let _ = SetWindowTextW(w, w!("Harbour - Late"));
            }
            "single" => {
                if let Ok(w) = FindWindowW(w!("Mantel.Test"), w!("Single one")) {
                    let _ = PostMessageW(Some(w), MORE, WPARAM(0), LPARAM(0));
                    return Ok(());
                }
                open("Single one", BIG, first)?;
            }
            "still" => {
                open("Still", WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU, area(300, 200, 420, 320))?;
            }
            _ => {}
        }
    }
    pump(None);
    Ok(())
}

// What the tests do with them.

struct Lab {
    dir: PathBuf,
    real: Arc<Real>,
    screens: Vec<Screen>,
}
impl Lab {
    fn new(me: &Path) -> Lab {
        let dir = folder(std::process::id());
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["boat", "splash", "late", "single", "still", "mute"] {
            std::fs::copy(me, dir.join(format!("{n}.exe"))).unwrap();
        }
        let real = Arc::new(Real::default());
        Lab { dir, screens: real.screens(), real }
    }
    fn run(&self, name: &str, args: &[&Path]) {
        let args = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        self.real.start(&What::Program { path: self.dir.join(format!("{name}.exe")).to_string_lossy().into_owned(), args, folder: None }).unwrap();
    }
    fn all(&self) -> Vec<Seen> {
        self.real.windows()
    }
    fn find(&self, title: &str) -> Option<Seen> {
        self.all().into_iter().find(|s| s.title == title)
    }
    fn wait(&self, title: &str) -> Seen {
        wait(title, || self.find(title).is_some());
        self.find(title).unwrap()
    }
    /// On the main screen, in parts of its size.
    fn at(&self, x: f32, y: f32, w: f32, h: f32) -> Target {
        let s = self.screens.iter().find(|s| s.main).unwrap();
        let p = |v: f32, of: i32| (v * of as f32) as i32;
        Target { area: area(s.work.x + p(x, s.work.w), s.work.y + p(y, s.work.h), p(w, s.work.w), p(h, s.work.h)), state: State::Normal, hidden: false, screen: s.area }
    }
    fn put(&self, title: &str, t: Target) {
        let w = self.wait(title).window;
        self.real.put(w, &t).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !self.find(title).is_some_and(|s| t.met(&s)) {
            assert!(Instant::now() < until, "{title} is {:?} and not {t:?}", self.find(title));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn close(&self) {
        for s in self.all() {
            // SAFETY: windows of our own small programs, the only ones on this desktop.
            let _ = unsafe { PostMessageW(Some(HWND(s.window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        wait("all to close", || self.all().is_empty());
    }
    fn work(&self) -> Arc<Work> {
        Work::start(Store::open(&self.dir.join("data")).unwrap(), self.real.clone())
    }
}
fn wait(what: &str, f: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < until, "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn done(w: &Work) {
    let until = Instant::now() + Duration::from_secs(90);
    while w.going().is_some() {
        assert!(Instant::now() < until, "it has no end");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn a_window_goes_where_it_is_told(l: &Lab) {
    assert!(l.all().is_empty(), "{:?}", l.all());
    l.run("boat", &[]);
    let s = l.wait("Boat");
    assert_eq!((s.state, s.hidden, s.lofty, s.away, s.held), (State::Normal, false, false, false, false));
    let t = l.at(0.1, 0.1, 0.4, 0.5);
    l.put("Boat", t);
    assert_eq!(l.wait("Boat").area, t.area, "what can be seen of it is where it should be, without its shadow");
    l.put("Boat", Target { state: State::Max, ..t });
    l.put("Boat", Target { state: State::Max, hidden: true, ..t });
    // From there it comes back as it was.
    assert_eq!((l.wait("Boat").state, l.wait("Boat").hidden), (State::Max, true));
    l.put("Boat", Target { hidden: true, ..t });
    l.put("Boat", t);
    // Onto every screen, large and small.
    for s in &l.screens {
        let a = area(s.work.x + 40, s.work.y + 40, s.work.w / 2, s.work.h / 2);
        for state in [State::Normal, State::Max] {
            l.put("Boat", Target { area: a, state, hidden: false, screen: s.area });
        }
    }
    // One that cannot be made larger keeps its size.
    l.run("still", &[]);
    let old = l.wait("Still").area;
    let w = l.wait("Still").window;
    l.real.put(w, &t).unwrap();
    wait("its corner", || l.find("Still").is_some_and(|s| (s.area.x, s.area.y) == (t.area.x, t.area.y)));
    let new = l.wait("Still").area;
    assert_eq!((new.w, new.h), (old.w, old.h));
}

fn a_set_comes_back_after_everything_was_closed(l: &Lab) {
    let doc = l.dir.join("Plan of the harbour.txt");
    std::fs::write(&doc, "x").unwrap();
    l.run("boat", &[&doc]);
    l.wait("Plan of the harbour.txt - Boat");
    l.run("boat", &[]);
    for n in ["splash", "late", "single", "still"] {
        l.run(n, &[]);
    }
    l.wait("Single one");
    l.run("single", &[]);
    for t in ["Splash main", "Harbour - Late", "Single two", "Boat", "Still"] {
        l.wait(t);
    }
    // Until the one with the splash screen has put itself where it likes to be.
    std::thread::sleep(Duration::from_millis(800));
    let places = [
        ("Plan of the harbour.txt - Boat", l.at(0.0, 0.0, 0.5, 0.5)),
        ("Boat", l.at(0.5, 0.0, 0.5, 0.5)),
        ("Splash main", l.at(0.0, 0.5, 0.3, 0.5)),
        ("Harbour - Late", l.at(0.3, 0.5, 0.3, 0.5)),
        ("Single one", l.at(0.6, 0.5, 0.2, 0.4)),
        ("Single two", Target { state: State::Max, ..l.at(0.2, 0.2, 0.5, 0.5) }),
    ];
    for (title, t) in places {
        l.put(title, t);
    }
    l.put("Boat", Target { hidden: true, ..places[1].1 });
    let still = l.wait("Still").area;
    let w = l.work();
    let id = w.make("Work").unwrap();
    let set = w.look(|s| s.get(id).cloned()).unwrap();
    assert_eq!(set.items.len(), 7);
    let with: Vec<_> = set.items.iter().filter(|i| matches!(&i.what, What::Program { args, .. } if !args.is_empty())).collect();
    assert!(with.len() == 1 && with[0].title.starts_with("Plan"), "only the document comes with the program");
    l.close();

    let begun = Instant::now();
    let watch = start(w.clone(), None, Pace::default());
    assert!(watch.is_some());
    w.open(id).unwrap();
    done(&w);
    println!("  all seven after {} ms", begun.elapsed().as_millis());
    assert_eq!(w.note(), None);
    for (title, t) in places {
        let t = if title == "Boat" { Target { hidden: true, ..t } } else { t };
        // The two windows of one program have the same rights to both places.
        if !title.starts_with("Single") {
            assert!(t.met(&l.wait(title)), "{title}: {:?} for {t:?}", l.wait(title));
        }
    }
    let singles: Vec<State> = l.all().into_iter().filter(|s| s.title.starts_with("Single")).map(|s| s.state).collect();
    assert!(singles.len() == 2 && singles.contains(&State::Max) && singles.contains(&State::Normal), "{singles:?}");
    assert_eq!((l.wait("Still").area, l.all().len()), (still, 7));
}

fn what_is_there_is_used_and_not_opened_twice(l: &Lab) {
    for n in ["boat", "late"] {
        l.run(n, &[]);
    }
    l.wait("Harbour - Late");
    let (a, b) = (l.at(0.1, 0.1, 0.4, 0.4), l.at(0.5, 0.3, 0.4, 0.4));
    l.put("Boat", a);
    l.put("Harbour - Late", b);
    let w = l.work();
    let id = w.make("Work").unwrap();
    l.put("Boat", b);
    l.put("Harbour - Late", Target { state: State::Max, ..a });
    let before: Vec<isize> = l.all().iter().map(|s| s.window).collect();
    let begun = Instant::now();
    w.open(id).unwrap();
    done(&w);
    println!("  both moved after {} ms", begun.elapsed().as_millis());
    assert!(a.met(&l.wait("Boat")) && b.met(&l.wait("Harbour - Late")));
    let after: Vec<isize> = l.all().iter().map(|s| s.window).collect();
    assert!(after.len() == 2 && after.iter().all(|w| before.contains(w)));
}

fn windows_that_are_moved_are_heard_of(l: &Lab) {
    let w = l.work();
    let kept = l.dir.join("data").join("days.bin");
    // A desktop that nobody sees has no window in front, so the test says that somebody is there.
    let watch = start(w.clone(), Some(1), Pace { keep: 300, offer: 600_000, awake: || true }).unwrap();
    l.run("boat", &[]);
    l.wait("Boat");
    std::thread::sleep(Duration::from_millis(600));
    assert!(!kept.exists(), "a window that only opens has to be used first");
    let t = l.at(0.1, 0.1, 0.4, 0.4);
    l.put("Boat", Target { hidden: true, ..t });
    wait("it to be written", || kept.exists());
    drop(watch);
    let written = std::fs::read(&kept).unwrap();
    l.put("Boat", t);
    l.put("Boat", Target { hidden: true, ..t });
    std::thread::sleep(Duration::from_millis(700));
    assert!(std::fs::read(&kept).unwrap() == written, "nobody listens any more");
}

fn one_that_never_shows_a_window_has_an_end(l: &Lab) {
    l.run("boat", &[]);
    l.wait("Boat");
    let w = l.work();
    let id = w.make("Work").unwrap();
    let mut set = w.look(|s| s.get(id).cloned()).unwrap();
    set.items[0].what = What::Program { path: l.dir.join("mute.exe").to_string_lossy().into_owned(), args: vec![], folder: None };
    set.items[0].program.path = l.dir.join("mute.exe").to_string_lossy().into_owned();
    set.items[0].name = "Mute".into();
    w.save(set).unwrap();
    let begun = Instant::now();
    w.open(id).unwrap();
    done(&w);
    println!("  given up after {} ms", begun.elapsed().as_millis());
    assert!(w.note().is_some_and(|n| n.contains("Mute")), "{:?}", w.note());
}
