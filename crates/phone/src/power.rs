//! Locking the PC and putting it to sleep, when somebody has pressed for that on the phone. No test does either: they have a made-up one.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, LUID};
use windows::Win32::Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
use windows::Win32::System::Power::{GetPwrCapabilities, SetSuspendState, SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SYSTEM_POWER_CAPABILITIES};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub trait Power: Send + Sync {
    /// Whether this PC can sleep at all.
    fn sleeps(&self) -> bool;
    fn lock(&self) -> bool;
    /// Returns when it is awake again.
    fn sleep(&self) -> bool;
    /// While this thread wants it, the PC does not fall asleep by itself. Its screen may, and the person can still send it to sleep.
    fn awake(&self, on: bool);
}

/// For tests, and wherever nothing is to happen.
pub struct Nothing;
impl Power for Nothing {
    fn sleeps(&self) -> bool {
        false
    }
    fn lock(&self) -> bool {
        false
    }
    fn sleep(&self) -> bool {
        false
    }
    fn awake(&self, _: bool) {}
}

pub struct Windows;
impl Power for Windows {
    fn sleeps(&self) -> bool {
        let mut c = SYSTEM_POWER_CAPABILITIES::default();
        // SAFETY: Windows fills in what is ours. `AoAc`: it sleeps like a phone.
        unsafe { GetPwrCapabilities(&mut c) && (c.SystemS1 || c.SystemS2 || c.SystemS3 || c.AoAc) }
    }
    fn lock(&self) -> bool {
        // SAFETY: nothing goes in or out.
        unsafe { LockWorkStation() }.is_ok()
    }
    fn sleep(&self) -> bool {
        // Without the privilege Windows does nothing. Everybody at the PC has it, but it is switched off at first.
        let _ = privilege();
        // SAFETY: plain values. Not hibernating, asking nobody, and what may wake it still may.
        unsafe { SetSuspendState(false, false, false) }
    }
    fn awake(&self, on: bool) {
        // SAFETY: a plain value, for this thread only. With the thread it would end, too.
        unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
    }
}

fn privilege() -> windows::core::Result<()> {
    // SAFETY: the token is opened and closed here, and all that is passed lives through the calls.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
        let token = windows::core::Owned::new(token);
        let mut id = LUID::default();
        LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut id)?;
        let on = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }] };
        AdjustTokenPrivileges(*token, false, Some(&on), 0, None, None)
    }
}
