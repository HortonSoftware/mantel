//! Sleeping until a time of the clock or until somebody has something to say, and hearing from Windows whether there is a way
//! into the internet. A timeout would not do: it stands still while the computer sleeps, and a reminder would come late.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;
use windows::core::{Owned, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{CancelMibChangeNotify2, NotifyNetworkConnectivityHintChange};
use windows::Win32::Networking::WinSock::*;
use windows::Win32::System::Threading::{CreateEventW, CreateWaitableTimerW, SetEvent, SetWaitableTimer, WaitForMultipleObjects, INFINITE};

pub struct Alarm {
    bell: Owned<HANDLE>,
    timer: Owned<HANDLE>,
}
// SAFETY: handles of events and timers may be used from any thread.
unsafe impl Send for Alarm {}
unsafe impl Sync for Alarm {}

impl Alarm {
    pub fn new() -> windows::core::Result<Alarm> {
        // SAFETY: both handles are new and ours.
        unsafe { Ok(Alarm { bell: Owned::new(CreateEventW(None, false, false, PCWSTR::null())?), timer: Owned::new(CreateWaitableTimerW(None, false, PCWSTR::null())?) }) }
    }
    /// Ends the sleep, or the next one if nobody sleeps now.
    pub fn ring(&self) {
        // SAFETY: the handle is open.
        let _ = unsafe { SetEvent(*self.bell) };
    }
    /// `at` in milliseconds since 1970. None: until it rings.
    pub fn sleep(&self, at: Option<u64>) {
        // In steps of 100 ns since 1601. A positive number is a time of the clock, and one that has passed comes at once.
        let due = at.map(|t| (t as i64 + 11_644_473_600_000) * 10_000);
        // SAFETY: the handles are open, and the time lives through the call.
        unsafe {
            let set = due.is_some_and(|d| SetWaitableTimer(*self.timer, &d, 0, None, None, false).is_ok());
            // Without a timer a minute is better than for ever.
            let most = if due.is_some() && !set { 60_000 } else { INFINITE };
            let both = [*self.bell, *self.timer];
            WaitForMultipleObjects(if set { &both } else { &both[..1] }, false, most);
        }
    }
}

type Told = Box<dyn Fn(bool) + Send + Sync>;
struct Heard {
    told: Told,
    last: AtomicI32,
}

/// Calls `told` with whether there may be a way into the internet: once soon, and whenever that is different.
pub struct Line {
    handle: HANDLE,
    // Windows holds a pointer to it.
    _heard: Arc<Heard>,
}
// SAFETY: the handle is only used to end it.
unsafe impl Send for Line {}
unsafe impl Sync for Line {}

impl Line {
    pub fn listen(told: impl Fn(bool) + Send + Sync + 'static) -> Option<Line> {
        let heard = Arc::new(Heard { told: Box::new(told), last: AtomicI32::new(-1) });
        let mut handle = HANDLE::default();
        // SAFETY: what the pointer leads to lives until `drop` has ended the calls.
        let r = unsafe { NotifyNetworkConnectivityHintChange(Some(hint), Some(Arc::as_ptr(&heard).cast()), true, &mut handle) };
        r.is_ok().then_some(Line { handle, _heard: heard })
    }
}
impl Drop for Line {
    fn drop(&mut self) {
        // It waits for a call that is under way.
        // SAFETY: the handle is the one that Windows gave.
        let _ = unsafe { CancelMibChangeNotify2(self.handle) };
    }
}

unsafe extern "system" fn hint(context: *const core::ffi::c_void, hint: NL_NETWORK_CONNECTIVITY_HINT) {
    // SAFETY: see `listen`.
    let heard = unsafe { &*context.cast::<Heard>() };
    // Only these two are sure. A hotel that wants a password first counts as a way: the try fails and costs little.
    let up = ![NetworkConnectivityLevelHintNone, NetworkConnectivityLevelHintLocalAccess].contains(&hint.ConnectivityLevel);
    if heard.last.swap(up as i32, Ordering::SeqCst) != up as i32 {
        (heard.told)(up);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::when::now;
    use std::time::{Duration, Instant};

    #[test]
    fn an_alarm_rings_at_its_time_or_when_told() {
        let a = Arc::new(Alarm::new().unwrap());
        let start = Instant::now();
        a.sleep(Some(now() + 150));
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(100) && took < Duration::from_secs(5), "{took:?}");
        a.sleep(Some(1));
        // A ring from before is not lost.
        a.ring();
        a.sleep(None);
        let b = a.clone();
        let other = std::thread::spawn(move || b.sleep(Some(now() + 60_000)));
        a.ring();
        other.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
