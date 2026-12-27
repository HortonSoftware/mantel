//! Hears what is to stop a run, only while there is one. The key and the mouse come as raw input, which reaches us whichever program has
//! the keyboard and takes nothing away from it. The key is asked for as a shortcut of Windows as well: that also comes while a program with
//! more rights is in front. The thread sleeps until Windows has something to say.
use crate::body::cornered;
use crate::brake::{Brake, Why};
use std::cell::{Cell, RefCell};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification, HPOWERNOTIFY};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// There always is one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StopKey {
    #[default]
    Esc,
    F8,
    F9,
    Pause,
}
impl StopKey {
    pub const ALL: [(StopKey, &str); 4] = [(StopKey::Esc, "Esc"), (StopKey::F8, "F8"), (StopKey::F9, "F9"), (StopKey::Pause, "Pause")];
    pub fn read(name: &str) -> Option<StopKey> {
        Self::ALL.iter().find(|k| k.1 == name).map(|k| k.0)
    }
    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
    fn code(self) -> u16 {
        [VK_ESCAPE, VK_F8, VK_F9, VK_PAUSE][self as usize].0
    }
}

/// What came from a mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moved {
    /// From a device, and not from a program such as this one.
    pub real: bool,
    /// How far, in the steps of the mouse.
    pub by: (i32, i32),
    /// A button went down, or the wheel was turned.
    pub pressed: bool,
}

/// Tells a person at the mouse from a table that was bumped into.
#[derive(Default)]
pub struct Moves {
    since: Duration,
    far: i32,
}
impl Moves {
    const FAR: i32 = 120;
    /// Enough to say that a hand which had the pointer still has it, but more than a mouse that trembles by itself.
    const STILL: i32 = 8;
    const SOON: Duration = Duration::from_millis(500);

    /// True once somebody uses it. Clicks count only from a device, or ours would. Our own output never moves the pointer in a way that
    /// comes here, so any movement counts; that of some touch pads names no device.
    pub fn used(&mut self, now: Duration, m: Moved) -> bool {
        if now.saturating_sub(self.since) > Self::SOON {
            (self.since, self.far) = (now, 0);
        }
        self.far = self.far.saturating_add(m.by.0.saturating_abs()).saturating_add(m.by.1.saturating_abs());
        (m.real && m.pressed) || self.far >= Self::FAR
    }
}

struct Ear {
    brake: Arc<Brake>,
    key: StopKey,
    mouse: bool,
    begin: Instant,
    moves: Moves,
    /// Of a device that says where it is and not how far it went.
    last: Option<(i32, i32)>,
}
impl Ear {
    fn mouse(&mut self, m: Moved) {
        // Before it clicks, moving the mouse is how one gets to the place.
        if !self.brake.live() {
            return;
        }
        if cornered() {
            self.brake.pull(Why::Corner);
        }
        let used = self.moves.used(self.begin.elapsed(), m);
        if used && self.mouse {
            self.brake.pull(Why::Mouse);
        }
        if used || (self.moves.far >= Moves::STILL && self.brake.theirs().is_some()) {
            self.brake.leave_pointer();
        }
    }
    fn key(&self, code: u16, down: bool) {
        if down && code == self.key.code() {
            self.brake.pull(Why::Key);
        }
    }
    fn raw(&mut self, r: &RAWINPUT) {
        // SAFETY: the header says which of them it is.
        unsafe {
            if r.header.dwType == RIM_TYPEKEYBOARD.0 {
                let k = r.data.keyboard;
                self.key(k.VKey, k.Flags as u32 & RI_KEY_BREAK == 0);
            } else if r.header.dwType == RIM_TYPEMOUSE.0 {
                let m = r.data.mouse;
                let at = (m.lLastX, m.lLastY);
                let by = if m.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 == 0 {
                    at
                } else {
                    // The whole screen has 65,536 steps, about 32 for a pixel.
                    let was = self.last.replace(at).unwrap_or(at);
                    ((at.0 - was.0) / 32, (at.1 - was.1) / 32)
                };
                let down = RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN | RI_MOUSE_MIDDLE_BUTTON_DOWN | RI_MOUSE_BUTTON_4_DOWN | RI_MOUSE_BUTTON_5_DOWN | RI_MOUSE_WHEEL;
                self.mouse(Moved { real: !r.header.hDevice.is_invalid(), by, pressed: m.Anonymous.Anonymous.usButtonFlags as u32 & down != 0 });
            }
        }
    }
}

thread_local! {
    static EAR: RefCell<Option<Ear>> = const { RefCell::new(None) };
    static SLEEP: Cell<HPOWERNOTIFY> = const { Cell::new(HPOWERNOTIFY(0)) };
}

pub struct Watch {
    window: isize,
    thread: Option<JoinHandle<()>>,
}
impl Watch {
    /// `listens`: to the keyboard and the mouse, too. Without it only the session is heard, for tests.
    pub fn new(brake: Arc<Brake>, key: StopKey, mouse: bool, listens: bool) -> Result<Watch> {
        let (tell, told) = channel();
        let ear = Ear { brake, key, mouse, begin: Instant::now(), moves: Moves::default(), last: None };
        let thread = std::thread::Builder::new().name("clicker watch".into()).spawn(move || {
            EAR.set(Some(ear));
            // SAFETY: the window belongs to this thread and is gone before the thread is.
            unsafe {
                // It has to get its turn also when a game wants everything.
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                let window = match open(key, listens) {
                    Ok(w) => w,
                    Err(e) => return drop(tell.send(Err(e))),
                };
                let _ = tell.send(Ok(window.0 as isize));
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                    DispatchMessageW(&m);
                }
                if listens {
                    let _ = register(RIDEV_REMOVE, HWND::default());
                }
            }
        })?;
        let window = told.recv().map_err(|_| Error::from(E_FAIL))??;
        Ok(Watch { window, thread: Some(thread) })
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: no pointers.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

const KEY: i32 = 1;

unsafe fn register(flags: RAWINPUTDEVICE_FLAGS, to: HWND) -> Result<()> {
    // The mouse and the keyboard, by the numbers that devices have.
    let all = [2, 6].map(|usage| RAWINPUTDEVICE { usUsagePage: 1, usUsage: usage, dwFlags: flags, hwndTarget: to });
    unsafe { RegisterRawInputDevices(&all, size_of::<RAWINPUTDEVICE>() as u32) }
}
unsafe fn open(key: StopKey, listens: bool) -> Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("Mantel.Clicker.Watch"), ..Default::default() };
        // Fails the second time, which is fine: it is there already.
        RegisterClassW(&class);
        // Only for messages: it is not on the desktop and can never be seen.
        let w = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None)?;
        // A window that is only for messages is not told of sleep unless it asks.
        match RegisterSuspendResumeNotification(HANDLE(w.0), DEVICE_NOTIFY_WINDOW_HANDLE) {
            Ok(s) => SLEEP.set(s),
            Err(e) => {
                let _ = DestroyWindow(w);
                return Err(e);
            }
        }
        let ready = WTSRegisterSessionNotification(w, NOTIFY_FOR_THIS_SESSION).and_then(|()| if listens { register(RIDEV_INPUTSINK, w) } else { Ok(()) });
        if let Err(e) = ready {
            let _ = DestroyWindow(w);
            return Err(e);
        }
        if listens {
            // Somebody else may have it. Raw input tells of it all the same.
            let _ = RegisterHotKey(Some(w), KEY, MOD_NOREPEAT, key.code() as u32);
        }
        Ok(w)
    }
}
fn ear(f: impl FnOnce(&mut Ear)) {
    EAR.with_borrow_mut(|e| {
        if let Some(e) = e {
            f(e)
        }
    });
}

unsafe extern "system" fn procedure(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_INPUT => {
                let mut r = RAWINPUT::default();
                let mut size = size_of::<RAWINPUT>() as u32;
                // Only mice and keyboards were asked for, and those fit in.
                let read = GetRawInputData(HRAWINPUT(lp.0 as _), RID_INPUT, Some((&raw mut r).cast()), &mut size, size_of::<RAWINPUTHEADER>() as u32);
                if read != u32::MAX && read > 0 {
                    ear(|e| e.raw(&r));
                }
                DefWindowProcW(w, m, wp, lp)
            }
            WM_HOTKEY => {
                ear(|e| e.brake.pull(Why::Key));
                LRESULT(0)
            }
            // Locked, unlocked, another user, a remote connection: whatever it is, nobody expects clicks after it.
            WM_WTSSESSION_CHANGE => {
                ear(|e| e.brake.pull(Why::Session));
                LRESULT(0)
            }
            // Before it sleeps, so that the button is up by then, or else after it.
            WM_POWERBROADCAST => {
                if [PBT_APMSUSPEND, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND].contains(&(wp.0 as u32)) {
                    ear(|e| e.brake.pull(Why::Slept));
                }
                LRESULT(1)
            }
            WM_CLOSE => {
                let _ = UnregisterHotKey(Some(w), KEY);
                let _ = WTSUnRegisterSessionNotification(w);
                let _ = DestroyWindow(w);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = UnregisterSuspendResumeNotification(SLEEP.take());
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(w, m, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn the_stop_key_stops_it_and_no_other() {
        for (key, name) in StopKey::ALL {
            assert_eq!((StopKey::read(name), key.name()), (Some(key), name));
            let brake = Brake::new().unwrap();
            let e = Ear { brake: brake.clone(), key, mouse: false, begin: Instant::now(), moves: Moves::default(), last: None };
            StopKey::ALL.iter().filter(|k| k.0 != key).for_each(|k| e.key(k.0.code(), true));
            e.key(key.code(), false);
            assert_eq!(brake.pulled(), None);
            e.key(key.code(), true);
            assert_eq!(brake.pulled(), Some(Why::Key), "also in the seconds before it starts");
        }
    }
    #[test]
    fn using_the_mouse_is_told_from_a_bump_and_from_our_own_clicks() {
        let by = |x, y| Moved { real: true, by: (x, y), pressed: false };
        let mut m = Moves::default();
        assert!(!(0..20).any(|i| m.used(ms(i * 300), by(9, -9))), "a little now and then");
        assert!((0..20).any(|i| m.used(ms(10_000 + i * 8), by(9, -9))), "a hand that moves it");
        let mut m = Moves::default();
        assert!(!(0..500).any(|i| m.used(ms(i), Moved { real: false, by: (0, 0), pressed: true })), "our own clicks");
        assert!(m.used(ms(500), Moved { real: true, by: (0, 0), pressed: true }));
        assert!(Moves::default().used(ms(0), Moved { real: false, by: (i32::MIN, 300), pressed: false }), "a touch pad");
    }
    #[test]
    fn a_hand_on_the_mouse_gets_the_pointer_even_if_it_does_not_stop_the_run() {
        let brake = Brake::new().unwrap();
        let mut e = Ear { brake: brake.clone(), key: StopKey::Esc, mouse: false, begin: Instant::now(), moves: Moves::default(), last: None };
        let by = |x| Moved { real: true, by: (x, 0), pressed: false };
        e.mouse(by(500));
        assert_eq!(brake.theirs(), None, "before it clicks there is nothing to leave");
        brake.go_live();
        e.mouse(by(20));
        assert_eq!(brake.theirs(), None, "a bump");
        e.mouse(by(200));
        let first = brake.theirs().expect("a throw");
        e.moves = Moves::default();
        std::thread::sleep(ms(5));
        e.mouse(by(1));
        assert_eq!(brake.theirs(), Some(first), "it trembles");
        e.mouse(by(10));
        assert!(brake.theirs().is_some_and(|t| t > first), "slowly on to a button");
    }
    #[test]
    fn sleep_stops_it_and_a_change_of_the_battery_does_not() {
        let brake = Brake::new().unwrap();
        let w = Watch::new(brake.clone(), StopKey::Esc, true, false).unwrap();
        // SAFETY: no pointers.
        let tell = |what: u32| unsafe { SendMessageW(HWND(w.window as _), WM_POWERBROADCAST, Some(WPARAM(what as usize)), Some(LPARAM(0))) };
        tell(PBT_APMPOWERSTATUSCHANGE);
        assert_eq!(brake.pulled(), None);
        tell(PBT_APMSUSPEND);
        assert_eq!(brake.pulled(), Some(Why::Slept));
    }
    /// The window is only for messages and listens to neither keys nor mouse. Windows itself would send the same message.
    #[test]
    fn a_change_of_the_session_stops_it() {
        let brake = Brake::new().unwrap();
        let w = Watch::new(brake.clone(), StopKey::Esc, true, false).unwrap();
        assert_eq!(brake.wait(ms(50)), None);
        const LOCKED: usize = 7;
        // SAFETY: no pointers.
        unsafe { PostMessageW(Some(HWND(w.window as _)), WM_WTSSESSION_CHANGE, WPARAM(LOCKED), LPARAM(0)).unwrap() };
        assert_eq!(brake.wait(ms(5000)), Some(Why::Session));
        drop(w);
    }
}
