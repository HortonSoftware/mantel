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
}
// SAFETY: the handle of an event may be used from any thread.
unsafe impl Send for Brake {}
unsafe impl Sync for Brake {}

impl Brake {
    pub fn new() -> Result<Arc<Brake>> {
        // It stays rung: whoever comes later must not sleep either.
        // SAFETY: the handle is new and ours.
        let bell = unsafe { Owned::new(CreateEventW(None, true, false, PCWSTR::null())?) };
        Ok(Arc::new(Brake { why: Mutex::new(None), bell, live: AtomicBool::new(false) }))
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
}

/// The real time. It sleeps between clicks also when those are two milliseconds apart: the timer of Windows is good to about half of one.
pub struct Clock {
    brake: Arc<Brake>,
    timer: Owned<HANDLE>,
    begin: Instant,
    slept: u64,
    look: Box<dyn Fn() -> Option<Why>>,
}
impl Clock {
    /// `look` is asked before each click.
    pub fn new(brake: Arc<Brake>, look: Box<dyn Fn() -> Option<Why>>) -> Result<Clock> {
        // SAFETY: the handle is new and ours.
        let timer = unsafe { Owned::new(CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)?) };
        Ok(Clock { brake, timer, begin: Instant::now(), slept: slept(), look })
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
        loop {
            if let Some(w) = self.brake.pulled() {
                return Some(w);
            }
            let left = until.saturating_sub(self.now());
            if left.is_zero() {
                return None;
            }
            // Below zero: from now on, in steps of 100 ns.
            let due = -(left.as_nanos().div_ceil(100) as i64);
            // SAFETY: the handles are open, and the time lives through the call.
            unsafe {
                if SetWaitableTimer(*self.timer, &due, 0, None, None, false).is_ok() {
                    WaitForMultipleObjects(&[*self.brake.bell, *self.timer], false, INFINITE);
                } else {
                    WaitForSingleObject(*self.brake.bell, left.as_millis().clamp(1, 60_000) as u32);
                }
            }
        }
    }
    fn look(&mut self) -> Option<Why> {
        // The two times differ by a few milliseconds anyway.
        if slept() > self.slept + 1000 {
            return Some(Why::Slept);
        }
        (self.look)()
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
