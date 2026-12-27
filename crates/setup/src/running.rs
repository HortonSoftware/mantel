//! Starting and ending what is installed, and the taskbar of Windows, which has to be there whenever no bar is.
use crate::places::Places;
use crate::procs::{self, Proc};
use crate::{takeover, Result};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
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
    let Ok(note) = std::fs::read_to_string(p.hidden()) else { return };
    // While Smooth runs, it is Smooth that hides it.
    if main_of(&takeover::App::Smooth.file(p)).is_some() || bar(p) {
        return;
    }
    if p.root.is_none() && !show_taskbar(note.trim().parse().unwrap_or(ABS_ALWAYSONTOP)) {
        // Explorer does not run. When it comes back its taskbar is there, and the note is for the next bar.
        return;
    }
    let _ = std::fs::remove_file(p.hidden());
}
fn show_taskbar(state: u32) -> bool {
    let Some(explorer) = std::env::var_os("SystemRoot").map(|r| Path::new(&r).join("explorer.exe")) else { return false };
    let explorers: Vec<u32> = procs::of(&explorer).iter().map(|p| p.id).collect();
    let mut first = None;
    // SAFETY: only the windows of Explorer are spoken to, and the structure lives through the call.
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, class, None) {
                let mut id = 0;
                GetWindowThreadProcessId(h, Some(&mut id));
                if explorers.contains(&id) {
                    let _ = ShowWindowAsync(h, SW_SHOWNA);
                    first.get_or_insert(h);
                }
                after = Some(h);
            }
        }
        let Some(h) = first else { return false };
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: h, lParam: LPARAM(state as isize), ..Default::default() };
        SHAppBarMessage(ABM_SETSTATE, &mut d);
    }
    true
}
