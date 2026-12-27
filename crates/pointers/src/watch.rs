//! Hears that something about the pointers may have changed. Nothing is asked at intervals: Windows sends messages to a window that is
//! never shown, and wakes us when somebody writes to one of the two places in the registry where pointers are kept.
use crate::desk::{ACCESSIBILITY, CURSORS};
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification, HPOWERNOTIFY};
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Colours, sizes or screens may be different.
    Looks,
    /// And Windows may have put its own pointers back.
    Again,
    /// The mouse moves. Only heard after [`Watch::follow`].
    Moved,
    /// The time of [`later`] has come.
    Time(usize),
}
thread_local! {
    static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
}
/// What was heard since the last time, on the thread that made the window.
pub fn heard() -> Vec<Heard> {
    HEARD.take()
}

/// SPI_SETCURSORS, SPI_SETHIGHCONTRAST, and what the settings of Windows send for the size of the pointer.
const OF_POINTERS: [usize; 3] = [0x57, 0x43, 0x2029];
/// What a message means for the pointers.
fn meaning(m: u32, w: usize) -> Option<Heard> {
    match m {
        WM_SETTINGCHANGE if OF_POINTERS.contains(&w) => Some(Heard::Again),
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => Some(Heard::Looks),
        WM_THEMECHANGED | WM_DISPLAYCHANGE | WM_DPICHANGED => Some(Heard::Again),
        WM_POWERBROADCAST if w as u32 == PBT_APMRESUMEAUTOMATIC => Some(Heard::Again),
        WM_WTSSESSION_CHANGE if [WTS_CONSOLE_CONNECT, WTS_REMOTE_CONNECT, WTS_SESSION_UNLOCK].contains(&(w as u32)) => Some(Heard::Again),
        WM_INPUT => Some(Heard::Moved),
        WM_TIMER => Some(Heard::Time(w)),
        _ => None,
    }
}
unsafe extern "system" fn told(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(h) = meaning(m, wp.0) {
        HEARD.with_borrow_mut(|all| {
            if !all.contains(&h) {
                all.push(h);
            }
        });
        // Those that Windows sends do not wake the loop by themselves.
        // SAFETY: no pointers.
        let _ = unsafe { PostMessageW(Some(w), WM_NULL, WPARAM(0), LPARAM(0)) };
    }
    // SAFETY: hands on what came.
    unsafe { DefWindowProcW(w, m, wp, lp) }
}

/// The window. It is never shown. `alone`: it hears nothing from Windows and is only there for the loop.
pub fn window(alone: bool) -> Result<HWND> {
    // SAFETY: the class and its name live as long as the program.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(told), hInstance: instance, lpszClassName: w!("Mantel.Pointers.Door"), ..Default::default() };
        RegisterClassW(&class);
        // Windows does not tell one that is only for messages when a setting changes.
        let parent = alone.then_some(HWND_MESSAGE);
        CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.lpszClassName, None, WS_POPUP, 0, 0, 0, 0, parent, None, Some(instance), None)
    }
}
/// [`Heard::Time`] once, after so many milliseconds; counted anew if it was running.
pub fn later(w: HWND, id: usize, ms: u32) {
    // SAFETY: no pointers.
    unsafe { SetTimer(Some(w), id, ms, None) };
}
pub fn done(w: HWND, id: usize) {
    // SAFETY: no pointers.
    let _ = unsafe { KillTimer(Some(w), id) };
}

/// A place in the registry, and an event that is set when something there is written.
struct Place {
    key: HKEY,
    event: HANDLE,
}
impl Place {
    fn open(path: PCWSTR) -> Option<Place> {
        // SAFETY: both handles are closed when it is dropped.
        unsafe {
            let mut key = HKEY::default();
            RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_NOTIFY, &mut key).is_ok().then_some(())?;
            match CreateEventW(None, false, false, None) {
                Ok(event) => Some(Place { key, event }).filter(Place::arm),
                Err(_) => {
                    let _ = RegCloseKey(key);
                    None
                }
            }
        }
    }
    /// It tells only once.
    fn arm(&self) -> bool {
        // SAFETY: both handles are open.
        unsafe { RegNotifyChangeKeyValue(self.key, false, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_THREAD_AGNOSTIC, Some(self.event), true) }.is_ok()
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        // SAFETY: opened by us.
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.event);
        }
    }
}

/// Only there while our pointers are switched on.
pub struct Watch {
    window: HWND,
    places: Vec<Place>,
    power: Option<HPOWERNOTIFY>,
    following: bool,
}
impl Watch {
    pub fn new(window: HWND) -> Watch {
        // SAFETY: the window is ours and stays until after this is dropped.
        unsafe {
            let _ = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
            let power = RegisterSuspendResumeNotification(HANDLE(window.0), DEVICE_NOTIFY_WINDOW_HANDLE).ok();
            Watch { window, places: [CURSORS, ACCESSIBILITY].into_iter().filter_map(Place::open).collect(), power, following: false }
        }
    }
    pub fn events(&self) -> Vec<HANDLE> {
        self.places.iter().map(|p| p.event).collect()
    }
    /// The event at this place was set.
    pub fn written(&mut self, i: usize) {
        if !self.places[i].arm() {
            self.places.remove(i);
        }
    }
    /// Hears the mouse move, which takes nothing from anybody.
    pub fn follow(&mut self, on: bool) {
        if self.following == on {
            return;
        }
        let d = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE }, hwndTarget: if on { self.window } else { HWND::default() } };
        // SAFETY: one whole structure.
        self.following = unsafe { RegisterRawInputDevices(&[d], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok() && on;
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.follow(false);
        // SAFETY: registered above.
        unsafe {
            let _ = WTSUnRegisterSessionNotification(self.window);
            if let Some(p) = self.power.take() {
                let _ = UnregisterSuspendResumeNotification(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_hears_when_windows_may_have_put_its_own_back() {
        for (m, w) in
            [(WM_SETTINGCHANGE, 0x57), (WM_SETTINGCHANGE, 0x2029), (WM_THEMECHANGED, 0), (WM_DISPLAYCHANGE, 32), (WM_POWERBROADCAST, 18), (WM_WTSSESSION_CHANGE, 8), (WM_WTSSESSION_CHANGE, 1)]
        {
            assert_eq!(meaning(m, w), Some(Heard::Again), "{m:#x} {w}");
        }
        assert_eq!(meaning(WM_SETTINGCHANGE, 0), Some(Heard::Looks), "the accent");
        assert_eq!([meaning(WM_POWERBROADCAST, 4), meaning(WM_WTSSESSION_CHANGE, 7), meaning(WM_NULL, 0)], [None; 3], "asleep, locked, nothing");
    }
}
