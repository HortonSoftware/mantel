//! What modules know of the calendar. It comes from other programs, so it is read piece by piece: what is wrong or too much is
//! left out, and the rest is shown.
use crate::date::{minutes, Date, DAY};
use crate::ext::{line, shallow};
use mantel_protocol::days::{is_day, MAX_EVENTS};
use mantel_protocol::item::Action;
use serde::Deserialize;
use serde_json::Value;

/// Nobody has to know more than that at once.
const MAX_DAYS: i64 = 800;
/// Months that were looked at and are kept, for each module.
const LOOKS: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub title: String,
    /// Local seconds. Whole days begin and end at midnight.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub calendar: Option<String>,
    pub action: Option<Action>,
    pub delete: Option<Action>,
}
impl Event {
    /// Whether some of it is between these times. One without any length is there all the same.
    pub fn within(&self, from: i64, until: i64) -> bool {
        self.start < until && self.end.max(self.start + 1) > from
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub from: Date,
    /// Not included.
    pub until: Date,
    pub events: Vec<Event>,
    pub add: Option<Action>,
}
impl Known {
    fn covers(&self, from: Date, until: Date) -> bool {
        self.from <= from && until <= self.until
    }
}

/// The data of `<module>/days`, or the answer to `look_days`. One event that cannot be read is left out alone.
pub fn read(data: &Value) -> Option<Known> {
    let day = |k: &str| data.get(k)?.as_str().filter(|d| is_day(d)).and_then(Date::parse);
    let (from, until) = (day("from")?, day("until")?);
    if !(0..=MAX_DAYS).contains(&(until.days() - from.days())) {
        return None;
    }
    let all = data.get("events").and_then(Value::as_array).into_iter().flatten();
    let mut events: Vec<_> = all.filter_map(event).filter(|e| e.within(from.at(0), until.at(0))).take(MAX_EVENTS).collect();
    events.sort_by_key(|e| e.start);
    let add = data.get("add").and_then(shallow).and_then(|a| Action::deserialize(a).ok());
    Some(Known { from, until, events, add: add.filter(works) })
}
fn works(a: &Action) -> bool {
    !a.command.is_empty() && (a.input.is_null() || a.input.is_object())
}
fn event(v: &Value) -> Option<Event> {
    let mut e = mantel_protocol::days::Event::deserialize(shallow(v)?).ok()?;
    e.calendar.take_if(|c| !line(c));
    let ((start, all_day), (end, whole)) = (time(&e.start)?, time(&e.end)?);
    let good = line(&mut e.title) && all_day == whole && start <= end;
    good.then(|| Event { title: e.title, start, end: if all_day { end.max(start + DAY) } else { end }, all_day, calendar: e.calendar, action: e.action.filter(works), delete: e.delete.filter(works) })
}

/// `2026-12-27T16:00` or `2026-12-27`, and whether it was a whole day.
fn time(s: &str) -> Option<(i64, bool)> {
    let day = |d: &str| Date::parse(d).filter(|_| is_day(d));
    let Some((d, t)) = s.split_once('T') else { return Some((day(s)?.at(0), true)) };
    let (h, m) = t.split_once(':')?;
    let two = |n: &str| (n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse::<i64>().ok())?;
    let (h, m) = (two(h)?, two(m)?);
    (h < 24 && m < 60).then(|| Some((day(d)?.at(h * 60 + m), false)))?
}
/// The same the other way round, for what the bar adds.
pub fn write(secs: i64) -> String {
    let m = minutes(secs);
    format!("{}T{:02}:{:02}", Date::of(secs).key(), m / 60, m % 60)
}

/// What one module has told, and what it still has to be asked.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    known: Option<Known>,
    /// Other days that somebody has looked at, the last ones at the end.
    looks: Vec<Look>,
    /// Asked for, and not answered yet.
    waiting: Vec<(Date, Date)>,
    /// The days on show, and whether asking for them has led to nothing. Then nobody asks before others are on show.
    shown: Option<(Date, Date)>,
    failed: bool,
}
#[derive(Clone, Debug)]
struct Look {
    asked: (Date, Date),
    known: Known,
    /// Still shown, but asked for once more.
    old: bool,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.known.is_none()
    }
    pub fn add(&self) -> Option<&Action> {
        self.known.as_ref()?.add.as_ref()
    }
    /// The topic. False if nothing is different.
    pub fn hear(&mut self, new: Option<Known>) -> bool {
        if self.known == new {
            return false;
        }
        let about = |k: &Option<Known>| k.as_ref().map(|k| (k.from, k.until, k.add.is_some()));
        if about(&self.known) != about(&new) {
            // Somebody has signed in, perhaps. Then it is worth another try.
            self.failed = false;
        }
        if new.is_none() {
            *self = Plan::default();
        }
        self.known = new;
        true
    }
    /// These days are on show. Whether the module has to be asked for them, which is said once.
    pub fn show(&mut self, from: Date, until: Date) -> bool {
        let days = (from, until);
        if self.shown != Some(days) {
            (self.shown, self.failed) = (Some(days), false);
        }
        let Some(k) = &self.known else { return false };
        let here = |l: &Look| !l.old && l.asked == days;
        if k.covers(from, until) || self.failed || self.waiting.contains(&days) || self.looks.iter().any(here) {
            return false;
        }
        self.waiting.push(days);
        true
    }
    /// The answer. False if it changes nothing.
    pub fn looked(&mut self, from: Date, until: Date, answer: Option<Known>) -> bool {
        let asked = (from, until);
        self.waiting.retain(|d| *d != asked);
        let Some(known) = answer.filter(|_| !self.is_empty()) else {
            self.failed |= self.shown == Some(asked);
            return false;
        };
        let before = self.looks.iter().position(|l| l.asked == asked).map(|i| self.looks.remove(i));
        let same = before.is_some_and(|l| l.known == known);
        self.looks.push(Look { asked, known, old: false });
        self.looks.drain(..self.looks.len().saturating_sub(LOOKS));
        !same
    }
    /// Something may be different by now.
    pub fn age(&mut self) {
        self.looks.iter_mut().for_each(|l| l.old = true);
    }
    /// The events of a day, all from one source: from two of them one event could come twice, or one that has gone could stay.
    pub fn on(&self, day: Date) -> impl Iterator<Item = &Event> {
        let next = day.add(1);
        let looks = self.looks.iter().rev().map(|l| &l.known);
        let from = self.known.iter().chain(looks).find(|k| k.covers(day, next));
        from.into_iter().flat_map(|k| &k.events).filter(move |e| e.within(day.at(0), next.at(0)))
    }
}

/// Whether two programs mean the same event. The title may have been cut, or have other spaces in it.
pub fn same(a: (&str, i64, i64), b: (&str, i64, i64)) -> bool {
    let title = |a: &str, b: &str| {
        let (mut a, mut b) = (a.split_whitespace(), b.split_whitespace());
        loop {
            match (a.next(), b.next()) {
                (None, None) => return true,
                (Some(a), Some(b)) if a == b => {}
                (Some(x), Some(y)) => return x.strip_suffix('…').is_some_and(|x| y.starts_with(x)) || y.strip_suffix('…').is_some_and(|y| x.starts_with(y)),
                _ => return false,
            }
        }
    };
    (a.1, a.2) == (b.1, b.2) && title(a.0, b.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::json;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }
    fn event(title: &str, start: &str, end: &str) -> Value {
        json!({ "id": title, "title": title, "start": start, "end": end })
    }
    fn known(from: &str, until: &str, events: &[Value]) -> Known {
        read(&json!({ "from": from, "until": until, "events": events })).unwrap()
    }
    fn on(p: &Plan, day: &str) -> Vec<String> {
        p.on(d(day)).map(|e| e.title.clone()).collect()
    }

    #[test]
    fn days_are_read_and_rubbish_goes_alone() {
        let mut full = event("Harbour tour", "2026-12-27T16:00", "2026-12-27T17:30");
        full["calendar"] = json!("Trips");
        full["action"] = json!({ "command": "open", "input": { "id": 1 } });
        full["delete"] = json!({ "command": "", "input": {} });
        full["colour"] = json!("from a later version");
        let mut deep = json!(1);
        for _ in 0..40 {
            deep = json!([deep]);
        }
        let mut too_deep = event("Deep", "2026-12-27", "2026-12-28");
        too_deep["action"] = json!({ "command": "open", "input": { "x": deep } });
        let events = json!([
            event("Late", "2026-12-30T10:00", "2026-12-30T10:00"),
            full,
            event("Whole", "2026-12-28", "2026-12-28"),
            too_deep,
            7,
            null,
            [],
            "x",
            {},
            event("", "2026-12-28", "2026-12-29"),
            event(" \n ", "2026-12-28", "2026-12-29"),
            event("Backwards", "2026-12-28T10:00", "2026-12-28T09:00"),
            event("Mixed", "2026-12-28", "2026-12-28T09:00"),
            event("No such day", "2026-02-30", "2026-03-01"),
            event("No such time", "2026-12-28T24:00", "2026-12-28T25:00"),
            event("Seconds", "2026-12-28T10:00:00Z", "2026-12-28T11:00:00Z"),
            event("Sign", "2026-12-28T+1:00", "2026-12-28T11:00"),
            event("Letters", "2026-12-28Tab:cd", "2026-12-28T11:00"),
            event("\u{e9}\u{e9}", "\u{e9}026-12-2", "2026-12-28"),
            event("Another year", "2030-01-01", "2030-01-02")
        ]);
        let k = read(&json!({ "from": "2026-12-01", "until": "2027-01-01", "events": events, "add": { "command": "add" } })).unwrap();
        assert_eq!(k.events.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Harbour tour", "Whole", "Late"]);
        let e = &k.events[0];
        assert_eq!((e.start, e.end, e.all_day, e.calendar.as_deref()), (d("2026-12-27").at(960), d("2026-12-27").at(1050), false, Some("Trips")));
        assert_eq!((e.action.as_ref().map(|a| a.command.as_str()), &e.delete), (Some("open"), &None));
        assert_eq!((k.events[1].end - k.events[1].start, k.events[1].all_day), (DAY, true), "a day lasts a day");
        assert_eq!(k.add, Some(Action::new("add")));
        assert_eq!(write(e.start), "2026-12-27T16:00");

        for bad in [
            json!(null),
            json!([]),
            json!({}),
            json!({ "from": "2026-12-01" }),
            json!({ "from": "2026-12-02", "until": "2026-12-01" }),
            json!({ "from": "0001-01-01", "until": "9999-01-01" }),
            json!({ "from": 1, "until": 2 }),
        ] {
            assert_eq!(read(&bad), None, "{bad}");
        }
        let empty = read(&json!({ "from": "2026-12-01", "until": "2026-12-01", "events": "none", "add": { "command": "add", "input": 7 } })).unwrap();
        assert_eq!((empty.events.len(), empty.add), (0, None));
        let many: Vec<_> = (0..MAX_EVENTS + 100).map(|_| event(&"long ".repeat(100), "2026-12-05", "2026-12-06")).collect();
        let k = known("2026-12-01", "2027-01-01", &many);
        assert_eq!((k.events.len(), k.events[0].title.chars().count()), (MAX_EVENTS, 201));
    }

    #[test]
    fn events_are_on_each_of_their_days() {
        let mut p = Plan::default();
        p.hear(Some(known(
            "2026-12-01",
            "2027-01-01",
            &[
                event("Trip", "2026-12-10", "2026-12-13"),
                event("Night", "2026-12-12T22:00", "2026-12-13T02:00"),
                event("Until midnight", "2026-12-13T20:00", "2026-12-14T00:00"),
                event("Moment", "2026-12-15T00:00", "2026-12-15T00:00"),
                event("From before", "2026-11-28", "2026-12-02"),
            ],
        )));
        assert_eq!((on(&p, "2026-12-09").len(), on(&p, "2026-12-10"), on(&p, "2026-12-12")), (0, vec!["Trip".to_string()], vec!["Trip".into(), "Night".into()]));
        assert_eq!((on(&p, "2026-12-13"), on(&p, "2026-12-14").len()), (vec!["Night".to_string(), "Until midnight".into()], 0));
        assert_eq!((on(&p, "2026-12-15"), on(&p, "2026-12-01"), on(&p, "2026-11-30").len()), (vec!["Moment".to_string()], vec!["From before".into()], 0));
    }

    #[test]
    fn other_days_are_asked_for_once() {
        let (june, july) = ((d("2027-05-31"), d("2027-07-05")), (d("2027-06-28"), d("2027-08-02")));
        let mut p = Plan::default();
        assert!(!p.show(june.0, june.1), "it knows of no days at all");
        p.hear(Some(known("2026-11-01", "2027-06-10", &[event("Tide", "2027-06-01", "2027-06-02")])));
        assert!(!p.show(d("2026-11-30"), d("2027-01-04")), "it has told of these");
        assert!(p.show(june.0, june.1));
        assert!(!p.show(june.0, june.1), "it is on its way");
        assert!(p.show(july.0, july.1) && !p.show(june.0, june.1), "there and back, and still on its way");
        let fair = |title: &str| Some(known("2027-05-31", "2027-07-05", &[event(title, "2027-06-20", "2027-06-21"), event("Gone since", "2027-06-01", "2027-06-02")]));
        assert!(p.looked(june.0, june.1, fair("Fair")));
        assert_eq!((on(&p, "2027-06-20"), on(&p, "2027-06-01")), (vec!["Fair".to_string()], vec!["Tide".into()]), "what is kept in step counts more");
        assert!(!p.show(june.0, june.1));

        // One that failed is asked again when another month was on show in between.
        assert!(!p.looked(july.0, july.1, None) && p.show(july.0, july.1));
        assert!(!p.looked(july.0, july.1, None) && !p.show(july.0, july.1));
        assert!(!p.show(june.0, june.1) && p.show(july.0, july.1));

        // An old one stays in sight until there is a new one.
        p.age();
        assert!(p.show(june.0, june.1));
        assert_eq!(on(&p, "2027-06-20"), ["Fair"]);
        assert!(!p.looked(june.0, june.1, fair("Fair")), "nothing is different");
        assert!(!p.show(june.0, june.1));
        // An answer about fewer days than were asked for is not asked for for ever.
        p.looked(july.0, july.1, Some(known("2027-06-28", "2027-07-02", &[])));
        assert!(!p.show(july.0, july.1));
        for m in 1..20 {
            let from = d("2028-01-01").add_months(m);
            p.show(from, from.add(42));
            p.looked(from, from.add(42), Some(Known { from, until: from.add(42), ..Known::default() }));
        }
        assert_eq!((p.looks.len(), p.waiting.len()), (LOOKS, 0));
        assert!(p.hear(None) && p.is_empty() && p.looks.is_empty());
        assert!(!p.looked(june.0, june.1, fair("Fair")) && on(&p, "2027-06-20").is_empty(), "it was switched off in the meantime");
    }

    #[test]
    fn the_same_event_is_known_by_its_title_and_times() {
        assert!(same(("Harbour  tour ", 1, 2), ("Harbour tour", 1, 2)));
        assert!(same(("A long ti…", 1, 2), ("A long title", 1, 2)) && same(("A long title", 1, 2), ("A long ti…", 1, 2)));
        for other in [("Harbour tour", 1, 3), ("Harbour tour", 0, 2), ("Harbour", 1, 2), ("Harbour tours", 1, 2), ("", 1, 2)] {
            assert!(!same(("Harbour tour", 1, 2), other), "{other:?}");
        }
    }
}
