//! The keys of Windows. Core decides in `shortcuts`; this only asks Windows for them and says when they are pressed.

use crate::hook::Hook;
use mantel_protocol::manifest::Keys;
use std::io;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Hears the number of a shortcut that was pressed. Must not take long.
pub type Pressed = Box<dyn Fn(u32) + Send>;

pub trait Keyboard: Send {
    /// Once, before anything else.
    fn listen(&mut self, pressed: Pressed) -> io::Result<()>;
    /// False if somebody else has them. Nothing is ever taken away from anybody.
    fn take(&mut self, number: u32, keys: &Keys) -> bool;
    fn give_back(&mut self, number: u32);
    /// This process may come to the front now, as an answer to the keys that were just pressed.
    fn let_forward(&self, process: u32);
}

/// Has every key free and never hears one: for tests and scratch copies, which must not take keys from the person.
pub struct NoKeyboard;

impl Keyboard for NoKeyboard {
    fn listen(&mut self, _: Pressed) -> io::Result<()> {
        Ok(())
    }
    fn take(&mut self, _: u32, _: &Keys) -> bool {
        true
    }
    fn give_back(&mut self, _: u32) {}
    fn let_forward(&self, _: u32) {}
}

enum Job {
    Take(u32, HOT_KEY_MODIFIERS, u32, Sender<bool>),
    GiveBack(u32),
}

/// `RegisterHotKey`, on a thread of its own: Windows tells only the thread that asked for the keys. It sleeps until one is pressed.
/// Win+Shift+S goes another way, see [`crate::hook`], and is there only while somebody has it.
#[derive(Default)]
pub struct HotKeys(Option<(u32, Sender<Job>)>, Option<(u32, Hook)>);

impl HotKeys {
    fn ask(&self, job: Job) {
        if let Some((thread, jobs)) = &self.0 {
            if jobs.send(job).is_ok() {
                // SAFETY: no pointers. The thread has made its queue before we knew its number.
                let _ = unsafe { PostThreadMessageW(*thread, WM_APP, WPARAM(0), LPARAM(0)) };
            }
        }
    }
}

impl Keyboard for HotKeys {
    fn listen(&mut self, pressed: Pressed) -> io::Result<()> {
        let ((jobs, todo), (tell, told)) = (channel(), channel());
        std::thread::Builder::new().name("mantel shortcuts".into()).spawn(move || run(&pressed, &todo, &tell))?;
        self.0 = Some((told.recv().map_err(io::Error::other)?, jobs));
        Ok(())
    }

    fn take(&mut self, number: u32, keys: &Keys) -> bool {
        if keys.is_snip() {
            let (Some((thread, _)), None) = (&self.0, &self.1) else { return false };
            let thread = *thread;
            // From here on like any other keys.
            // SAFETY: no pointers.
            let hook = Hook::start(move || drop(unsafe { PostThreadMessageW(thread, WM_HOTKEY, WPARAM(number as usize), LPARAM(0)) }));
            self.1 = hook.map(|h| (number, h));
            return self.1.is_some();
        }
        let Some(code) = code(&keys.key) else { return false };
        let held = [(keys.ctrl, MOD_CONTROL), (keys.alt, MOD_ALT), (keys.shift, MOD_SHIFT), (keys.win, MOD_WIN)];
        // Holding them down counts once.
        let held = held.into_iter().filter(|h| h.0).fold(MOD_NOREPEAT, |all, h| all | h.1);
        let (tell, told) = channel();
        self.ask(Job::Take(number, held, code, tell));
        told.recv().unwrap_or(false)
    }

    fn give_back(&mut self, number: u32) {
        if self.1.take_if(|h| h.0 == number).is_none() {
            self.ask(Job::GiveBack(number));
        }
    }

    fn let_forward(&self, process: u32) {
        // SAFETY: no pointers. Windows says no if we were not the last to hear a key, and then nothing comes to the front.
        let _ = unsafe { AllowSetForegroundWindow(process) };
    }
}

impl Drop for HotKeys {
    fn drop(&mut self) {
        self.1 = None;
        if let Some((thread, _)) = self.0.take() {
            // SAFETY: no pointers. Windows takes the keys back when the thread ends.
            let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

fn run(pressed: &Pressed, todo: &Receiver<Job>, tell: &Sender<u32>) {
    let mut m = MSG::default();
    // SAFETY: the message lives through every call; keys without a window belong to this thread.
    unsafe {
        // Makes the queue, so that nothing that is posted from now on is lost.
        let _ = PeekMessageW(&mut m, None, WM_APP, WM_APP, PM_NOREMOVE);
        let _ = tell.send(GetCurrentThreadId());
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            match m.message {
                WM_HOTKEY => pressed(m.wParam.0 as u32),
                WM_APP => {
                    for job in todo.try_iter() {
                        match job {
                            Job::Take(n, held, code, tell) => drop(tell.send(RegisterHotKey(None, n as i32, held, code).is_ok())),
                            Job::GiveBack(n) => drop(UnregisterHotKey(None, n as i32)),
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// What Windows calls a key of [`Keys`].
fn code(key: &str) -> Option<u32> {
    let named = [VK_SPACE, VK_RETURN, VK_TAB, VK_ESCAPE, VK_BACK, VK_INSERT, VK_DELETE, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_SNAPSHOT];
    if let Some(i) = Keys::NAMED.iter().position(|n| *n == key) {
        return Some(named[i].0.into());
    }
    match key.as_bytes() {
        // Letters and digits have the number of their sign.
        [c] if c.is_ascii_uppercase() || c.is_ascii_digit() => Some(u32::from(*c)),
        [b'F', ..] => key[1..].parse().ok().filter(|n| (1..=24).contains(n)).map(|n: u32| u32::from(VK_F1.0) + n - 1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_keys_have_the_numbers_of_windows() {
        for (key, vk) in [("S", 0x53), ("0", 0x30), ("F1", 0x70), ("F24", 0x87), ("PrintScreen", 0x2C), ("Right", 0x27), ("PageUp", 0x21)] {
            assert_eq!(code(key), Some(vk), "{key}");
        }
        assert!(Keys::NAMED.iter().all(|k| code(k).is_some()));
        assert_eq!((code("F"), code("F25"), code("Hyper")), (Some(0x46), None, None));
    }
}
