//! All that touches the computer: what Windows says, setting its pointers, and the helper that puts them back if this program dies.
//! They are set for the session only and nothing is written into the registry, so signing out always brings the old ones back.
//! Tests have a made-up one, and with `MANTEL_TEST` so has the program: the calls in [`Real`] change the whole session.
use crate::cursor::make;
use crate::draw::Image;
use crate::plan::Facts;
use crate::shapes::Shape;
use mantel_kit::system::System;
use mantel_protocol::look::Look;
use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The word for the program that makes it the helper.
pub const MIND: &str = "--mind";
pub const CURSORS: PCWSTR = w!("Control Panel\\Cursors");
pub const ACCESSIBILITY: PCWSTR = w!("Software\\Microsoft\\Accessibility");

/// Puts the pointers back if this program ends without having said that all is well.
pub trait Minder {
    fn all_is_well(self: Box<Self>);
    /// Is set once it has ended.
    fn ended(&self) -> Option<HANDLE> {
        None
    }
}
pub trait Desk {
    fn facts(&self, bar: Option<&Look>) -> Facts;
    /// Until the end of the session, or until somebody else sets them.
    fn set(&self, shape: Shape, all: &[Image]) -> bool;
    /// Those of the person, all at once.
    fn back(&self) -> bool;
    fn helper(&self) -> std::result::Result<Box<dyn Minder>, String>;
}

pub struct Real(System);
impl Real {
    pub fn new() -> Result<Real> {
        Ok(Real(System::new()?))
    }
}
fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    // SAFETY: the number and its length live through the call.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut n)) }.is_ok().then_some(v)
}
fn dpi(m: HMONITOR) -> u32 {
    let (mut x, mut y) = (96, 96);
    // SAFETY: both numbers live through the call.
    let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    x
}
/// Of the screen where the pointer is; the first one if Windows does not say.
fn dpi_here() -> u32 {
    let mut p = POINT::default();
    // SAFETY: the point lives through the call.
    unsafe {
        let _ = GetCursorPos(&mut p);
        dpi(MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY))
    }
}
fn all_dpi() -> Vec<u32> {
    unsafe extern "system" fn one(m: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> BOOL {
        // SAFETY: it is the list below, which lives through the enumeration.
        unsafe { (*(to.0 as *mut Vec<u32>)).push(dpi(m)) };
        true.into()
    }
    let mut all = vec![];
    // SAFETY: see above.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(one), LPARAM(&raw mut all as isize)) };
    all
}
/// Windows makes pointers larger and smaller from screen to screen, as if they were made for 100 percent. Ours are drawn for the screen that
/// they are on, so it is to leave them as they are. Since Windows 11; the ones before do not have it.
fn as_they_are<T>(f: impl FnOnce() -> T) -> T {
    type Scaling = unsafe extern "system" fn(u32) -> u32;
    // SAFETY: user32 is there for as long as the program, and the function is documented to be like this.
    unsafe {
        let found = GetModuleHandleW(w!("user32.dll")).ok().and_then(|m| GetProcAddress(m, s!("SetThreadCursorCreationScaling")));
        let Some(set) = found.map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Scaling>(f)) else { return f() };
        let was = set(CURSOR_CREATION_SCALING_NONE);
        let out = f();
        set(was);
        out
    }
}
/// Windows reads the pointers of the person anew. Nobody is told, or we would hear ourselves.
fn put_back() -> bool {
    // SAFETY: takes no pointer.
    unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok()
}

impl Desk for Real {
    fn facts(&self, bar: Option<&Look>) -> Facts {
        let looks = self.0.looks_with(bar);
        let all = all_dpi();
        Facts {
            contrast: looks.contrast.is_some(),
            // 0 is the white one that everybody has.
            own: number(ACCESSIBILITY, w!("CursorType")).unwrap_or(0) != 0,
            // SAFETY: only asks.
            remote: unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0,
            base: number(CURSORS, w!("CursorBaseSize")).unwrap_or(32),
            dpi: dpi_here(),
            mixed: all.iter().any(|d| *d != all[0]),
            accent: [looks.accent.r, looks.accent.g, looks.accent.b].map(|v| (v * 255.0).round() as u8),
            still: !looks.movement,
        }
    }
    fn set(&self, shape: Shape, all: &[Image]) -> bool {
        let Ok(c) = as_they_are(|| make(all)) else { return false };
        // SAFETY: the pointer is ours. Windows takes it, or it is destroyed here.
        unsafe { SetSystemCursor(c, SYSTEM_CURSOR_ID(shape.id())).inspect_err(|_| drop(DestroyCursor(c))) }.is_ok()
    }
    fn back(&self) -> bool {
        put_back()
    }
    fn helper(&self) -> std::result::Result<Box<dyn Minder>, String> {
        Helper::start().map(|h| Box::new(h) as Box<dyn Minder>).map_err(|e| format!("The helper could not be started: {e}"))
    }
}

/// This program once more, outside of the job of Core, or it would die together with us. It sleeps until its input ends.
struct Helper(Child);
impl Helper {
    fn start() -> std::io::Result<Helper> {
        let mut c = Command::new(std::env::current_exe()?);
        c.arg(MIND).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        c.creation_flags(CREATE_BREAKAWAY_FROM_JOB.0 | CREATE_NO_WINDOW.0).spawn().map(Helper)
    }
}
const WELL: &[u8] = b".";
impl Minder for Helper {
    fn all_is_well(mut self: Box<Self>) {
        if let Some(mut i) = self.0.stdin.take() {
            let _ = i.write_all(WELL);
        }
        let _ = self.0.wait();
    }
    fn ended(&self) -> Option<HANDLE> {
        Some(HANDLE(self.0.as_raw_handle()))
    }
}
/// The helper: waits for the end of the program that started it. Unless that said that all is well, it puts the pointers back. `rest` is
/// called before each new try.
pub fn mind(mut input: impl Read, back: &dyn Fn() -> bool, rest: &mut dyn FnMut()) {
    const TRIES: usize = 60;
    let mut said = Vec::new();
    let _ = input.read_to_end(&mut said);
    if said == WELL {
        return;
    }
    for _ in 0..TRIES {
        if back() {
            return;
        }
        rest();
    }
}
/// The helper as a program.
pub fn mind_really() {
    let back = || {
        if dry() {
            println!("put back");
            return true;
        }
        put_back()
    };
    mind(std::io::stdin(), &back, &mut || std::thread::sleep(Duration::from_secs(1)));
}

/// Whether the program is to leave the computer alone.
pub fn dry() -> bool {
    std::env::var_os("MANTEL_TEST").is_some()
}
/// Runs, and does nothing to the computer. For automatic checks of the whole program.
pub struct Dry;
struct Nobody;
impl Minder for Nobody {
    fn all_is_well(self: Box<Self>) {}
}
impl Desk for Dry {
    fn facts(&self, _: Option<&Look>) -> Facts {
        Facts::default()
    }
    fn set(&self, _: Shape, _: &[Image]) -> bool {
        true
    }
    fn back(&self) -> bool {
        true
    }
    fn helper(&self) -> std::result::Result<Box<dyn Minder>, String> {
        Ok(Box::new(Nobody))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn the_helper_puts_them_back_only_if_nobody_said_that_all_is_well() {
        let helped = |said: &[u8], works_after: u32| {
            let (backs, rests) = (Cell::new(0), Cell::new(0));
            let back = || backs.replace(backs.get() + 1) >= works_after;
            mind(said, &back, &mut || rests.set(rests.get() + 1));
            (backs.get(), rests.get())
        };
        assert_eq!(helped(b".", 0), (0, 0));
        assert_eq!(helped(b"", 0), (1, 0));
        assert_eq!(helped(b"", 2), (3, 2), "it tries again");
        assert_eq!(helped(b"", 1000), (60, 60), "but not for ever");
    }
}
