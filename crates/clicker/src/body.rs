//! All that touches the computer: the output, the look at the screen before a click, the watch, and the helper that lets go of the button
//! if this program dies. Tests have a made-up one, and with `MANTEL_TEST` so has the program.
use crate::brake::{Brake, Clock, Why};
use crate::engine::{Hand, World};
use crate::plan::{At, Button, Plan, BUTTONS};
use crate::watch::{StopKey, Watch};
use mantel_capture::freeze::monitors;
use mantel_capture::geom::Area;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, POINT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SetCursorPos, SM_SWAPBUTTON};

/// The word for the program that makes it the helper.
pub const MIND: &str = "--mind";
/// So near to a corner counts as in it, in pixels. Whoever throws the pointer there gets to the very last one.
const CORNER: i32 = 8;

/// Something that ends when it is dropped.
pub type Kept = Box<dyn Send>;

/// Lets go of the button if this program ends without having said that all is well.
pub trait Minder: Send {
    fn all_is_well(self: Box<Self>);
}

pub trait Body: Send + Sync {
    /// Whether it can be begun, and if not, why, for the person.
    fn ready(&self, plan: &Plan) -> Result<(), String>;
    /// Pulls the brake for the key, the corner, the mouse and the session.
    fn watch(&self, brake: &Arc<Brake>, key: StopKey, mouse: bool) -> Result<Kept, String>;
    fn minder(&self, button: Button) -> Result<Box<dyn Minder>, String>;
    /// Ctrl or the like is still down from the shortcut, and would change what a click means.
    fn keys_down(&self) -> bool;
    fn hand(&self) -> Box<dyn Hand>;
    fn world(&self, brake: Arc<Brake>) -> Result<Box<dyn World>, String>;
}

/// Whether a point is in a corner of this screen.
pub fn in_corner(a: Area, x: i32, y: i32) -> bool {
    let end = |v: i32, from: i32, to: i32| v < from + CORNER || v >= to - CORNER;
    a.contains(x, y) && end(x, a.x, a.right()) && end(y, a.y, a.bottom())
}
/// Whether each place can be got to, and does not stop the run by itself.
pub fn fit_for(places: &[(i32, i32)], screens: &[Area]) -> Result<(), String> {
    if places.is_empty() {
        return Err("Choose a place first.".into());
    }
    for (i, (x, y)) in places.iter().enumerate() {
        match screens.iter().find(|s| s.contains(*x, *y)) {
            None => return Err(format!("Place {} is on no screen any more.", i + 1)),
            Some(s) if in_corner(*s, *x, *y) => return Err(format!("Place {} is in a corner of the screen, which stops it.", i + 1)),
            _ => {}
        }
    }
    Ok(())
}

pub struct Real;

/// Where the pointer is, unless Windows shows something that is not ours to click on.
fn pointer() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: the point lives through the call.
    unsafe { GetCursorPos(&mut p) }.ok().map(|()| (p.x, p.y))
}
/// Whether the pointer is in a corner of its screen. The screens are asked for anew, because one may have come or gone.
pub fn cornered() -> bool {
    let Some((x, y)) = pointer() else { return false };
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: the structure says how large it is and lives through the call.
    let known = unsafe { GetMonitorInfoW(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool();
    let r = m.rcMonitor;
    known && in_corner(Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }, x, y)
}
/// Whether the desktop of the person is what is on the screens, and not the lock screen or a question of Windows.
fn at_home() -> bool {
    // SAFETY: the handle is closed again, and the buffer is as long as it says.
    unsafe {
        let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return false };
        let mut name = [0u16; 64];
        let read = GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(name.as_mut_ptr().cast()), size_of_val(&name) as u32, None);
        let _ = CloseDesktop(d);
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        read.is_ok() && String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("default")
    }
}
fn look() -> Option<Why> {
    if pointer().is_none() {
        return Some(Why::Session);
    }
    cornered().then_some(Why::Corner)
}

impl Body for Real {
    fn ready(&self, plan: &Plan) -> Result<(), String> {
        if !at_home() {
            return Err("The screen is locked.".into());
        }
        if plan.at == At::Places {
            fit_for(&plan.places, &monitors().iter().map(|m| m.screen.area).collect::<Vec<_>>())?;
        }
        Ok(())
    }
    fn watch(&self, brake: &Arc<Brake>, key: StopKey, mouse: bool) -> Result<Kept, String> {
        Watch::new(brake.clone(), key, mouse, true).map(|w| Box::new(w) as Kept).map_err(|e| format!("The key that stops it does not work: {}", e.message()))
    }
    fn minder(&self, button: Button) -> Result<Box<dyn Minder>, String> {
        Helper::start(button).map(|h| Box::new(h) as Box<dyn Minder>).map_err(|e| format!("The helper could not be started: {e}"))
    }
    fn keys_down(&self) -> bool {
        // SAFETY: only asks.
        [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
    }
    fn hand(&self) -> Box<dyn Hand> {
        Box::new(Mouse)
    }
    fn world(&self, brake: Arc<Brake>) -> Result<Box<dyn World>, String> {
        Clock::new(brake, Box::new(look)).map(|c| Box::new(c) as Box<dyn World>).map_err(|e| e.message())
    }
}

/// The mouse of Windows. The only place that clicks.
struct Mouse;

/// Windows counts buttons as they lie on the mouse, so for whoever has swapped them the left one is the other.
fn on_mouse(b: Button, swapped: bool) -> Button {
    match b {
        Button::Left if swapped => Button::Right,
        Button::Right if swapped => Button::Left,
        b => b,
    }
}
fn here(b: Button) -> Button {
    // SAFETY: only asks.
    on_mouse(b, unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0)
}
fn send(flags: MOUSE_EVENT_FLAGS) -> bool {
    let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } } };
    // SAFETY: one whole structure of the size that is given.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) == 1 }
}
fn is_down(b: Button) -> bool {
    let key = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON][here(b) as usize];
    // SAFETY: only asks.
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}
/// Over a program with more rights Windows drops what is sent and says that it was taken. So it counts only once the button is seen to be
/// up. If it is not, the run ends, and the helper goes on trying.
fn let_go(send: impl FnOnce() -> bool, down: impl Fn() -> bool, rest: impl Fn()) -> bool {
    const TRIES: usize = 5;
    send()
        && (0..TRIES).any(|i| {
            if i > 0 {
                rest();
            }
            !down()
        })
}
impl Hand for Mouse {
    fn go(&mut self, x: i32, y: i32) -> bool {
        // A program may hold the pointer in its window. Then it is not where it should be.
        // SAFETY: no pointers.
        unsafe { SetCursorPos(x, y) }.is_ok() && pointer().is_some_and(|p| (p.0 - x).abs() <= 1 && (p.1 - y).abs() <= 1)
    }
    fn press(&mut self, b: Button) -> bool {
        send(match here(b) {
            Button::Left => MOUSEEVENTF_LEFTDOWN,
            Button::Right => MOUSEEVENTF_RIGHTDOWN,
            Button::Middle => MOUSEEVENTF_MIDDLEDOWN,
        })
    }
    fn release(&mut self, b: Button) -> bool {
        let up = match here(b) {
            Button::Left => MOUSEEVENTF_LEFTUP,
            Button::Right => MOUSEEVENTF_RIGHTUP,
            Button::Middle => MOUSEEVENTF_MIDDLEUP,
        };
        let_go(|| send(up), || is_down(b), || std::thread::sleep(Duration::from_millis(1)))
    }
}

/// This program once more, outside of the job of Core, or it would die together with us. It sleeps until its input ends.
struct Helper(Child);
impl Helper {
    fn start(b: Button) -> std::io::Result<Helper> {
        let mut c = Command::new(std::env::current_exe()?);
        c.args([MIND, BUTTONS[b as usize].1]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        c.creation_flags(CREATE_BREAKAWAY_FROM_JOB.0 | CREATE_NO_WINDOW.0).spawn().map(Helper)
    }
}
impl Minder for Helper {
    fn all_is_well(mut self: Box<Self>) {
        if let Some(mut i) = self.0.stdin.take() {
            let _ = i.write_all(WELL);
        }
        let _ = self.0.wait();
    }
}
const WELL: &[u8] = b".";

/// How things are for the helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desk {
    /// The lock screen is up, and nothing can be let go now.
    Away,
    Down,
    Up,
}
/// The helper: waits for the end of the program that started it. Unless that said that all is well, it lets go of the button. `rest` is
/// called before each new try.
pub fn mind(mut input: impl Read, b: Button, hand: &mut dyn Hand, desk: &dyn Fn() -> Desk, rest: &mut dyn FnMut()) {
    let mut said = Vec::new();
    let _ = input.read_to_end(&mut said);
    if said == WELL {
        return;
    }
    loop {
        match desk() {
            Desk::Up => return,
            Desk::Down if hand.release(b) => return,
            _ => rest(),
        }
    }
}
/// The helper as a program. `word` is a button of the manifest.
pub fn mind_really(word: &str) {
    let Some(b) = BUTTONS.iter().find(|b| b.1 == word).map(|b| b.0) else { return };
    let dry = dry();
    let desk = || match () {
        _ if dry => Desk::Down,
        _ if !at_home() => Desk::Away,
        _ if is_down(b) => Desk::Down,
        _ => Desk::Up,
    };
    let mut hand: Box<dyn Hand> = if dry { Box::new(Nothing) } else { Box::new(Mouse) };
    mind(std::io::stdin(), b, &mut *hand, &desk, &mut || std::thread::sleep(Duration::from_secs(1)));
}

/// Whether the program is to leave the computer alone.
pub fn dry() -> bool {
    std::env::var_os("MANTEL_TEST").is_some()
}
/// Runs, and does nothing to the computer. For automatic checks of the whole program.
pub struct Dry;
struct Nothing;
impl Hand for Nothing {
    fn go(&mut self, _: i32, _: i32) -> bool {
        true
    }
    fn press(&mut self, _: Button) -> bool {
        true
    }
    fn release(&mut self, b: Button) -> bool {
        // The helper has nobody else to tell.
        println!("let go of {}", BUTTONS[b as usize].1);
        true
    }
}
struct Nobody;
impl Minder for Nobody {
    fn all_is_well(self: Box<Self>) {}
}
impl Body for Dry {
    fn ready(&self, plan: &Plan) -> Result<(), String> {
        if plan.at == At::Places && plan.places.is_empty() {
            return fit_for(&[], &[]);
        }
        Ok(())
    }
    fn watch(&self, _: &Arc<Brake>, _: StopKey, _: bool) -> Result<Kept, String> {
        Ok(Box::new(()))
    }
    fn minder(&self, _: Button) -> Result<Box<dyn Minder>, String> {
        Ok(Box::new(Nobody))
    }
    fn keys_down(&self) -> bool {
        false
    }
    fn hand(&self) -> Box<dyn Hand> {
        Box::new(Nothing)
    }
    fn world(&self, brake: Arc<Brake>) -> Result<Box<dyn World>, String> {
        Clock::new(brake, Box::new(|| None)).map(|c| Box::new(c) as Box<dyn World>).map_err(|e| e.message())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::made_up::{Computer, Did};
    use mantel_capture::geom::area;
    use std::cell::Cell;

    #[test]
    fn only_the_corners_of_a_screen_stop_it() {
        let a = area(-1920, 0, 1920, 1080);
        for p in [(-1920, 0), (-1, 0), (-1, 1079), (-1920, 1079), (-1914, 5)] {
            assert!(in_corner(a, p.0, p.1), "{p:?}");
        }
        for p in [(-1000, 0), (-1920, 500), (-1900, 20), (0, 0), (-1, 500)] {
            assert!(!in_corner(a, p.0, p.1), "{p:?}");
        }
    }
    #[test]
    fn places_have_to_be_on_a_screen_and_not_in_a_corner() {
        let screens = [area(0, 0, 1920, 1080), area(1920, 0, 1280, 720)];
        assert_eq!(fit_for(&[(5, 500), (2000, 700)], &screens), Ok(()));
        assert!(fit_for(&[], &screens).is_err());
        assert_eq!(fit_for(&[(50, 50), (2000, 900)], &screens), Err("Place 2 is on no screen any more.".into()));
        assert!(fit_for(&[(1919, 0)], &screens).unwrap_err().contains("corner"));
    }
    #[test]
    fn swapped_buttons_are_swapped_back() {
        assert_eq!([Button::Left, Button::Right, Button::Middle].map(|b| on_mouse(b, true)), [Button::Right, Button::Left, Button::Middle]);
        assert_eq!(on_mouse(Button::Left, false), Button::Left);
    }
    #[test]
    fn a_button_counts_as_let_go_only_once_it_is_up() {
        // How often it is still seen to be down.
        let up_after = |taken: bool, n: u32| {
            let (left, rests) = (Cell::new(n), Cell::new(0));
            let down = || left.replace(left.get().saturating_sub(1)) > 0;
            (let_go(|| taken, down, || rests.set(rests.get() + 1)), rests.get())
        };
        assert_eq!(up_after(true, 0), (true, 0), "no pause in the usual case");
        assert_eq!(up_after(true, 2), (true, 2), "a little late");
        assert_eq!(up_after(true, 1000), (false, 4), "Windows took it and did nothing");
        assert_eq!(up_after(false, 0), (false, 0));
    }
    #[test]
    fn the_helper_lets_go_only_if_nobody_said_that_all_is_well() {
        let helped = |said: &[u8], desks: &[Desk]| {
            let (mut c, at, rests) = (Computer::default(), Cell::new(0), Cell::new(0));
            let desk = || desks[at.replace(at.get() + 1).min(desks.len() - 1)];
            mind(said, Button::Left, &mut c, &desk, &mut || rests.set(rests.get() + 1));
            let did: Vec<_> = c.0.borrow().did.iter().map(|d| d.1).collect();
            (did, rests.get())
        };
        assert_eq!(helped(b".", &[Desk::Down]), (vec![], 0));
        assert_eq!(helped(b"", &[Desk::Down]), (vec![Did::Up(Button::Left)], 0));
        // The person may hold it down again by themselves, so a button that is up is left alone.
        assert_eq!(helped(b"", &[Desk::Up]), (vec![], 0));
        assert_eq!(helped(b"", &[Desk::Away, Desk::Away, Desk::Down]), (vec![Did::Up(Button::Left)], 2));
    }
}
