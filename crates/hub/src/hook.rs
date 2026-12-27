//! Win+Shift+S. Explorer has registered it for the Snipping Tool, so `RegisterHotKey` cannot have it, and the S has to be
//! kept from Windows before Explorer gets it. This is the only place in Core that sees keys that are not ours.
//!
//! [`Machine`] decides and knows nothing of Windows, so it is tested with made-up keys. The hook asks it and does no more:
//! it allocates nothing, takes no lock and writes nothing down. What it knows of the keyboard is whether Win is held and
//! whether the S that is down is ours.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// An S that comes down again within this time is still the same press. The slowest repeat that Windows offers is 2 seconds.
const SAME_PRESS: u32 = 2_500;
/// Somebody may hide Win from Windows. So long after its last sign it was let go of where nobody saw it.
const STILL_HELD: u32 = 5_000;
/// How long to wait for [`PRIVATE`] to come back, in milliseconds. Normally it is there at once. It is let go of no sooner.
const LATE: u32 = 100;
/// How often to look whether Windows still calls the hook, in milliseconds.
const LOOK: u32 = 15_000;
/// To the thread of the hook: the keys were pressed, and whether [`PRIVATE`] was sent.
const PRESSED: u32 = WM_APP;
/// To the thread of the hook: nobody wants the keys any more.
const END: u32 = WM_APP + 1;

/// A number that belongs to no key. Sending it does two things: Windows sees that Win was not pressed alone, so Start stays
/// shut, and as it is registered for this thread, it comes back as `WM_HOTKEY`, which is what lets a process come to the front.
pub const PRIVATE: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
const OURS: usize = 0x4D54_4C53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Not ours.
    Pass,
    /// Ours, and nobody else hears of it.
    Keep,
    /// Kept, and this is the moment.
    Fire,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Win {
    Up,
    /// It came down at this time, and Windows does not say that it is held: too early, or somebody hides it.
    Unseen(u32),
    /// Windows knows. From now on it is asked, because it also hears of a release that we cannot see.
    Seen,
}

#[derive(Clone, Copy, Debug)]
pub struct Machine {
    /// Left and right.
    win: [Win; 2],
    /// The S that is down was kept, and was last heard of at this time.
    kept: Option<u32>,
    /// Nobody wants the keys any more. Only the S that is down is still kept, or Windows would take its next repeat for a press.
    over: bool,
}

impl Default for Machine {
    fn default() -> Self {
        Self::NEW
    }
}

impl Machine {
    const NEW: Machine = Machine { win: [Win::Up; 2], kept: None, over: false };

    /// For a new hook, while the one before it may still keep an S.
    pub fn after(kept: Option<u32>) -> Machine {
        Machine { kept, ..Self::NEW }
    }
    pub fn end(&mut self) {
        self.over = true;
    }
    /// The S that is down is ours, as far as we know.
    pub fn keeps(&self, at: u32) -> bool {
        self.kept.is_some_and(|last| at.wrapping_sub(last) < SAME_PRESS)
    }

    /// `held` says what Windows takes to be held before this event. `at` is in milliseconds and may start over.
    pub fn step(&mut self, key: u16, down: bool, at: u32, held: impl Fn(VIRTUAL_KEY) -> bool) -> Verdict {
        let key = VIRTUAL_KEY(key);
        match key {
            VK_LWIN | VK_RWIN => {
                self.win[usize::from(key == VK_RWIN)] = match down {
                    false => Win::Up,
                    true if held(key) => Win::Seen,
                    true => Win::Unseen(at),
                };
                Verdict::Pass
            }
            // A release goes where its press went.
            VK_S if !down => self.kept.take().map_or(Verdict::Pass, |_| Verdict::Keep),
            VK_S => {
                // Also after Win was let go: the letter must not be typed then.
                if self.keeps(at) {
                    self.kept = Some(at);
                    return Verdict::Keep;
                }
                // Its release was lost, to the lock screen or to a program with more rights.
                self.kept = None;
                // The second is an S that was held before, and Windows has it.
                if !self.win_held(at, &held) || self.over || held(VK_S) || !held(VK_SHIFT) || held(VK_CONTROL) || held(VK_MENU) {
                    return Verdict::Pass;
                }
                self.kept = Some(at);
                Verdict::Fire
            }
            _ => {
                if self.win.iter().any(|w| matches!(w, Win::Unseen(_))) {
                    self.win_held(at, &held);
                }
                Verdict::Pass
            }
        }
    }

    fn win_held(&mut self, at: u32, held: &impl Fn(VIRTUAL_KEY) -> bool) -> bool {
        for (w, key) in self.win.iter_mut().zip([VK_LWIN, VK_RWIN]) {
            *w = match *w {
                // Held since before the hook was there.
                _ if held(key) => Win::Seen,
                Win::Unseen(since) if at.wrapping_sub(since) < STILL_HELD => Win::Unseen(since),
                _ => Win::Up,
            };
        }
        self.win != [Win::Up; 2]
    }
}

/// The thread whose hook counts. One that is still there for its last S stands aside for a new one.
static NEWEST: AtomicU32 = AtomicU32::new(0);
/// What the machine that counts has in `kept`, for the next one: 0 for none, or the time with a bit above it.
static KEPT: AtomicU64 = AtomicU64::new(0);
const SOME: u64 = 1 << 32;

thread_local! {
    static STATE: Cell<Machine> = const { Cell::new(Machine::NEW) };
    /// The keys were pressed, and nobody was told yet.
    static WAITING: Cell<bool> = const { Cell::new(false) };
    /// [`PRIVATE`] was sent and not let go of yet.
    static DOWN: Cell<bool> = const { Cell::new(false) };
    /// When Windows last called the hook.
    static HEARD: Cell<u32> = const { Cell::new(0) };
}

unsafe extern "system" fn hear(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: with HC_ACTION Windows hands over a KBDLLHOOKSTRUCT that lives through the call. No cell is borrowed while
    // `call` sends keys, which leads back into here.
    unsafe {
        if code == HC_ACTION as i32 {
            let now = GetTickCount();
            HEARD.set(now);
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if k.dwExtraInfo != OURS && NEWEST.load(SeqCst) == GetCurrentThreadId() {
                let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let mut m = STATE.get();
                let v = m.step(k.vkCode as u16, down, now, |k| GetAsyncKeyState(k.0.into()) < 0);
                STATE.set(m);
                KEPT.store(m.kept.map_or(0, |at| SOME | u64::from(at)), SeqCst);
                if v == Verdict::Fire {
                    call();
                }
                if v != Verdict::Pass {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// At once, and not when the hook has returned: under load the release of Win could be faster. [`PRIVATE`] stays down here,
/// because its release goes to the program in front, which could then count as the last one to hear a key.
fn call() {
    WAITING.set(true);
    let sent = send_private(true);
    // SAFETY: no pointers. The message goes to this thread.
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), PRESSED, WPARAM(sent.into()), LPARAM(0)) };
}

fn send_private(down: bool) -> bool {
    let flags = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: PRIVATE, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } },
    };
    // SAFETY: the input lives through the call.
    let sent = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) } == 1;
    if sent {
        DOWN.set(down);
    }
    sent
}

/// There was input after the hook was last called. It may have been the mouse; Windows does not say.
fn missed(heard: u32, input: u32) -> bool {
    // The two times of one key are not quite the same.
    input.wrapping_sub(heard) as i32 > 100
}

/// Presses are heard as long as this lives. An S that is down when it goes is kept until it is let go of, by the thread alone.
pub(crate) struct Hook(u32, Receiver<()>);

impl Hook {
    /// `pressed` is called on the thread of the hook, between two keys, so it only passes the news on. None if Windows refuses.
    pub fn start(pressed: impl Fn() + Send + 'static) -> Option<Hook> {
        let ((tell, told), (over, ended)) = (channel(), channel());
        let thread = std::thread::Builder::new().name("mantel win+shift+s".into()).spawn(move || {
            // SAFETY: the hook is a function of this program, and is called on this thread only.
            unsafe {
                // Every key of the person waits for this thread.
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hear), None, 0);
                if hook.is_ok() {
                    // No key comes in between, because it would need this thread.
                    NEWEST.store(GetCurrentThreadId(), SeqCst);
                    let kept = KEPT.load(SeqCst);
                    STATE.set(Machine::after((kept & SOME != 0).then_some(kept as u32)));
                    HEARD.set(GetTickCount());
                }
                // That has made the queue as well, or this does.
                let _ = PeekMessageW(&mut MSG::default(), None, WM_APP, WM_APP, PM_NOREMOVE);
                let _ = tell.send(hook.is_ok().then(|| GetCurrentThreadId()));
                if let Ok(hook) = hook {
                    run(hook, &pressed, over);
                }
            }
        });
        thread.ok()?;
        Some(Hook(told.recv().ok().flatten()?, ended))
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: no pointers.
        let _ = unsafe { PostThreadMessageW(self.0, END, WPARAM(0), LPARAM(0)) };
        // Until the private key is free for the next one. It does not wait for the person to let go of the S.
        let _ = self.1.recv();
    }
}

/// # Safety
/// On the thread that has set the hook.
unsafe fn run(mut hook: HHOOK, pressed: &dyn Fn(), over: Sender<()>) {
    let answer = || {
        if WAITING.take() {
            pressed();
        }
    };
    let mut over = Some(over);
    let mut m = MSG::default();
    // SAFETY: the message lives through every call; keys and timers without a window belong to this thread.
    unsafe {
        let keeps = || NEWEST.load(SeqCst) == GetCurrentThreadId() && STATE.get().keeps(GetTickCount());
        let private = RegisterHotKey(None, 1, MOD_WIN | MOD_SHIFT, PRIVATE.0.into()).is_ok();
        SetTimer(None, 0, LOOK, None);
        // Runs from a press until all that came of it is done.
        let mut tick = 0;
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            match m.message {
                WM_HOTKEY => answer(),
                PRESSED => {
                    // Without the way through Windows the picture is still taken, only the keyboard may stay where it is.
                    if m.wParam.0 == 0 || !private {
                        answer();
                    }
                    // A second press starts it anew.
                    tick = SetTimer(None, tick, LATE, None);
                }
                END => {
                    WAITING.set(false);
                    let mut state = STATE.get();
                    state.end();
                    STATE.set(state);
                    // Now, because the program may end right after this.
                    if DOWN.get() {
                        send_private(false);
                    }
                    let _ = UnregisterHotKey(None, 1);
                    over = None;
                    if !keeps() {
                        break;
                    }
                    tick = SetTimer(None, tick, LATE, None);
                    if tick == 0 {
                        break;
                    }
                }
                WM_TIMER if m.wParam.0 == tick => {
                    answer();
                    // The private key goes up with the S, as with any other shortcut.
                    if keeps() {
                        continue;
                    }
                    if over.is_none() {
                        break;
                    }
                    if !DOWN.get() || send_private(false) {
                        let _ = KillTimer(None, tick);
                        tick = 0;
                    }
                }
                // Windows drops a hook that was too slow and says nothing. A new one costs nothing.
                // No key comes in between, because it would need this thread.
                WM_TIMER if over.is_some() => {
                    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
                    if GetLastInputInfo(&mut last).as_bool() && missed(HEARD.get(), last.dwTime) {
                        if let Ok(new) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hear), None, 0) {
                            let _ = UnhookWindowsHookEx(hook);
                            hook = new;
                            HEARD.set(GetTickCount());
                        }
                    }
                }
                _ => {}
            }
        }
        let _ = UnhookWindowsHookEx(hook);
    }
}

#[cfg(test)]
mod tests {
    use super::Verdict::{Fire, Keep, Pass};
    use super::*;
    use std::collections::HashSet;

    const LWIN: u16 = VK_LWIN.0;
    const RWIN: u16 = VK_RWIN.0;
    const LSHIFT: u16 = VK_LSHIFT.0;
    const RSHIFT: u16 = VK_RSHIFT.0;
    const S: u16 = VK_S.0;

    /// A keyboard with this machine between it and Windows.
    #[derive(Default)]
    struct Desk {
        m: Machine,
        /// What Windows takes to be held.
        held: HashSet<u16>,
        at: u32,
    }
    impl Desk {
        fn held(all: &HashSet<u16>, k: VIRTUAL_KEY) -> bool {
            let any = |ks: &[VIRTUAL_KEY]| ks.iter().any(|k| all.contains(&k.0));
            match k {
                VK_SHIFT => any(&[VK_LSHIFT, VK_RSHIFT]),
                VK_CONTROL => any(&[VK_LCONTROL, VK_RCONTROL]),
                VK_MENU => any(&[VK_LMENU, VK_RMENU]),
                k => any(&[k]),
            }
        }
        fn key(&mut self, k: u16, down: bool) -> Verdict {
            self.at = self.at.wrapping_add(30);
            let v = self.m.step(k, down, self.at, |k| Self::held(&self.held, k));
            if v == Pass {
                self.unseen(k, down);
            }
            v
        }
        /// Windows hears of it and we do not.
        fn unseen(&mut self, k: u16, down: bool) {
            if down {
                self.held.insert(k);
            } else {
                self.held.remove(&k);
            }
        }
        fn all(&mut self, keys: &[(u16, bool)]) -> Vec<Verdict> {
            keys.iter().map(|k| self.key(k.0, k.1)).collect()
        }
    }

    #[test]
    fn snip_keys_in_any_order_and_on_either_side() {
        for win in [LWIN, RWIN] {
            for shift in [LSHIFT, RSHIFT] {
                for down in [[win, shift], [shift, win]] {
                    for up in [[win, shift, S], [win, S, shift], [shift, win, S], [shift, S, win], [S, win, shift], [S, shift, win]] {
                        let mut d = Desk { at: u32::MAX - 100, ..Desk::default() };
                        assert_eq!(d.all(&[(down[0], true), (down[1], true), (S, true)]), [Pass, Pass, Fire]);
                        for k in up {
                            assert_eq!(d.key(k, false), if k == S { Keep } else { Pass });
                        }
                        assert!(d.held.is_empty(), "Windows believes that nothing is held");
                        assert_eq!(d.all(&[(S, true), (S, false)]), [Pass, Pass], "a plain s");
                    }
                }
            }
        }
    }

    #[test]
    fn snip_keys_held_down_count_once() {
        let mut d = Desk::default();
        d.all(&[(LWIN, true), (LWIN, true), (LSHIFT, true)]);
        assert_eq!(d.all(&[(S, true), (S, true), (S, true)]), [Fire, Keep, Keep]);
        assert_eq!(d.all(&[(LWIN, false), (S, true), (LSHIFT, false), (S, true), (S, false)]), [Pass, Keep, Pass, Keep, Keep], "no letter is typed");
        // Twice with Win and Shift held is twice.
        d.all(&[(LWIN, true), (LSHIFT, true)]);
        assert_eq!(d.all(&[(S, true), (S, false), (S, true), (S, false)]), [Fire, Keep, Fire, Keep]);
    }

    #[test]
    fn snip_keys_leave_everything_else_alone() {
        const E: u16 = VK_E.0;
        for keys in [
            &[S][..],
            &[LSHIFT, S],
            &[LWIN, S],
            &[LWIN, LSHIFT, E],
            &[LWIN, LSHIFT, VK_LCONTROL.0, S],
            &[LWIN, VK_RMENU.0, LSHIFT, S],
            &[VK_LCONTROL.0, LSHIFT, S],
            // Windows has the S already.
            &[S, LWIN, LSHIFT, S],
        ] {
            let mut d = Desk::default();
            assert!(keys.iter().all(|k| d.key(*k, true) == Pass), "{keys:?}");
            assert!(keys.iter().all(|k| d.key(*k, false) == Pass), "{keys:?}");
        }
    }

    #[test]
    fn snip_keys_after_a_release_that_nobody_saw() {
        // Win+L, and Win is let go on the lock screen.
        let mut d = Desk::default();
        d.all(&[(LWIN, true), (VK_L.0, true)]);
        d.unseen(LWIN, false);
        d.unseen(VK_L.0, false);
        assert_eq!(d.all(&[(LSHIFT, true), (S, true), (S, false)]), [Pass; 3], "a capital s");
        // The same with Win alone, and later.
        let mut d = Desk::default();
        d.key(LWIN, true);
        d.unseen(LWIN, false);
        d.at += STILL_HELD;
        assert_eq!(d.all(&[(LSHIFT, true), (S, true)]), [Pass; 2]);
        // The S that was kept is let go of over a program with more rights.
        let mut d = Desk::default();
        d.all(&[(LWIN, true), (LSHIFT, true), (S, true)]);
        d.unseen(LWIN, false);
        d.unseen(LSHIFT, false);
        d.at += SAME_PRESS;
        assert_eq!(d.all(&[(S, true), (S, false)]), [Pass; 2]);
        d.all(&[(LWIN, true), (LSHIFT, true)]);
        assert_eq!(d.key(S, true), Fire);
    }

    #[test]
    fn snip_keys_when_win_is_older_than_the_hook_or_hidden() {
        let mut d = Desk { held: HashSet::from([RWIN, LSHIFT]), ..Desk::default() };
        assert_eq!(d.all(&[(S, true), (S, false), (RWIN, false), (S, true)]), [Fire, Keep, Pass, Pass]);
        // Whoever is behind us keeps Win from Windows.
        let mut d = Desk::default();
        d.key(LWIN, true);
        d.unseen(LWIN, false);
        assert_eq!(d.all(&[(LSHIFT, true), (S, true), (S, false)]), [Pass, Fire, Keep]);
        assert_eq!(d.all(&[(LWIN, false), (S, true)]), [Pass, Pass]);
    }

    #[test]
    fn snip_keys_given_back_while_the_s_is_down() {
        let mut d = Desk::default();
        d.all(&[(LWIN, true), (LSHIFT, true), (S, true)]);
        d.m.end();
        assert_eq!(d.all(&[(S, true), (LWIN, false), (S, true), (S, false)]), [Keep, Pass, Keep, Keep], "neither the Snipping Tool nor a letter");
        assert!(!d.m.keeps(d.at));
        d.key(LWIN, true);
        assert_eq!(d.all(&[(S, true), (S, false)]), [Pass; 2], "from now on Windows has them");
        // Its release was lost: it is not kept for ever.
        let mut d = Desk::default();
        d.all(&[(LWIN, true), (LSHIFT, true), (S, true)]);
        d.m.end();
        assert!(d.m.keeps(d.at + SAME_PRESS - 1) && !d.m.keeps(d.at + SAME_PRESS));
    }

    #[test]
    fn snip_keys_with_a_new_hook_while_the_s_is_down() {
        // The module crashed on the picture and is there again: the same press must not take another.
        let mut d = Desk::default();
        d.all(&[(LWIN, true), (LSHIFT, true), (S, true)]);
        d.m = Machine::after(d.m.kept);
        assert_eq!(d.all(&[(S, true), (S, false), (S, true)]), [Keep, Keep, Fire]);
    }

    #[test]
    fn snip_hook_is_renewed_only_after_input_it_did_not_hear() {
        assert!(!missed(5_000, 5_000) && !missed(5_000, 5_016) && !missed(5_000, 1_000), "nothing since");
        assert!(missed(5_000, 6_000));
        assert!(missed(u32::MAX - 100, 900) && !missed(900, u32::MAX - 100), "the clock starts over");
    }
}
