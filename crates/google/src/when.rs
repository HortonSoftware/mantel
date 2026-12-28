//! Dates and times. A day is a number of days since 1970, a moment is in milliseconds since then, UTC.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Time::{SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};

pub const MINUTE: u64 = 60_000;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The proleptic Gregorian calendar, with years that begin in March so that the leap day is the last one.
pub fn day_of(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let in_era = y - era * 400;
    let in_year = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + in_era * 365 + in_era / 4 - in_era / 100 + in_year - 719_468
}

/// The other way round: year, month, day.
pub fn date_of(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let in_era = z - era * 146_097;
    let year = (in_era - in_era / 1460 + in_era / 36_524 - in_era / 146_096) / 365;
    let in_year = in_era - (365 * year + year / 4 - year / 100);
    let m = (5 * in_year + 2) / 153;
    let (d, m) = (in_year - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    (year + era * 400 + i64::from(m <= 2), m, d)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// The one that is set in Windows, with its summer time.
    Windows,
    /// Minutes east of Greenwich, for tests.
    Fixed(i64),
}

impl Zone {
    /// What a clock on the wall shows, as if it were in Greenwich.
    fn wall(self, at: u64) -> i64 {
        match self {
            Zone::Fixed(m) => at as i64 + m * MINUTE as i64,
            Zone::Windows => {
                let mut to = SYSTEMTIME::default();
                // SAFETY: both live through the call.
                match unsafe { SystemTimeToTzSpecificLocalTime(None, &fields(at as i64), &mut to) } {
                    Ok(()) => unfields(&to),
                    Err(_) => at as i64,
                }
            }
        }
    }
    fn unwall(self, wall: i64) -> u64 {
        let at = match self {
            Zone::Fixed(m) => wall - m * MINUTE as i64,
            Zone::Windows => {
                let mut to = SYSTEMTIME::default();
                // SAFETY: both live through the call.
                match unsafe { TzSpecificLocalTimeToSystemTime(None, &fields(wall), &mut to) } {
                    Ok(()) => unfields(&to),
                    Err(_) => wall,
                }
            }
        };
        at.max(0) as u64
    }
    pub fn day(self, at: u64) -> i64 {
        self.wall(at).div_euclid(DAY as i64)
    }
    /// The beginning of a day.
    pub fn midnight(self, day: i64) -> u64 {
        self.unwall(day * DAY as i64)
    }
    /// "4:00 PM"
    pub fn clock(self, at: u64) -> String {
        let minutes = self.wall(at).rem_euclid(DAY as i64) / MINUTE as i64;
        let (h, m) = (minutes / 60, minutes % 60);
        format!("{}:{m:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" })
    }
    /// "2026-12-27T16:00", by the clock on the wall.
    pub fn local(self, at: u64) -> String {
        let wall = self.wall(at);
        let minutes = wall.rem_euclid(DAY as i64) / MINUTE as i64;
        format!("{}T{:02}:{:02}", write_day(wall.div_euclid(DAY as i64)), minutes / 60, minutes % 60)
    }
}

fn fields(ms: i64) -> SYSTEMTIME {
    let (day, rest) = (ms.div_euclid(DAY as i64), ms.rem_euclid(DAY as i64));
    let (y, m, d) = date_of(day);
    let part = |unit: u64, of: i64| (rest / unit as i64 % of) as u16;
    SYSTEMTIME {
        wYear: y as u16,
        wMonth: m as u16,
        // Windows works it out by itself.
        wDayOfWeek: 0,
        wDay: d as u16,
        wHour: part(HOUR, 24),
        wMinute: part(MINUTE, 60),
        wSecond: part(1000, 60),
        wMilliseconds: part(1, 1000),
    }
}
fn unfields(t: &SYSTEMTIME) -> i64 {
    let day = day_of(t.wYear.into(), t.wMonth.into(), t.wDay.into());
    day * DAY as i64 + t.wHour as i64 * HOUR as i64 + t.wMinute as i64 * MINUTE as i64 + t.wSecond as i64 * 1000 + t.wMilliseconds as i64
}

/// When something begins or ends. An event of whole days has no time, and so no time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moment {
    At(u64),
    Day(i64),
}

impl Moment {
    pub fn begins(self, zone: Zone) -> u64 {
        match self {
            Moment::At(t) => t,
            Moment::Day(d) => zone.midnight(d),
        }
    }
    /// What a person or a program writes: "2026-12-27", or a time with or without a zone. Without one it is the local time.
    pub fn read(text: &str, zone: Zone) -> Option<Moment> {
        if text.len() == 10 {
            return read_day(text).map(Moment::Day);
        }
        read_time(text).map(Moment::At).or_else(|| read_time(&format!("{text}Z")).map(|t| Moment::At(zone.unwall(t as i64))))
    }
}

pub fn read_day(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let n = |from: usize, to: usize| number(text.get(from..to)?);
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let day = day_of(y, m, d);
    // The 31st of February would otherwise become a day in March.
    (y >= 1970 && date_of(day) == (y, m, d)).then_some(day)
}

pub fn write_day(day: i64) -> String {
    let (y, m, d) = date_of(day);
    format!("{y:04}-{m:02}-{d:02}")
}

fn number(s: &str) -> Option<i64> {
    // `parse` alone would also take a sign.
    s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok())?
}

/// RFC 3339, which needs a zone. Seconds may be missing, because people leave them out.
pub fn read_time(text: &str) -> Option<u64> {
    let day = read_day(text.get(..10)?)?;
    let rest = text.get(10..)?.strip_prefix(['T', 't', ' '])?;
    let at = rest.find(['Z', 'z', '+', '-'])?;
    let (time, zone) = (rest.get(..at)?, rest.get(at..)?);
    let (time, share) = time.split_once('.').unwrap_or((time, ""));
    let parts: Vec<i64> = time.split(':').map(|p| if p.len() == 2 { number(p) } else { None }).collect::<Option<_>>()?;
    let (h, m, s) = match parts[..] {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s),
        _ => return None,
    };
    // A leap second is allowed.
    if h > 23 || m > 59 || s > 60 {
        return None;
    }
    let ms = if share.is_empty() { 0 } else { number(&format!("{:0<3}", share.get(..share.len().min(3))?))? };
    let east = match zone.split_at(1) {
        ("Z" | "z", "") => 0,
        (sign, z) => {
            let (h, m) = z.split_once(':')?;
            let minutes = number(h)? * 60 + number(m)?;
            if sign == "-" {
                -minutes
            } else {
                minutes
            }
        }
    };
    let t = day * DAY as i64 + (h * 60 + m - east) * MINUTE as i64 + s * 1000 + ms;
    u64::try_from(t).ok()
}

pub fn write_time(at: u64) -> String {
    let t = fields(at as i64);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

/// "Wed, 21 Oct 2026 07:28:00 GMT", as in the headers of HTTP.
pub fn read_http_date(text: &str) -> Option<u64> {
    let words: Vec<&str> = text.split_once(", ")?.1.split(' ').collect();
    let [d, m, y, time, "GMT"] = words[..] else { return None };
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let m = months.iter().position(|n| *n == m)? + 1;
    read_time(&format!("{y}-{m:02}-{d:0>2}T{time}Z"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_and_written() {
        let t = 1_798_390_800_000; // 27 December 2026, 17:00 in Greenwich
        assert_eq!(write_time(t), "2026-12-27T17:00:00.000Z");
        for text in ["2026-12-27T17:00:00Z", "2026-12-27T12:00:00-05:00", "2026-12-27T22:30:00.000+05:30", "2026-12-27T17:00Z"] {
            assert_eq!(read_time(text), Some(t), "{text}");
        }
        for text in ["", "2026-12-27", "2026-12-27T17:00:00", "2026-02-30T10:00:00Z", "2026-12-27T25:00:00Z", "2026-12-27T1:00Z", "2026-12-27T+1:00Z", "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"] {
            assert_eq!(read_time(text), None, "{text}");
        }
        assert_eq!(read_http_date("Sun, 27 Dec 2026 17:00:00 GMT"), Some(t));
        for day in [-1, 0, 59, 60, 11_016, 20_814, 47_540] {
            let (y, m, d) = date_of(day);
            assert_eq!(day_of(y, m, d), day);
        }
        assert_eq!(write_day(read_day("2028-02-29").unwrap()), "2028-02-29");
    }

    #[test]
    fn a_day_is_the_one_on_the_wall() {
        let east = Zone::Fixed(-300);
        let t = read_time("2026-12-28T02:00:00Z").unwrap();
        assert_eq!(write_day(east.day(t)), "2026-12-27");
        assert_eq!(east.clock(t), "9:00 PM");
        assert_eq!(east.local(t), "2026-12-27T21:00");
        assert_eq!(east.clock(east.midnight(3)), "12:00 AM");
        assert_eq!(east.clock(east.midnight(3) + 12 * HOUR), "12:00 PM");
        assert_eq!(Moment::read("2026-12-27T21:00", east), Some(Moment::At(t)));
        assert_eq!(Moment::read("2026-12-27", east), Some(Moment::Day(east.day(t))));
        // Whatever zone this computer has, there and back is the same.
        let day = Zone::Windows.day(t);
        assert_eq!(Zone::Windows.day(Zone::Windows.midnight(day)), day);
    }
}
