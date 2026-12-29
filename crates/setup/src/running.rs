//! Starting and ending what is installed, and the taskbar of Windows, which has to be there whenever no bar is.
use crate::places::Places;
use crate::procs::{self, Proc};
use crate::{takeover, Result};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{s, w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Names the event that the bar sets once it is there.
pub const UP: &str = "MANTEL_UP";

/// Processes of a bar that are not the bar: whoever looks after the taskbar, and what others start for a moment.
fn guard(words: &str) -> bool {
    ["--guard", "--watch"].iter().any(|w| words.starts_with(w))
}
/// A bar is started without words, or with those of its own autostart.
pub fn main_of(file: &Path) -> Option<Proc> {
    let helper = |w: &str| guard(w) || ["--quit", "--restore", "--version", "--adopt", "--forget", "--render", "--claude-statusline", "--mantel-statusline"].iter().any(|h| w.starts_with(h));
    procs::of(file).into_iter().find(|p| !helper(&p.words()))
}
pub fn bar(p: &Places) -> bool {
    main_of(&p.bar()).is_some()
}
pub fn core(p: &Places) -> bool {
    !procs::of(&p.core()).is_empty()
}

/// Starts the bar and waits until it is there and stays. With `core` that counts as well.
pub fn start_bar(p: &Places, core: bool) -> Result<()> {
    p.say("Starting Mantel");
    let name = format!("Local\\MantelUp-{}", std::process::id());
    // SAFETY: the handles live through the calls, and the event is closed once.
    unsafe {
        let up = CreateEventW(None, true, false, &HSTRING::from(name.as_str())).map_err(|e| e.message())?;
        let go = || {
            let child = procs::start(p, &p.bar(), "", Some((UP, &name)))?;
            let process = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&child));
            match WaitForMultipleObjects(&[up, process], false, p.time(30_000, 10_000).as_millis() as u32) {
                WAIT_OBJECT_0 => {}
                WAIT_TIMEOUT => return Err("Mantel does not come up.".to_string()),
                _ => return Err("Mantel ends as soon as it is started.".to_string()),
            }
            let until = Instant::now() + p.time(20_000, 10_000);
            // 3: it does not run. 1: it does, and a module has a problem, which is not for us to judge.
            while core && procs::ask(p, &p.core(), "status", Duration::from_secs(10), &[]).is_none_or_code(3) {
                if Instant::now() > until {
                    return Err("Mantel came up, but its Core did not.".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if WaitForSingleObject(process, p.time(8000, 150).as_millis() as u32) != WAIT_TIMEOUT {
                return Err("Mantel came up and ended again.".into());
            }
            if !answers(p, child.id()) {
                return Err("Mantel came up and hangs.".into());
            }
            Ok(())
        };
        let done = go();
        let _ = CloseHandle(up);
        done
    }
}
/// Whether the thread that the bar lives on still listens. Its window for that is never seen.
fn answers(p: &Places, id: u32) -> bool {
    let mut after = None;
    // SAFETY: the message means nothing, and no pointers go with it.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, w!("MantelShellHost"), None) {
            let mut of = 0;
            GetWindowThreadProcessId(h, Some(&mut of));
            if of == id {
                return SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_BLOCK, p.time(10_000, 1000).as_millis() as u32, None).0 != 0;
            }
            after = Some(h);
        }
    }
    // Another version may be built differently. That is no reason to take it back.
    true
}

/// Nothing is cut off if Mantel ends now. Nobody is asked whether Mantel may go on, so whoever wants it ended has to wait.
pub fn free(p: &Places) -> Result<()> {
    // What has just been finished is still shown for a moment.
    let until = Instant::now() + p.time(6000, 400);
    loop {
        let Some(what) = busy(p) else { return Ok(()) };
        if Instant::now() > until {
            return Err(format!("Mantel is in the middle of something ({what}). Try again when that is done."));
        }
        std::thread::sleep(p.time(500, 50));
    }
}
fn busy(p: &Places) -> Option<String> {
    if !core(p) {
        return None;
    }
    // A Core that does not know the question, or does not answer, must not stand in the way of a better one.
    let said = procs::ask(p, &p.core(), "busy", Duration::from_secs(10), &[]).ok().filter(|s| s.code == 0);
    said.and_then(|s| s.out.lines().next().map(String::from)).or_else(|| open_window(p))
}
/// A window of a module may hold a drawing or a cut that is not saved. Pinned pictures do not count: they stay for days.
fn open_window(p: &Places) -> Option<String> {
    let all = procs::under(&p.package().join("modules"));
    if all.is_empty() {
        return None;
    }
    let mut after = None;
    // SAFETY: only looks at windows, and the buffer lives through the call.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, None, None) {
            after = Some(h);
            let mut id = 0;
            GetWindowThreadProcessId(h, Some(&mut id));
            if !all.iter().any(|x| x.id == id) || !IsWindowVisible(h).as_bool() {
                continue;
            }
            let style = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32);
            let pin = style.contains(WS_THICKFRAME) && !style.contains(WS_CAPTION);
            let mut b = [0u16; 200];
            let n = GetWindowTextW(h, &mut b).max(0) as usize;
            if n > 0 && !pin {
                return Some(format!("the window \u{201c}{}\u{201d}", String::from_utf16_lossy(&b[..n])));
            }
        }
    }
    None
}

trait Code {
    fn is_none_or_code(&self, code: i32) -> bool;
}
impl Code for Result<procs::Said> {
    fn is_none_or_code(&self, code: i32) -> bool {
        self.as_ref().map_or(true, |s| s.code == code)
    }
}

/// Ends the bar, Core, the modules and whatever else runs from the folder, politely at first. Afterwards the taskbar of Windows is there.
pub fn quit_mantel(p: &Places) -> Result<()> {
    let all = procs::under(&p.package());
    if !all.is_empty() {
        p.say("Closing Mantel");
        if main_of(&p.bar()).is_some() {
            let _ = procs::ask(p, &p.bar(), "--quit whole", p.time(15_000, 4000), &[]);
        }
        if core(p) {
            let _ = procs::ask(p, &p.core(), "quit", p.time(10_000, 3000), &[]);
        }
        let (guards, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|x| guard(&x.words()));
        if !procs::gone(&rest, p.time(5000, 1500)) {
            rest.iter().for_each(Proc::end);
        }
        // They are the ones that bring the taskbar back, so they get the time for it.
        if !procs::gone(&guards, p.time(9000, 2500)) {
            taskbar_back(p);
            guards.iter().for_each(Proc::end);
        }
        // Whoever was started in the meantime.
        let until = Instant::now() + p.time(8000, 2000);
        loop {
            let left = procs::under(&p.package());
            if left.is_empty() {
                break;
            }
            if Instant::now() > until {
                return Err(format!("{} does not end.", procs::name(&left[0].file)));
            }
            left.iter().filter(|x| !guard(&x.words())).for_each(Proc::end);
            procs::gone(&left, Duration::from_millis(500));
        }
    }
    taskbar_back(p);
    Ok(())
}

/// The last resort, for when neither the bar nor its guard has done it. The number in the note is how the taskbar was before.
pub fn taskbar_back(p: &Places) {
    let note = std::fs::read_to_string(p.hidden());
    // While Smooth runs, it is Smooth that hides it.
    if main_of(&takeover::App::Smooth.file(p)).is_some() || bar(p) {
        return;
    }
    if p.root.is_none() {
        show_brightness();
    }
    let Ok(note) = note else { return };
    if p.root.is_none() && !show_taskbar(note.trim().parse().unwrap_or(ABS_ALWAYSONTOP)) {
        // Explorer does not run. When it comes back its taskbar is there, and the note is for the next bar.
        return;
    }
    let _ = std::fs::remove_file(p.hidden());
}
/// The windows of Explorer of this class.
fn explorers(class: PCWSTR) -> Vec<HWND> {
    let Some(explorer) = std::env::var_os("SystemRoot").map(|r| Path::new(&r).join("explorer.exe")) else { return vec![] };
    let all: Vec<u32> = procs::of(&explorer).iter().map(|p| p.id).collect();
    let (mut found, mut after) = (vec![], None);
    // SAFETY: only looks at windows.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, class, None) {
            let mut id = 0;
            GetWindowThreadProcessId(h, Some(&mut id));
            if all.contains(&id) {
                found.push(h);
            }
            after = Some(h);
        }
    }
    found
}

/// Set by the bar on a taskbar that it made see-through (`taskbar.rs` there). The value: 1 if it was an ordinary window before, 2 if
/// it was a layered one already.
const CLEAR: PCWSTR = w!("Mantel.Clear");
/// Where the bar notes Explorer's own list of tasks while its own takes the place (`tray.rs` there).
const REAL: PCWSTR = w!("Mantel.Tasks");
const TASKS: PCWSTR = w!("TaskbandHWND");

/// Entirely see-through. Then the mouse goes through it as well.
fn unseen(h: HWND) -> bool {
    let (mut a, mut how) = (255, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
    // SAFETY: only looks at the window, and both numbers live through the call.
    unsafe { GetLayeredWindowAttributes(h, None, Some(&mut a), Some(&mut how)) }.is_ok() && how.contains(LWA_ALPHA) && a == 0
}
/// `plain`: it was no layered window before.
fn solid(h: HWND, plain: bool) {
    // SAFETY: plain numbers for a window; one that is gone is an error and nothing more.
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        if plain {
            SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) & !(WS_EX_LAYERED.0 as isize));
        }
    }
}
/// Undoes what the bar did to a taskbar of Explorer. One it did nothing to stays as it is.
fn untouch(h: HWND) {
    // SAFETY: the properties hold numbers and windows, which are looked at before anybody relies on them.
    unsafe {
        let was = GetPropW(h, CLEAR).0 as isize;
        if was != 0 {
            solid(h, was == 1);
            let _ = RemovePropW(h, CLEAR);
        }
        let real = GetPropW(h, REAL);
        if !real.is_invalid() {
            if IsWindow(Some(HWND(real.0))).as_bool() {
                let _ = SetPropW(h, TASKS, Some(real));
            }
            let _ = RemovePropW(h, REAL);
        }
    }
}
/// The little window that Windows shows the brightness in, which the bar keeps out of sight while it says so itself (`indicator.rs`
/// there). Others of this class lie in other layers.
fn show_brightness() {
    type Band = unsafe extern "system" fn(HWND, *mut u32) -> BOOL;
    // SAFETY: the function has had this shape since Windows 8. Without it nothing is done.
    let band = unsafe {
        let Some(f) = GetModuleHandleW(w!("user32.dll")).ok().and_then(|m| GetProcAddress(m, s!("GetWindowBand"))) else { return };
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Band>(f)
    };
    let layer = |h| {
        let mut n = 0;
        // SAFETY: the number lives through the call.
        unsafe { band(h, &mut n) }.as_bool().then_some(n)
    };
    explorers(w!("XamlExplorerHostIslandWindow")).into_iter().filter(|h| layer(*h) == Some(18) && unseen(*h)).for_each(|h| solid(h, true));
}
fn show_taskbar(state: u32) -> bool {
    let bars = [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")].map(explorers).concat();
    // SAFETY: only the windows of Explorer are spoken to, and the structure lives through the call.
    unsafe {
        for h in &bars {
            let _ = ShowWindowAsync(*h, SW_SHOWNA);
        }
        // What can be seen comes first; this waits for Explorer.
        bars.iter().for_each(|h| untouch(*h));
        let Some(h) = bars.first().copied() else { return false };
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: h, lParam: LPARAM(state as isize), ..Default::default() };
        SHAppBarMessage(ABM_SETSTATE, &mut d);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    /// On windows of its own that nobody sees, never on the taskbar.
    #[test]
    fn a_taskbar_made_see_through_is_put_right() {
        for (was, before) in [(1, WS_EX_TOOLWINDOW), (2, WS_EX_TOOLWINDOW | WS_EX_LAYERED)] {
            // SAFETY: windows of this thread, closed at the end.
            unsafe {
                let window = |ex| CreateWindowExW(ex, w!("STATIC"), None, WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
                let (h, real, other) = (window(before), window(WS_EX_TOOLWINDOW), window(WS_EX_TOOLWINDOW));
                let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
                SetPropW(h, CLEAR, Some(HANDLE(was as _))).unwrap();
                SetWindowLongPtrW(h, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
                SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).unwrap();
                SetPropW(h, TASKS, Some(HANDLE(other.0))).unwrap();
                SetPropW(h, REAL, Some(HANDLE(real.0))).unwrap();
                assert!(unseen(h));
                // The second time there is nothing left to do.
                for _ in 0..2 {
                    untouch(h);
                    assert!(!unseen(h));
                    assert_eq!(GetWindowLongPtrW(h, GWL_EXSTYLE), style);
                    assert_eq!(GetPropW(h, TASKS).0, real.0);
                    assert!(GetPropW(h, CLEAR).is_invalid() && GetPropW(h, REAL).is_invalid());
                }
                RemovePropW(h, TASKS).unwrap();
                for w in [h, real, other] {
                    DestroyWindow(w).unwrap();
                }
            }
        }
    }
}
