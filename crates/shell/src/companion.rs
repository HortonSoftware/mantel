//! Core beside the bar: a program of its own, which this one starts and otherwise only talks to. Neither takes the other down.
//! It ends when the person quits Mantel. If the bar crashes, Core stays, and the next bar finds it.
use crate::ext::Client;
use smooth_platform::util;
use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject, CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};

const PROGRAM: &str = "mantel-core.exe";
/// Core gives its modules five seconds. `--quit` waits ten for all of it.
const PATIENCE: Duration = Duration::from_millis(6500);

/// When Core is started again after a crash.
#[derive(Clone, Copy)]
struct Again {
    /// Whoever ran this long is not crashing in circles.
    steady: Duration,
    waits: [Duration; 2],
}
const AGAIN: Again = Again { steady: Duration::from_secs(600), waits: [Duration::from_secs(1), Duration::from_secs(5)] };

impl Again {
    /// How long to wait, or nothing if it is not to come again. An end that was meant is left alone, and so is "Core runs already".
    fn after(self, code: u32, lived: Duration, crashes: &mut usize) -> Option<Duration> {
        if code != crate::guard::PANIC && code < 0xC000_0000 {
            return None;
        }
        *crashes = if lived >= self.steady { 1 } else { *crashes + 1 };
        self.waits.get(*crashes - 1).copied()
    }
}

#[derive(Default)]
struct Now {
    /// A thread looks after it.
    kept: bool,
    process: Option<OwnedHandle>,
    /// The person has quit.
    over: bool,
}

pub struct Companion {
    program: Option<PathBuf>,
    now: Arc<(Mutex<Now>, Condvar)>,
}

fn lock(now: &(Mutex<Now>, Condvar)) -> MutexGuard<'_, Now> {
    now.0.lock().unwrap_or_else(|e| e.into_inner())
}

impl Companion {
    /// Knows where Core is, and starts nothing yet.
    pub fn new() -> Companion {
        let has = |k: &str| std::env::var_os(k).is_some();
        // With a data folder of its own and the pipe of everybody, it would be the Core of the wrong bar.
        let astray = has("MANTEL_HOME") && !has(mantel_protocol::pipe::PIPE_VARIABLE);
        let folder = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        Companion { program: folder.filter(|_| !astray).and_then(|f| beside(&f)), now: Default::default() }
    }
    pub fn there(&self) -> bool {
        self.program.is_some()
    }

    /// Unless it runs, or is about to.
    pub fn start(&self) {
        if let Some(p) = self.program.clone() {
            self.keep(AGAIN, move || Command::new(&p));
        }
    }

    fn keep(&self, again: Again, command: impl Fn() -> Command + Send + 'static) {
        let mut n = lock(&self.now);
        if n.kept || n.over {
            return;
        }
        n.kept = true;
        drop(n);
        let now = self.now.clone();
        util::thread("core", move || {
            let mut crashes = 0;
            loop {
                let mut n = lock(&now);
                if n.over {
                    break;
                }
                let Ok(mut child) = spawn(&command) else { break };
                n.process = child.as_handle().try_clone_to_owned().ok();
                drop(n);
                let began = Instant::now();
                let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(0) as u32;
                let mut n = lock(&now);
                n.process = None;
                let Some(wait) = again.after(code, began.elapsed(), &mut crashes) else { break };
                drop(now.1.wait_timeout_while(n, wait, |n| !n.over));
            }
            lock(&now).kept = false;
        });
    }

    /// The person quits. Core ends its modules, and is only ended by force if it does not answer.
    pub fn quit(&self, client: &Client) {
        let until = Instant::now() + PATIENCE;
        let process = {
            let mut n = lock(&self.now);
            n.over = true;
            n.process.take()
        };
        self.now.1.notify_all();
        // One that has only just been started will listen in a moment. Without one, nobody waits for it.
        let answered = client.quit_core(if process.is_some() { until } else { Instant::now() }, until);
        if let Some(p) = process {
            let h = HANDLE(p.as_raw_handle());
            let left = if answered { until.saturating_duration_since(Instant::now()) } else { Duration::ZERO };
            // SAFETY: the handle is ours and open.
            unsafe {
                if WaitForSingleObject(h, left.as_millis() as u32) != WAIT_OBJECT_0 {
                    let _ = TerminateProcess(h, 1);
                }
            }
        }
    }
}

fn beside(folder: &Path) -> Option<PathBuf> {
    Some(folder.join(PROGRAM)).filter(|p| p.is_file())
}

/// Outside of any job, because whoever closes that ends everything in it. A job can forbid it; then Core is in it like the bar.
fn spawn(command: &impl Fn() -> Command) -> io::Result<Child> {
    let start = |flags: u32| {
        let mut c = command();
        if let Some(folder) = Path::new(c.get_program()).parent().map(Path::to_path_buf) {
            c.current_dir(folder);
        }
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags).spawn()
    };
    start(CREATE_NO_WINDOW.0 | CREATE_BREAKAWAY_FROM_JOB.0).or_else(|e| if e.raw_os_error() == Some(ERROR_ACCESS_DENIED.0 as i32) { start(CREATE_NO_WINDOW.0) } else { Err(e) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::pipe::{Listener, PipeName};
    use mantel_protocol::{json, Call, Connection, Handler, Hello, Outcome, Reply, Role, Server};

    const PART: &str = "MANTEL_TEST_PART";
    const FILE: &str = "MANTEL_TEST_FILE";
    const LONG: Duration = Duration::from_secs(20);

    /// Not a test of anything: this program, started again by a test, is Core here, or a bar that starts one.
    #[test]
    fn core_in_another_process() {
        let part = std::env::var(PART).unwrap_or_default();
        let Some(file) = std::env::var_os(FILE).map(PathBuf::from) else { return };
        if part == "bar" {
            let mut core = spawn(&|| stand_in("waits", &file)).unwrap();
            let _ = core.wait();
            return;
        }
        use std::io::Write;
        writeln!(std::fs::File::options().create(true).append(true).open(file).unwrap(), "{}", std::process::id()).unwrap();
        match part.as_str() {
            "crashes" => std::process::exit(101),
            "ends" => std::process::exit(0),
            _ => std::thread::sleep(LONG * 3),
        }
    }
    fn stand_in(part: &str, file: &Path) -> Command {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "companion::tests::core_in_another_process"]).env(PART, part).env(FILE, file);
        c
    }
    fn starts(file: &Path) -> Vec<u32> {
        std::fs::read_to_string(file).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).collect()
    }
    fn eventually(what: &str, good: impl Fn() -> bool) {
        let until = Instant::now() + LONG;
        while !good() {
            assert!(Instant::now() < until, "never {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    struct Folder(PathBuf);
    impl Folder {
        fn new(what: &str) -> Folder {
            let f = std::env::temp_dir().join(format!("mantel-companion-{what}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&f);
            std::fs::create_dir_all(&f).unwrap();
            Folder(f)
        }
        fn keep(&self, part: &'static str) -> (Companion, PathBuf) {
            let file = self.0.join(part);
            let c = Companion { program: None, now: Default::default() };
            let (again, f) = (Again { waits: [Duration::from_millis(20); 2], ..AGAIN }, file.clone());
            c.keep(again, move || stand_in(part, &f));
            (c, file)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn core_comes_again_after_a_crash_but_not_in_circles() {
        let s = Duration::from_secs;
        let mut n = 0;
        assert_eq!([0, 1, 1067].map(|code| AGAIN.after(code, s(5), &mut n)), [None; 3], "it was asked to end, or there is one");
        assert_eq!([101, 0xC000_0005, 101].map(|code| AGAIN.after(code, s(30), &mut n)), [Some(s(1)), Some(s(5)), None]);
        assert_eq!(AGAIN.after(101, s(3600), &mut n), Some(s(1)), "that was long ago");

        let f = Folder::new("crash");
        let (c, file) = f.keep("crashes");
        eventually("given up", || !lock(&c.now).kept);
        assert_eq!(starts(&file).len(), 3);
        let (c, file) = f.keep("ends");
        eventually("ended", || !lock(&c.now).kept);
        assert_eq!(starts(&file).len(), 1);
    }

    #[test]
    fn core_is_started_only_if_it_stands_beside_the_bar() {
        let f = Folder::new("beside");
        assert_eq!(beside(&f.0), None);
        std::fs::write(f.0.join(PROGRAM), "").unwrap();
        assert_eq!(beside(&f.0), Some(f.0.join(PROGRAM)));
    }

    #[test]
    fn core_that_does_not_listen_is_ended_when_the_person_quits() {
        let f = Folder::new("quit");
        let (c, file) = f.keep("waits");
        eventually("started", || !starts(&file).is_empty());
        c.keep(AGAIN, || unreachable!("there is one already"));
        let began = Instant::now();
        // A pipe at which nobody listens.
        c.quit(&Client::start(Some(PipeName::for_test("companion-nobody")), |_| ()));
        assert!(began.elapsed() < PATIENCE + Duration::from_secs(5));
        eventually("ended", || !lock(&c.now).kept);
        c.keep(AGAIN, || unreachable!("it is over"));
        assert_eq!(starts(&file).len(), 1);
    }

    #[test]
    fn core_is_asked_to_quit_and_a_bar_that_goes_does_not_ask() {
        struct Core(Mutex<Vec<String>>);
        impl Handler for Core {
            fn call(&self, _: &Connection, call: Call, reply: Reply) {
                self.0.lock().unwrap().push(call.command);
                reply.finish(Outcome::ok(json!(null)));
            }
        }
        let name = PipeName::for_test("companion-asked");
        let core = Arc::new(Core(Default::default()));
        let give = core.clone();
        let _server = Server::start(Listener::bind(&name).unwrap(), Hello::new("test", "1", Role::Core), Arc::new(move |_, _| Ok(give.clone()))).unwrap();
        let c = Companion { program: None, now: Default::default() };
        // A crash is no more than this for Core.
        let bar = Client::start(Some(name.clone()), |_| ());
        eventually("a conversation", || bar.quit_core_is_possible());
        drop(bar);
        assert!(core.0.lock().unwrap().is_empty());
        let bar = Client::start(Some(name), |_| ());
        eventually("a conversation", || bar.quit_core_is_possible());
        c.quit(&bar);
        assert_eq!(*core.0.lock().unwrap(), ["quit"]);
    }

    #[test]
    fn core_outlives_the_job_that_the_bar_is_in() {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::*;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
        let f = Folder::new("job");
        let file = f.0.join("waits");
        // SAFETY: the handles are new and closed once; the structure lives through the call.
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null()).unwrap();
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32).unwrap();
            // It has to be in the job before it starts another one, so it is started by one that is.
            let mut bar = stand_in("bar", &file).creation_flags(CREATE_NO_WINDOW.0 | windows::Win32::System::Threading::CREATE_SUSPENDED.0).stdout(Stdio::null()).spawn().unwrap();
            AssignProcessToJobObject(job, HANDLE(bar.as_raw_handle())).unwrap();
            resume(bar.id());
            eventually("started", || !starts(&file).is_empty());
            let core = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, starts(&file)[0]).unwrap();
            CloseHandle(job).unwrap();
            bar.wait().unwrap();
            assert_ne!(WaitForSingleObject(core, 300), WAIT_OBJECT_0, "Core runs on");
            let _ = TerminateProcess(core, 0);
            WaitForSingleObject(core, 5000);
            let _ = CloseHandle(core);
        }
    }
    /// A program that was started and stands still has one thread.
    unsafe fn resume(process: u32) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::*;
        use windows::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut t = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(all, &mut t).is_ok();
        while more {
            if t.th32OwnerProcessID == process {
                let h = OpenThread(THREAD_SUSPEND_RESUME, false, t.th32ThreadID).unwrap();
                ResumeThread(h);
                let _ = CloseHandle(h);
            }
            more = Thread32Next(all, &mut t).is_ok();
        }
        let _ = CloseHandle(all);
    }
}
