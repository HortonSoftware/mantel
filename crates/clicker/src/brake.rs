//! The one thing that ends a run, and the clock that keeps the time. Whoever sleeps on the clock is woken by the brake at once, so it
//! never matters how long the pause between two clicks is.
use crate::engine::World;
use crate::lock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{Owned, Result, PCWSTR};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

/// Why it has stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// A Stop button, a command, or the shortcut once more.
    Asked,
    Key,
    Corner,
    Mouse,
    /// The screen was locked, or somebody else is at the computer.
    Session,
    Slept,
    /// Nobody would see that it runs.
    Bar,
    /// Core or this module ends.
    Ending,
    /// What was asked for is done.
    Done,
    /// The limit that is always there.
    Most,
    /// Windows takes no clicks.
    Refused,
    /// The pointer does not get to a place.
    Place,
}
impl Why {
    /// For the person, if it is something they have not just done or asked for.
    pub fn text(self) -> Option<&'static str> {
        Some(match self {
            Why::Asked | Why::Key | Why::Done | Why::Ending => return None,
            Why::Corner => "Stopped by the corner of the screen.",
            Why::Mouse => "Stopped because the mouse was used.",
            Why::Session => "Stopped because the screen was locked.",
            Why::Slept => "Stopped because the computer slept.",
            Why::Bar => "Stopped because the bar was gone.",
            Why::Most => "Stopped at the limit of 12 hours or 10,000,000 clicks.",
            Why::Refused => "Stopped because Windows took no more clicks.",
            Why::Place => "Stopped because the pointer did not get to a place.",
        })
    }
}

pub struct Brake {
    why: Mutex<Option<Why>>,
    bell: Owned<HANDLE>,
    /// It clicks. Before that, moving the mouse is how one gets to the place.
    live: AtomicBool,
    /// Until then the hand of the person has the pointer.
    theirs: Mutex<Option<Instant>>,
}
// SAFETY: the handle of an event may be used from any thread.
unsafe impl Send for Brake {}
unsafe impl Sync for Brake {}

impl Brake {
    pub fn new() -> Result<Arc<Brake>> {
        // It stays rung: whoever comes later must not sleep either.
        // SAFETY: the handle is new and ours.
        let bell = unsafe { Owned::new(CreateEventW(None, true, false, PCWSTR::null())?) };
        Ok(Arc::new(Brake { why: Mutex::new(None), bell, live: AtomicBool::new(false), theirs: Mutex::new(None) }))
    }
    /// The first one counts.
    pub fn pull(&self, why: Why) {
        lock(&self.why).get_or_insert(why);
        // SAFETY: the handle is open.
        let _ = unsafe { SetEvent(*self.bell) };
    }
    pub fn pulled(&self) -> Option<Why> {
        *lock(&self.why)
    }
    pub fn live(&self) -> bool {
        self.live.load(Ordering::SeqCst)
    }
    pub fn go_live(&self) {
        self.live.store(true, Ordering::SeqCst);
    }
    /// The person moves the pointer. For a moment nobody pulls it away.
    pub fn leave_pointer(&self) {
        const REST: Duration = Duration::from_secs(1);
        *lock(&self.theirs) = Some(Instant::now() + REST);
    }
    pub fn theirs(&self) -> Option<Instant> {
        lock(&self.theirs).filter(|t| *t > Instant::now())
    }
}

/// The real time. It sleeps between clicks also when those are two milliseconds apart: the timer of Windows is good to about half of one.
pub struct Clock {
    brake: Arc<Brake>,
    timer: Owned<HANDLE>,
    begin: Instant,
    slept: u64,
    /// [`slept`], but for tests.
    sleep: fn() -> u64,
    look: Box<dyn Fn() -> Option<Why>>,
}
impl Clock {
    /// `look` is asked before each click.
    pub fn new(brake: Arc<Brake>, look: Box<dyn Fn() -> Option<Why>>) -> Result<Clock> {
        // SAFETY: the handle is new and ours.
        let timer = unsafe { Owned::new(CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)?) };
        Ok(Clock { brake, timer, begin: Instant::now(), slept: slept(), sleep: slept, look })
    }
    fn has_slept(&self) -> bool {
        // The two times differ by a few milliseconds anyway.
        (self.sleep)() > self.slept + 1000
    }
}
/// How long the computer has slept since it was started, in milliseconds: one of the two times stands still meanwhile.
fn slept() -> u64 {
    let mut awake = 0;
    // SAFETY: the number lives through the call.
    unsafe {
        let _ = QueryUnbiasedInterruptTime(&mut awake);
        GetTickCount64().saturating_sub(awake / 10_000)
    }
}
impl World for Clock {
    fn now(&self) -> Duration {
        self.begin.elapsed()
    }
    fn wait(&mut self, until: Duration) -> Option<Why> {
        // The timer stands still while the computer sleeps, so after that a button would be held for all of the time that was left. The
        // watch hears of sleep, but Windows does not promise to tell. So a long wait, and there is one only during a run, looks up.
        const LOOK_UP: Duration = Duration::from_secs(1);
        loop {
            if let Some(w) = self.brake.pulled() {
                return Some(w);
            }
            if self.has_slept() {
                return Some(Why::Slept);
            }
            let left = until.saturating_sub(self.now());
            if left.is_zero() {
                return None;
            }
            // Below zero: from now on, in steps of 100 ns.
            let left = left.min(LOOK_UP);
            let due = -(left.as_nanos().div_ceil(100) as i64);
            // SAFETY: the handles are open, and the time lives through the call.
            unsafe {
                if SetWaitableTimer(*self.timer, &due, 0, None, None, false).is_ok() {
                    WaitForMultipleObjects(&[*self.brake.bell, *self.timer], false, INFINITE);
                } else {
                    WaitForSingleObject(*self.brake.bell, left.as_millis().max(1) as u32);
                }
            }
        }
    }
    fn look(&mut self) -> Option<Why> {
        if self.has_slept() {
            return Some(Why::Slept);
        }
        (self.look)()
    }
    fn theirs(&self) -> Option<Duration> {
        self.brake.theirs().map(|t| t.saturating_duration_since(self.begin))
    }
}

impl Brake {
    /// For whoever only waits, such as the seconds before it starts.
    pub fn wait(&self, time: Duration) -> Option<Why> {
        // SAFETY: the handle is open.
        let rung = unsafe { WaitForSingleObject(*self.bell, time.as_millis() as u32) } == WAIT_OBJECT_0;
        self.pulled().filter(|_| rung)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_ends_a_wait_and_not_only_the_next_click() {
        static ASLEEP: AtomicBool = AtomicBool::new(false);
        let mut c = Clock::new(Brake::new().unwrap(), Box::new(|| None)).unwrap();
        c.slept = 0;
        c.sleep = || if ASLEEP.load(Ordering::SeqCst) { 60_000 } else { 5 };
        assert_eq!(c.wait(c.now() + Duration::from_millis(20)), None);
        // In the middle of a button that is held for a minute.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            ASLEEP.store(true, Ordering::SeqCst);
        });
        let begin = Instant::now();
        assert_eq!(c.wait(c.now() + Duration::from_secs(60)), Some(Why::Slept));
        assert!(begin.elapsed() < Duration::from_secs(20));
    }
}
