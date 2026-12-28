//! What a module knows of the calendar: the data of the topic `<module>/days`, and the answer to its command `look_days`.
//! The bar shows it in the calendar of its home panel, together with that of other modules.

use crate::item::Action;
use serde::{Deserialize, Serialize};

/// The name of the event and, for other days than those, of the command with `from` and `until`.
pub const DAYS: &str = "days";
pub const LOOK_DAYS: &str = "look_days";
pub const MAX_EVENTS: usize = 1500;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Days {
    /// The first day this is about, such as 2026-12-01.
    pub from: String,
    /// The day after the last one.
    pub until: String,
    /// By their start.
    pub events: Vec<Event>,
    /// How to add one. The bar adds `title`, `start` and, if there is one, `end`, written as in [`Event`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<Action>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Unique among those of the module. One that comes back every week has another one each time.
    pub id: String,
    pub title: String,
    /// `2026-12-27T16:00` in the time zone of the computer, or `2026-12-27` for whole days.
    pub start: String,
    /// Not included.
    pub end: String,
    /// The calendar it is in, for people, if there is more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar: Option<String>,
    /// A click on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// Takes it away. Without it that cannot be done from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete: Option<Action>,
}

/// Whether this is a day such as 2026-12-27.
pub fn is_day(s: &str) -> bool {
    let number = |r: std::ops::Range<usize>| s.get(r).filter(|n| n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse::<u32>().ok());
    let (Some(y), Some(m), Some(d)) = (number(0..4), number(5..7), number(8..10)) else { return false };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let long = match m {
        2 => 28 + leap as u32,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' && (1..=long).contains(&d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_days_are_days() {
        for good in ["2026-12-27", "2028-02-29"] {
            assert!(is_day(good), "{good}");
        }
        for bad in ["", "2026-02-29", "2026-13-01", "2026-12-32", "2026-12-00", "2026-1-01", "26-12-27", "2026-12-27T16:00", "2026/12/27", "+026-12-27", "\u{e9}026-12-2"] {
            assert!(!is_day(bad), "{bad}");
        }
    }
}
