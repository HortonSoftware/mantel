//! A second, tiny process that waits for the first one to end. However that happens, the
//! Windows taskbar comes back.
use smooth_platform::{banners, taskbar, util};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// What a program that has panicked ends with.
pub const PANIC: u32 = 101;

fn spawn(how: &str, pid: u32) {
    if let Ok(exe) = std::env::current_exe() {
        // Its own process group, so closing a console does not take it along.
        let _ = Command::new(exe).args([how, &pid.to_string()]).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn();
    }
}
pub fn start() {
    spawn("--guard", std::process::id());
}
/// The guard is started by a process that ends at once. That way it belongs to nobody, and
/// "End process tree" in Task Manager does not reach it.
pub fn detach(pid: u32) {
    spawn("--watch", pid);
}

/// Not while Smooth runs: then it is Smooth that keeps the taskbar hidden. Our next start gives it back.
/// Everything that puts the taskbar back goes through here.
pub fn restore() {
    banners::restore();
    if !crate::win::smooth() {
        taskbar::restore();
    }
}
/// The same without waiting for Explorer longer than that.
pub fn give_back(time: Duration) {
    if !crate::win::smooth() {
        taskbar::give_back(time);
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
    // Kept until this process ends. One left over from an update that has just happened may still be set.
    let free = unsafe { CreateEventW(None, true, false, &free()) }.unwrap_or_default();
    let _ = unsafe { ResetEvent(free) };
    let code = unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return restore();
        };
        // Holds almost nothing in memory while it waits.
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        let started = util::now();
        WaitForSingleObject(p, INFINITE);
        let mut code = 0;
        let _ = GetExitCodeProcess(p, &mut code);
        let _ = CloseHandle(p);
        (code, util::now() - started)
    };
    // The next copy may be there already. It looks after the taskbar itself.
    if !running() {
        restore();
    }
    let second = Duration::from_secs(1);
    std::thread::sleep(second * 2);
    taskbar::settle();
    // Come back after a crash, but not in circles, and not when somebody ended it on purpose.
    let (code, lived) = code;
    if comes_again(code, lived, tried()) && !crate::win::smooth() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = Command::new(exe).spawn();
        }
        return;
    }
    // Explorer itself may be down, or just starting. Wait until there is a taskbar to give back,
    // unless another copy has taken over.
    let mut tries = 0;
    while tries < 600 && taskbar::hidden() && !running() {
        if let Some(smooth) = taskbar::smooth() {
            // It puts back what it found, and that may be what we had made of the taskbar. Ours comes after that.
            if !outlast(smooth, free) {
                return;
            }
            std::thread::sleep(second * 3);
            continue;
        }
        tries += 1;
        std::thread::sleep(second);
        restore();
        if !taskbar::hidden() {
            std::thread::sleep(second * 2);
            taskbar::settle();
        }
    }
}

/// `lived`: seconds.
fn comes_again(code: u32, lived: i64, trial: bool) -> bool {
    (code == PANIC || code >= 0xC000_0000) && lived > 60 && !trial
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
        assert_eq!([(PANIC, 61, false), (PANIC, 61, true), (PANIC, 5, false), (0, 61, false)].map(|(c, l, t)| comes_again(c, l, t)), [true, false, false, false]);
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
}
