//! Days and times as people here say them.
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Days since 1970, in the calendar of this place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i64);

impl Day {
    /// The usual way with years that begin in March, so that the odd day comes last.
    pub fn of(year: i64, month: u32, day: u32) -> Day {
        let y = if month <= 2 { year - 1 } else { year };
        let (era, m) = (y.div_euclid(400), (month as i64 + 9) % 12);
        let of_year = (153 * m + 2) / 5 + day as i64 - 1;
        let y = y.rem_euclid(400);
        Day(era * 146_097 + y * 365 + y / 4 - y / 100 + of_year - 719_468)
    }
    /// Year, month from 1, day.
    pub fn parts(self) -> (i64, u32, u32) {
        let z = self.0 + 719_468;
        let (era, d) = (z.div_euclid(146_097), z.rem_euclid(146_097));
        let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
        let of_year = d - (365 * y + y / 4 - y / 100);
        let m = (5 * of_year + 2) / 153;
        let month = if m < 10 { m + 3 } else { m - 9 };
        (y + era * 400 + (month <= 2) as i64, month as u32, (of_year - (153 * m + 2) / 5 + 1) as u32)
    }
    /// From 0 for Sunday.
    pub fn weekday(self) -> usize {
        (self.0 + 4).rem_euclid(7) as usize
    }
    /// Above the files of a day.
    pub fn said(self, today: Day) -> String {
        let (y, m, d) = self.parts();
        let month = MONTHS[m as usize - 1];
        match today.0 - self.0 {
            0 => "Today".into(),
            1 => "Yesterday".into(),
            _ if y == today.parts().0 => format!("{}, {month} {d}", WEEKDAYS[self.weekday()]),
            _ => format!("{month} {d}, {y}"),
        }
    }
}

/// The day and the minute of it, from milliseconds since 1970.
pub fn local(ms: u64) -> (Day, u32) {
    let ticks = (ms + 11_644_473_600_000).saturating_mul(10_000);
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: plain numbers in and out.
    let ok = unsafe { FileTimeToSystemTime(&file, &mut utc).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &utc, &mut here)) };
    if ok.is_err() {
        return Default::default();
    }
    (Day::of(here.wYear as i64, here.wMonth as u32, here.wDay as u32), here.wHour as u32 * 60 + here.wMinute as u32)
}
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
/// "4:00 PM"
pub fn clock(minute: u32) -> String {
    let h = minute / 60;
    format!("{}:{:02} {}", (h + 11) % 12 + 1, minute % 60, if h < 12 { "AM" } else { "PM" })
}
/// "1:23", or "1:02:03" for a long one.
pub fn length(seconds: f64) -> String {
    let s = if seconds.is_finite() { seconds.max(0.0).round() as u64 } else { 0 };
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn days_are_counted_and_said() {
        assert_eq!(Day::of(1970, 1, 1), Day(0));
        for n in (-1000..60_000).step_by(17) {
            let (y, m, d) = Day(n).parts();
            assert_eq!(Day::of(y, m, d), Day(n));
        }
        let today = Day::of(2026, 3, 1);
        assert_eq!(Day(today.0 - 1).parts(), (2026, 2, 28));
        assert_eq!(WEEKDAYS[today.weekday()], "Sunday");
        let said = |y, m, d| Day::of(y, m, d).said(today);
        assert_eq!([said(2026, 3, 1), said(2026, 2, 28), said(2026, 2, 9), said(2025, 12, 31)], ["Today", "Yesterday", "Monday, February 9", "December 31, 2025"]);
    }
    #[test]
    fn times_are_said_in_twelve_hours() {
        assert_eq!([clock(0), clock(5), clock(720), clock(960), clock(1439)], ["12:00 AM", "12:05 AM", "12:00 PM", "4:00 PM", "11:59 PM"]);
        assert_eq!([length(3.4), length(83.5), length(3723.0), length(f64::NAN)], ["0:03", "1:24", "1:02:03", "0:00"]);
    }
}
