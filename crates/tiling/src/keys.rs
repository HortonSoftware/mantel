//! Win and the arrows, while an arranged window is in front. Explorer has registered them, so `RegisterHotKey` cannot have them, and they
//! have to be kept from Windows before it snaps the window. All others pass: with Ctrl or Alt, and over any window that is not arranged.
//!
//! This is here and not in Core because only this module knows at each moment which windows these are. The hook is there only while there
//! are some. [`Machine`] decides and knows nothing of Windows, so it is tested with made-up keys. The hook allocates nothing, takes no lock
//! and writes nothing down; what it knows is which arrow is down and ours, and during a drag whether Shift is.
use crate::engine::Id;
use crate::geom::Way;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst};
use std::sync::mpsc::channel;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// An arrow that comes down again within this time is still the same press. The slowest repeat that Windows offers is 2 seconds.
const SAME_PRESS: u32 = 2_500;
/// To the window of the desk: which way, 4 more with Shift, and the window.
pub const PRESSED: u32 = WM_APP + 1;
/// To the window of the desk: whether Shift is held now, during a drag.
pub const SHIFT: u32 = WM_APP + 2;
const END: u32 = WM_APP + 3;
/// A key that no keyboard has. After it Windows does not take Win for pressed alone, so Start stays shut.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
const OURS: usize = 0x4D54_4C57;

pub const WAYS: [Way; 4] = [Way::Left, Way::Up, Way::Right, Way::Down];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// Not ours.
    Pass,
    /// Ours, and nobody else hears of it.
    Keep,
    /// Kept, and this is the moment. The number is that of the way.
    Fire(usize, bool),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Machine {
    /// By way: the arrow that is down was kept, and was last heard of at this time.
    kept: [Option<u32>; 4],
}
impl Machine {
    const NEW: Machine = Machine { kept: [None; 4] };

    /// `held` says what Windows takes to be held before this event. `at` is in milliseconds and may start over.
    pub fn step(&mut self, key: u16, down: bool, at: u32, arranged: bool, held: impl Fn(VIRTUAL_KEY) -> bool) -> Verdict {
        let Some(i) = usize::from(key).checked_sub(VK_LEFT.0.into()).filter(|i| *i < 4) else { return Verdict::Pass };
        let kept = self.kept[i].take();
        if !down {
            // A release goes where its press went.
            return if kept.is_some() { Verdict::Keep } else { Verdict::Pass };
        }
        // Also after Win was let go.
        if kept.is_some_and(|last| at.wrapping_sub(last) < SAME_PRESS) {
            self.kept[i] = Some(at);
            return Verdict::Keep;
        }
        let shift = held(VK_SHIFT);
        let win = held(VK_LWIN) || held(VK_RWIN);
        // One that is held already is one that Windows has.
        if !arranged || !win || held(VK_CONTROL) || held(VK_MENU) || held(VIRTUAL_KEY(key)) || (shift && i % 2 == 1) {
            return Verdict::Pass;
        }
        self.kept[i] = Some(at);
        Verdict::Fire(i, shift)
    }
    fn keeps(&self, at: u32) -> bool {
        self.kept.iter().flatten().any(|last| at.wrapping_sub(*last) < SAME_PRESS)
    }
}

/// The window of the desk.
static DESK: AtomicIsize = AtomicIsize::new(0);
/// The windows that are arranged, and then zeros. With more than these, Windows has the keys over the rest, and the desk understands what
/// comes of it.
static ARRANGED: [AtomicIsize; 64] = [const { AtomicIsize::new(0) }; 64];
static DRAG: AtomicBool = AtomicBool::new(false);

pub fn arranged(ids: &[Id]) {
    for (i, a) in ARRANGED.iter().enumerate() {
        a.store(ids.get(i).copied().unwrap_or(0), SeqCst);
    }
}
/// The person has a window in hand, and Shift matters.
pub fn drag(on: bool) {
    DRAG.store(on, SeqCst);
}
pub fn shift() -> bool {
    down(VK_SHIFT)
}
/// Whether the first button of the mouse is held, whichever the person has chosen for that.
pub fn button() -> bool {
    // SAFETY: no pointers.
    down(if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 { VK_RBUTTON } else { VK_LBUTTON })
}
fn down(k: VIRTUAL_KEY) -> bool {
    // SAFETY: no pointers.
    unsafe { GetAsyncKeyState(k.0.into()) < 0 }
}

thread_local! {
    static STATE: Cell<Machine> = const { Cell::new(Machine::NEW) };
    static SHIFTED: Cell<Option<bool>> = const { Cell::new(None) };
}

unsafe extern "system" fn hear(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: with HC_ACTION Windows hands over a KBDLLHOOKSTRUCT that lives through the call. No cell is borrowed while a key is sent,
    // which leads back into here.
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if k.dwExtraInfo != OURS {
                let (key, is_down) = (k.vkCode as u16, matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN));
                if DRAG.load(SeqCst) {
                    let other = match VIRTUAL_KEY(key) {
                        VK_LSHIFT => Some(VK_RSHIFT),
                        VK_RSHIFT => Some(VK_LSHIFT),
                        _ => None,
                    };
                    if let Some(s) = other.map(|o| is_down || down(o)).filter(|s| SHIFTED.get() != Some(*s)) {
                        SHIFTED.set(Some(s));
                        post(SHIFT, s.into(), 0);
                    }
                } else {
                    SHIFTED.set(None);
                }
                if (VK_LEFT.0..=VK_DOWN.0).contains(&key) {
                    let front = GetForegroundWindow().0 as isize;
                    let ours = front != 0 && ARRANGED.iter().map(|a| a.load(SeqCst)).take_while(|a| *a != 0).any(|a| a == front);
                    let (mut m, was) = (STATE.get(), STATE.get());
                    let v = m.step(key, is_down, GetTickCount(), ours, down);
                    STATE.set(m);
                    match v {
                        Verdict::Pass => {}
                        Verdict::Keep => return LRESULT(1),
                        Verdict::Fire(way, far) if nothing() && post(PRESSED, way + 4 * usize::from(far), front) => return LRESULT(1),
                        // Some games let nobody send keys. Then Windows does it, and Start does not open.
                        Verdict::Fire(..) => STATE.set(was),
                    }
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
fn post(m: u32, w: usize, l: isize) -> bool {
    // SAFETY: no pointers.
    unsafe { PostMessageW(Some(HWND(DESK.load(SeqCst) as _)), m, WPARAM(w), LPARAM(l)) }.is_ok()
}
/// At once, and not when the hook has returned: under load the release of Win could be faster.
fn nothing() -> bool {
    let press = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: NOTHING, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } } };
    // SAFETY: the inputs live through the call.
    unsafe { SendInput(&[press(KEYBD_EVENT_FLAGS(0)), press(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) == 2 }
}

/// The keys are heard as long as this lives. An arrow that is down when it goes is kept until it is let go of, by the thread alone, or
/// Windows would take its next repeat for a press.
pub struct Keys(u32);
impl Keys {
    /// None if Windows refuses.
    pub fn start(desk: isize) -> Option<Keys> {
        DESK.store(desk, SeqCst);
        let (tell, told) = channel();
        let thread = std::thread::Builder::new().name("mantel win+arrows".into()).spawn(move || {
            // SAFETY: the hook is a function of this program, and is called on this thread only. The message lives through every call.
            unsafe {
                // Every key of the person waits for this thread.
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hear), None, 0);
                let mut m = MSG::default();
                // Makes the queue, so that the end is not lost.
                let _ = PeekMessageW(&mut m, None, WM_APP, WM_APP, PM_NOREMOVE);
                let _ = tell.send(hook.is_ok().then(|| GetCurrentThreadId()));
                let Ok(hook) = hook else { return };
                while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                    if matches!(m.message, END | WM_TIMER) && (!STATE.get().keeps(GetTickCount()) || SetTimer(None, m.wParam.0, 100, None) == 0) {
                        break;
                    }
                }
                let _ = UnhookWindowsHookEx(hook);
            }
        });
        thread.ok()?;
        told.recv().ok().flatten().map(Keys)
    }
}
impl Drop for Keys {
    fn drop(&mut self) {
        // SAFETY: no pointers.
        let _ = unsafe { PostThreadMessageW(self.0, END, WPARAM(0), LPARAM(0)) };
    }
}

#[cfg(test)]
mod tests {
    use super::Verdict::*;
    use super::*;

    const LEFT: u16 = VK_LEFT.0;
    const UP: u16 = VK_UP.0;
    const RIGHT: u16 = VK_RIGHT.0;

    #[test]
    fn arrows_are_ours_only_with_win_over_an_arranged_window() {
        let win = |k: VIRTUAL_KEY| k == VK_LWIN;
        let both = |k: VIRTUAL_KEY| k == VK_RWIN || k == VK_SHIFT;
        let mut m = Machine::default();
        assert_eq!(m.step(LEFT, true, 10, true, win), Fire(0, false));
        assert_eq!(m.step(LEFT, true, 500, false, win), Keep, "held down it counts once, wherever the window is by now");
        assert_eq!(m.step(LEFT, true, 900, true, |_| false), Keep, "also when Win was let go first");
        assert_eq!((m.step(LEFT, false, 950, true, |_| false), m.step(LEFT, false, 960, true, win)), (Keep, Pass));
        assert_eq!((m.step(LEFT, true, 970, true, win), m.step(LEFT, false, 980, true, win)), (Fire(0, false), Keep), "twice is twice");
        assert_eq!((m.step(RIGHT, true, 1000, true, both), m.step(UP, true, 1000, true, both)), (Fire(2, true), Pass));
        for more in [VK_CONTROL, VK_MENU, VK_UP] {
            assert_eq!(m.step(UP, true, 1000, true, |k| k == VK_LWIN || k == more), Pass, "{more:?}");
            assert_eq!(m.step(UP, false, 1000, true, win), Pass);
        }
        assert_eq!((m.step(UP, true, 1000, false, win), m.step(UP, true, 1000, true, |_| false), m.step(VK_A.0, true, 1000, true, win)), (Pass, Pass, Pass));
        assert_eq!(WAYS[usize::from(VK_DOWN.0 - LEFT)], Way::Down);
    }
    #[test]
    fn an_arrow_whose_release_was_lost_is_not_kept_for_ever() {
        let win = |k: VIRTUAL_KEY| k == VK_LWIN;
        let mut m = Machine::default();
        m.step(LEFT, true, u32::MAX - 10, true, win);
        assert!(m.keeps(100) && !m.keeps(SAME_PRESS));
        assert_eq!((m.step(LEFT, true, SAME_PRESS, true, |_| false), m.step(LEFT, true, SAME_PRESS + 9, true, win)), (Pass, Fire(0, false)));
    }
}
