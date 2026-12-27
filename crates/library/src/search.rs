//! What is typed into the search field: words of the name, kinds, and dates the way people write them.
use crate::model::Entry;
use crate::time::{Day, MONTHS, WEEKDAYS};
use mantel_protocol::files::FileKind;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query(Vec<Term>);

/// One of its meanings has to fit: "march" can be a month and a part of a name.
#[derive(Clone, Debug, PartialEq)]
struct Term {
    words: Vec<String>,
    when: Option<When>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    On(Day),
    /// 0 for Sunday.
    Weekday(usize),
    /// What is missing fits always.
    Date(Option<i64>, u32, Option<u32>),
    Year(i64),
}
impl When {
    fn fits(self, d: Day) -> bool {
        let (y, m, day) = d.parts();
        match self {
            When::On(x) => x == d,
            When::Weekday(w) => d.weekday() == w,
            When::Date(a, b, c) => a.is_none_or(|a| a == y) && b == m && c.is_none_or(|c| c == day),
            When::Year(a) => a == y,
        }
    }
}

/// The place of a name of which at least three letters are there.
fn named(all: &[&str], word: &str) -> Option<usize> {
    let word = word.trim_end_matches('.');
    all.iter().position(|n| word.len() >= 3 && n.to_lowercase().starts_with(word))
}
fn day_number(word: &str) -> Option<u32> {
    let n = ["st", "nd", "rd", "th"].iter().find_map(|e| word.strip_suffix(e)).unwrap_or(word);
    n.parse().ok().filter(|d| n.len() <= 2 && (1..=31).contains(d))
}
fn year(word: &str) -> Option<i64> {
    word.parse().ok().filter(|y| word.len() == 4 && (1970..=2199).contains(y))
}
/// 2026-03-09, 2026-03, 3/9 and 3/9/2026.
fn numbers(word: &str) -> Option<When> {
    let split = |by: char| word.split(by).map(|p| p.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
    let month = |m: u32| (1..=12).contains(&m).then_some(m);
    let day = |d: u32| (1..=31).contains(&d).then_some(d);
    if let Some(p) = split('-').filter(|p| p.len() > 1 && p.len() < 4 && year(&p[0].to_string()).is_some()) {
        let d = match p.get(2) {
            Some(d) => Some(day(*d)?),
            None => None,
        };
        return Some(When::Date(Some(p[0] as i64), month(p[1])?, d));
    }
    let p = split('/').filter(|p| p.len() == 2 || p.len() == 3)?;
    let y = match p.get(2) {
        Some(y) => Some(year(&y.to_string())?),
        None => None,
    };
    Some(When::Date(y, month(p[0])?, Some(day(p[1])?)))
}

impl Query {
    pub fn new(text: &str, today: Day) -> Query {
        let text = text.to_lowercase();
        let words: Vec<&str> = text.split([' ', ',', '\t']).filter(|w| !w.is_empty()).collect();
        let (mut out, mut i) = (vec![], 0);
        while i < words.len() {
            let w = words[i];
            let next = words.get(i + 1).copied().unwrap_or_default();
            let (mut n, mut when) = (1, None);
            if let Some(m) = named(&MONTHS, w) {
                let d = day_number(next);
                n += d.is_some() as usize;
                let y = words.get(i + n).and_then(|w| year(w));
                n += y.is_some() as usize;
                when = Some(When::Date(y, m as u32 + 1, d));
            } else if let (Some(d), Some(m)) = (day_number(w), named(&MONTHS, next)) {
                let y = words.get(i + 2).and_then(|w| year(w));
                n = 2 + y.is_some() as usize;
                when = Some(When::Date(y, m as u32 + 1, Some(d)));
            } else if w == "today" || w == "yesterday" {
                when = Some(When::On(Day(today.0 - (w == "yesterday") as i64)));
            } else if let Some(d) = named(&WEEKDAYS, w) {
                when = Some(When::Weekday(d));
            } else if let Some(y) = year(w) {
                when = Some(When::Year(y));
            } else if let Some(d) = numbers(w) {
                when = Some(d);
            }
            out.push(Term { words: words[i..i + n].iter().map(|w| w.to_string()).collect(), when });
            i += n;
        }
        Query(out)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn fits(&self, e: &Entry) -> bool {
        let kind = |w: &str| match e.file.kind {
            FileKind::Video => w == "video" || w == "videos",
            _ => w == "picture" || w == "pictures",
        };
        self.0.iter().all(|t| t.when.is_some_and(|w| w.fits(e.day)) || t.words.iter().all(|w| e.lower.contains(w) || kind(w)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::file;
    use mantel_protocol::files::File;

    #[test]
    fn names_kinds_and_dates_are_found() {
        let entry = |name: &str, kind, day: Day| Entry { day, ..Entry::new(&"capture".into(), File { name: name.into(), kind, ..file(1, 0) }) };
        let today = Day::of(2026, 3, 11);
        let boat = entry("Boat at the Pier", FileKind::Picture, Day::of(2026, 3, 9));
        let march = entry("March of the penguins", FileKind::Video, Day::of(2025, 12, 31));
        let hits = |q: &str| {
            let q = Query::new(q, today);
            (q.fits(&boat), q.fits(&march))
        };
        for both in ["", "  ", "mar", "march"] {
            assert_eq!(hits(both), (true, true), "{both}");
        }
        for first in ["boat", "PIER boat", "pictures", "monday", "mar 9", "9 march", "march 9th 2026", "Mar 9, 2026", "2026", "2026-03-09", "2026-03", "3/9", "3/9/2026", "boat monday"] {
            assert_eq!(hits(first), (true, false), "{first}");
        }
        for second in ["video", "penguins", "december", "dec 31", "2025", "wed", "2025-12-31"] {
            assert_eq!(hits(second), (false, true), "{second}");
        }
        for none in ["today", "yesterday", "mar 10", "boat 2025", "2026-13-01", "boat video", "3/40"] {
            assert_eq!(hits(none), (false, false), "{none}");
        }
        assert!(Query::new("yesterday", Day::of(2026, 3, 10)).fits(&boat));
    }
}
