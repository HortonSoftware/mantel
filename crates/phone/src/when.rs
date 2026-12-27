//! Times as people here say them.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

pub const SECOND: u64 = 1000;
pub const MINUTE: u64 = 60 * SECOND;
pub const HOUR: u64 = 60 * MINUTE;

/// Milliseconds since 1970.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn local(ms: u64) -> SYSTEMTIME {
    let ticks = (ms + 11_644_473_600_000).saturating_mul(10_000);
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: plain numbers in and out. If it fails, the zeros say so.
    let _ = unsafe { FileTimeToSystemTime(&file, &mut utc).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &utc, &mut here)) };
    here
}
fn twelve(hour: u16, minute: u16) -> String {
    format!("{}:{minute:02} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
}
/// "4:00 PM"
pub fn clock(ms: u64) -> String {
    let t = local(ms);
    twelve(t.wHour, t.wMinute)
}
/// "Dec 26, 4:00 PM"
pub fn day_and_clock(ms: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let t = local(ms);
    format!("{} {}, {}", MONTHS[(t.wMonth.max(1) as usize - 1) % 12], t.wDay, twelve(t.wHour, t.wMinute))
}
/// "0.08 s", "4 s", "12 min" or "7 h 5 min"
pub fn length(ms: u64) -> String {
    match ms {
        0..10_000 => format!("{:.2} s", ms as f64 / 1000.0),
        10_000..60_000 => format!("{} s", ms / SECOND),
        60_000..3_600_000 => format!("{} min", ms / MINUTE),
        _ => format!("{} h {} min", ms / HOUR, ms % HOUR / MINUTE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_in_twelve_hours() {
        assert_eq!([twelve(0, 5), twelve(12, 0), twelve(16, 0), twelve(23, 59)], ["12:05 AM", "12:00 PM", "4:00 PM", "11:59 PM"]);
        assert_eq!([length(84), length(12_400), length(150_000), length(25_500_000)], ["0.08 s", "12 s", "2 min", "7 h 5 min"]);
    }
}
