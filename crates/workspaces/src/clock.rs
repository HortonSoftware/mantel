//! Times as people say them.
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// Milliseconds since 1970 as year, month, day, hour and minute here.
fn local(ms: u64) -> Option<SYSTEMTIME> {
    let t = (ms + 11_644_473_600_000) * 10_000;
    let (f, mut u, mut l) = (FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all three live through the calls.
    unsafe {
        FileTimeToSystemTime(&f, &mut u).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &u, &mut l).ok()?;
    }
    Some(l)
}
fn hour(h: u16, m: u16) -> String {
    format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" })
}
fn day(a: &SYSTEMTIME) -> (u16, u16, u16) {
    (a.wYear, a.wMonth, a.wDay)
}

/// "Yesterday", and when.
pub fn said(ms: u64, now: u64) -> (&'static str, String) {
    let Some(t) = local(ms) else { return ("Last time", String::new()) };
    let on = |ms: u64| local(ms).is_some_and(|n| day(&n) == day(&t));
    let time = hour(t.wHour, t.wMinute);
    if on(now) {
        ("Earlier today", time)
    } else if on(now.saturating_sub(24 * 3_600_000)) {
        ("Yesterday", time)
    } else {
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        ("Last time", format!("{} {}, {time}", MONTHS[(t.wMonth as usize + 11) % 12], t.wDay))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_the_usual_way() {
        assert_eq!([(0, 5), (12, 0), (16, 0), (23, 59)].map(|(h, m)| hour(h, m)), ["12:05 AM", "12:00 PM", "4:00 PM", "11:59 PM"]);
        let (now, h) = (1_790_000_000_000, 3_600_000);
        assert_eq!([said(now, now).0, said(now - 24 * h, now).0, said(now - 72 * h, now).0], ["Earlier today", "Yesterday", "Last time"]);
    }
}
