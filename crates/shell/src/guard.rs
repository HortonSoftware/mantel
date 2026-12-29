//! A second, tiny process that waits for the first one to end. However that happens, the
//! Windows taskbar comes back.
use smooth_platform::{banners, indicator, taskbar, util, wins};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// What a program that has panicked ends with.
pub const PANIC: u32 = 101;

/// Tells a copy that is started after a crash how many there were in a row.
const CRASHES: &str = "MANTEL_CRASHES";

fn spawn(how: &str, pid: u32, crashes: u32) {
    if let Ok(exe) = std::env::current_exe() {
        // Its own process group, so closing a console does not take it along.
        let _ = Command::new(exe).args([how, &pid.to_string()]).env(CRASHES, crashes.to_string()).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn();
    }
}
fn crashes() -> u32 {
    let n = std::env::var(CRASHES).ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    // Nothing that is started from here has to know.
    std::env::remove_var(CRASHES);
    n
}
pub fn start() {
    spawn("--guard", std::process::id(), crashes());
}
/// The guard is started by a process that ends at once. That way it belongs to nobody, and
/// "End process tree" in Task Manager does not reach it.
pub fn detach(pid: u32) {
    spawn("--watch", pid, crashes());
}

/// Come back after a crash, but not in circles, not when somebody ended it on purpose, and not in a trial. Says how many crashes
/// in a row that makes. After the third the taskbar stays with Windows.
fn again(code: u32, lived: Duration, before: u32, trial: bool) -> Option<u32> {
    let crashed = code == PANIC || code >= 0xC000_0000;
    let row = if lived < Duration::from_secs(60 * 60) { before + 1 } else { 1 };
    (crashed && !trial && lived > Duration::from_secs(60) && row < 3).then_some(row)
}

/// Everything we have changed about Explorer. Not while Smooth runs: then it is Smooth that keeps the taskbar hidden. Our next start
/// gives it back. Everything that puts the taskbar back goes through here.
pub fn restore() {
    banners::restore();
    if crate::win::smooth() {
        return;
    }
    wins::peek(None);
    indicator::restore();
    let rooms = taskbar::hidden().then(taskbar::Rooms::now);
    taskbar::restore();
    if let Some(rooms) = rooms {
        rooms.follow_soon();
    }
}
/// The same for the taskbar without waiting for Explorer longer than that. With some time the window with the brightness comes back too;
/// without, the bar goes on and still stands in for it.
pub fn give_back(time: Duration) {
    if crate::win::smooth() {
        return;
    }
    let since = Instant::now();
    let shown = (!time.is_zero()).then(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        util::thread("indicator", move || {
            indicator::restore();
            let _ = tx.send(());
        });
        rx
    });
    taskbar::give_back(time);
    if let Some(shown) = shown {
        let _ = shown.recv_timeout(time.saturating_sub(since.elapsed()));
    }
}

fn free() -> HSTRING {
    HSTRING::from(format!("{}-free", name()))
}
/// This program is about to be replaced or removed, and a guard that waits for Smooth would keep its file in use.
pub fn release() {
    unsafe {
        if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, &free()) {
            let _ = SetEvent(e);
            let _ = CloseHandle(e);
        }
    }
}
/// Wait until Smooth has ended. `false`: do not wait any longer, because of `free` or because Windows does not let us.
fn outlast(smooth: u32, free: HANDLE) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, smooth) else {
            // Gone already, or running as administrator.
            return taskbar::smooth() != Some(smooth);
        };
        let first = WaitForMultipleObjects(&[p, free], false, INFINITE);
        let _ = CloseHandle(p);
        first == WAIT_OBJECT_0
    }
}

/// The guard itself.
pub fn watch(pid: u32) {
    let before = crashes();
    // Kept until this process ends. One left over from an update that has just happened may still be set.
    let free = unsafe { CreateEventW(None, true, false, &free()) }.unwrap_or_default();
    let _ = unsafe { ResetEvent(free) };
    // It may have ended before we could look. Then nobody knows how, but the taskbar is still to be put back.
    let end = unsafe {
        OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(|p| {
            // Holds almost nothing in memory while it waits.
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
            let since = Instant::now();
            WaitForSingleObject(p, INFINITE);
            let mut code = 0;
            let _ = GetExitCodeProcess(p, &mut code);
            let _ = CloseHandle(p);
            (code, since.elapsed())
        })
    };
    let second = Duration::from_secs(1);
    // The next copy may be there already, or come at any time. It looks after the taskbar itself.
    let put_back = || {
        if !running() {
            restore();
        }
        std::thread::sleep(second * 2);
        if !running() && !crate::win::smooth() {
            taskbar::settle();
        }
    };
    put_back();
    let row = end.and_then(|(code, lived)| again(code, lived, before, tried()));
    if let (Some(row), false, false, Ok(exe)) = (row, running(), crate::win::smooth(), std::env::current_exe()) {
        let _ = Command::new(exe).env(CRASHES, row.to_string()).spawn();
        return;
    }
    // Explorer itself may be down, or just starting. Wait until there is a taskbar to give back,
    // unless another copy has taken over.
    let mut tries = 0;
    while tries < 300 && taskbar::hidden() && !running() {
        if let Some(smooth) = taskbar::smooth() {
            // It puts back what it found, and that may be what we had made of the taskbar. Ours comes after that.
            if !outlast(smooth, free) {
                return;
            }
            std::thread::sleep(second * 3);
            continue;
        }
        tries += 1;
        put_back();
    }
}

/// Each data folder has its own instance.
fn name() -> HSTRING {
    let id = util::data_dir().to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    HSTRING::from(format!("Local\\MantelShell-{id:016x}"))
}
fn running() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name()).map(|m| CloseHandle(m)).is_ok() }
}
/// `true` when this is the only instance using this data folder.
pub fn alone() -> bool {
    unsafe {
        let Ok(m) = CreateMutexW(None, false, &name()) else { return false };
        // Kept open until the process ends, but not if it belongs to somebody else: it would outlive them.
        let ours = GetLastError() != ERROR_ALREADY_EXISTS;
        if !ours {
            let _ = CloseHandle(m);
        }
        ours
    }
}
/// The name of an event, set by `scripts/try.ps1` for a trial: it wants to know when the bar is there, and what comes after
/// the bar, also after a crash, is the business of the script.
const TRIAL: &str = "MANTEL_TRIAL";

/// A trial, or something started from the bar of one. It is over soon, so nothing may point to this copy afterwards.
pub fn tried() -> bool {
    std::env::var_os(TRIAL).is_some()
}

/// The name of an event as well, set by `mantel-setup`: it takes this version back if the bar does not come up.
const AWAITED: &str = "MANTEL_UP";
static WAITS: OnceLock<String> = OnceLock::new();

/// Before anything else is started, so that nobody inherits the name.
pub fn listen() {
    if let Ok(name) = std::env::var(AWAITED) {
        std::env::remove_var(AWAITED);
        let _ = WAITS.set(name);
    }
}
/// Somebody waits for the bar, and deals with it if it does not come.
pub fn awaited() -> bool {
    WAITS.get().is_some()
}
/// The bar is there.
pub fn up() {
    for name in std::env::var(TRIAL).iter().chain(WAITS.get()) {
        signal(name);
    }
}
fn signal(name: &str) {
    unsafe {
        if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) {
            let _ = SetEvent(e);
            let _ = CloseHandle(e);
        }
    }
}

/// Wait for a process to end, but not for longer than that.
pub fn ended(pid: u32, time: Duration) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let gone = WaitForSingleObject(p, time.as_millis() as u32) == WAIT_OBJECT_0;
        let _ = CloseHandle(p);
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    #[test]
    fn the_guard_waits_for_smooth_but_not_when_it_is_in_the_way() {
        // Waits for a line that never comes.
        let mut other = Command::new("cmd.exe").args(["/C", "set /p x="]).stdin(Stdio::piped()).stdout(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().unwrap();
        let free = unsafe { CreateEventW(None, true, false, None) }.unwrap();
        unsafe { SetEvent(free) }.unwrap();
        assert!(!outlast(other.id(), free), "this program is being removed");
        unsafe { ResetEvent(free) }.unwrap();
        let (pid, same) = (other.id(), free.0 as isize);
        let waits = std::thread::spawn(move || outlast(pid, HANDLE(same as _)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!waits.is_finished());
        other.kill().unwrap();
        assert!(waits.join().unwrap());
        let _ = other.wait();
        let _ = unsafe { CloseHandle(free) };
    }

    #[test]
    fn a_trial_hears_that_the_bar_is_there_and_nobody_starts_it_again() {
        let name = format!("Local\\mantel-test-up-{}", std::process::id());
        let e = unsafe { CreateEventW(None, true, false, &HSTRING::from(name.as_str())) }.unwrap();
        signal(&name);
        assert_eq!(unsafe { WaitForSingleObject(e, 0) }, WAIT_OBJECT_0);
        let _ = unsafe { CloseHandle(e) };
        signal(&name);
        let late = Duration::from_secs(61);
        assert_eq!([false, true].map(|trial| again(PANIC, late, 0, trial)), [Some(1), None]);
    }

    /// Reads the sources: whoever else puts the taskbar back may forget to look for Smooth.
    #[test]
    fn only_the_guard_puts_the_taskbar_back() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut n = 0;
        for f in std::fs::read_dir(src).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file() && !p.ends_with("guard.rs")) {
            let text = std::fs::read_to_string(&f).unwrap();
            assert!(!["taskbar::restore", "taskbar::give_back"].iter().any(|t| text.contains(t)), "{}", f.display());
            n += 1;
        }
        assert!(n > 10);
    }
    #[test]
    fn only_a_crash_that_did_not_come_at_once_is_followed_by_a_new_start() {
        let (soon, late) = (Duration::from_secs(5), Duration::from_secs(300));
        assert!(again(PANIC, late, 0, false).is_some() && again(0xC000_0005, late, 0, false).is_some());
        assert!(again(PANIC, soon, 0, false).is_none() && again(0xC000_0005, soon, 0, false).is_none());
        assert!(again(0, late, 0, false).is_none() && again(1, late, 0, false).is_none(), "ended by somebody");
    }
    #[test]
    fn whoever_keeps_crashing_leaves_the_taskbar_to_windows() {
        let (late, day) = (Duration::from_secs(300), Duration::from_secs(86_400));
        assert_eq!([0, 1, 2].map(|n| again(PANIC, late, n, false)), [Some(1), Some(2), None]);
        assert_eq!(again(PANIC, day, 2, false), Some(1), "it went well for long");
    }
}
