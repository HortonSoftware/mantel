//! Sleeping until a time of the clock or until somebody has something to say, and hearing from Windows that the network is
//! another one. A timeout would not do: it stands still while the computer sleeps.

use std::sync::Arc;
use windows::core::{Owned, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{CancelMibChangeNotify2, MibParameterNotification, NotifyUnicastIpAddressChange, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW};
use windows::Win32::Networking::WinSock::AF_UNSPEC;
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

type Told = Box<dyn Fn() + Send + Sync>;

/// Calls `told` whenever this computer gets or loses an address: another Wi-Fi, a cable, a private network that came up,
/// waking from sleep.
pub struct Network {
    handle: HANDLE,
    // Windows holds a pointer to it.
    _told: Arc<Told>,
}
// SAFETY: the handle is only used to end it.
unsafe impl Send for Network {}
unsafe impl Sync for Network {}

impl Network {
    pub fn listen(told: impl Fn() + Send + Sync + 'static) -> Option<Network> {
        let told: Arc<Told> = Arc::new(Box::new(told));
        let mut handle = HANDLE::default();
        // SAFETY: what the pointer leads to lives until `drop` has ended the calls.
        let r = unsafe { NotifyUnicastIpAddressChange(AF_UNSPEC, Some(changed), Some(Arc::as_ptr(&told).cast()), false, &mut handle) };
        r.is_ok().then_some(Network { handle, _told: told })
    }
}
impl Drop for Network {
    fn drop(&mut self) {
        // It waits for a call that is under way.
        // SAFETY: the handle is the one that Windows gave.
        let _ = unsafe { CancelMibChangeNotify2(self.handle) };
    }
}

unsafe extern "system" fn changed(context: *const core::ffi::c_void, _: *const MIB_UNICASTIPADDRESS_ROW, kind: MIB_NOTIFICATION_TYPE) {
    // Routers renew the lifetime of an address every few minutes. That is nothing new.
    if kind == MibParameterNotification {
        return;
    }
    // SAFETY: see `listen`.
    let told = unsafe { &*context.cast::<Told>() };
    told();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::when::now;
    use std::time::{Duration, Instant};

    #[test]
    fn an_alarm_rings_at_its_time_or_when_told() {
        let a = Alarm::new().unwrap();
        let start = Instant::now();
        a.sleep(Some(now() + 150));
        assert!(start.elapsed() >= Duration::from_millis(100));
        a.sleep(Some(1));
        // A ring from before is not lost.
        a.ring();
        a.sleep(None);
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(Network::listen(|| ()).is_some());
    }
}
