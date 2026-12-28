//! What the calendar of the bar gets, and days that are far away.

mod common;

use common::*;
use mantel_google::when::DAY;
use mantel_protocol::days::Days;
use mantel_protocol::item::Action;
use mantel_protocol::{json, Outcome, Value};

fn timed(title: &str, start: &str, end: &str) -> Value {
    json!({ "summary": title, "start": { "dateTime": format!("{start}:00Z") }, "end": { "dateTime": format!("{end}:00Z") }, "status": "confirmed", "reminders": { "useDefault": true }, "htmlLink": "https://www.google.com/calendar/event?eid=x" })
}
fn whole(title: &str, start: &str, end: &str) -> Value {
    json!({ "summary": title, "start": { "date": start }, "end": { "date": end }, "status": "confirmed", "htmlLink": "https://www.google.com/calendar/event?eid=y" })
}
fn titles(d: &Days) -> Vec<&str> {
    d.events.iter().map(|e| e.title.as_str()).collect()
}
fn look(t: &Test, from: &str, until: &str) -> Days {
    serde_json::from_value(t.ok("look_days", json!({ "from": from, "until": until }))).unwrap()
}
fn code(o: Outcome) -> String {
    match o {
        Outcome::Failed { code, .. } => code,
        o => panic!("{o:?}"),
    }
}

#[test]
fn the_calendar_is_known_from_last_month_to_a_hundred_days_ahead() {
    let t = Test::signed_in("range");
    assert_eq!((t.days().events.len(), t.days().from == t.days().until), (0, true), "nothing is known before the first look");
    {
        let mut g = t.g();
        g.put_event("before", timed("Too long ago", "2026-10-02T10:00", "2026-10-02T11:00"));
        g.put_event("autumn", whole("Boat show", "2026-11-03", "2026-11-06"));
        g.put_event("today", timed("Harbour tour", "2026-12-27T16:00", "2026-12-27T17:00"));
        g.put_event("spring", timed("Spring tide", "2027-04-01T23:00", "2027-04-02T01:00"));
        g.put_event("summer", timed("Summer fair", "2027-06-01T10:00", "2027-06-01T11:00"));
        let mut no = timed("No, thanks", "2027-01-05T10:00", "2027-01-05T11:00");
        no["attendees"] = json!([{ "self": true, "responseStatus": "declined" }, {}]);
        g.put_event("no123", no);
        let mut guests = timed("With Ola", "2027-01-06T10:00", "2027-01-06T11:00");
        guests["attendees"] = json!([{ "self": true }, {}]);
        g.put_event("guests", guests);
    }
    t.engine.turn();
    let d = t.days();
    assert!(d.from.as_str() <= "2026-11-01" && d.until.as_str() >= "2027-04-06", "{} {}", d.from, d.until);
    assert_eq!(titles(&d), ["Boat show", "Harbour tour", "With Ola", "Spring tide"]);
    let of = |i: usize| (d.events[i].start.as_str(), d.events[i].end.as_str());
    assert_eq!((of(0), of(1), of(3)), (("2026-11-03", "2026-11-06"), ("2026-12-27T16:00", "2026-12-27T17:00"), ("2027-04-01T23:00", "2027-04-02T01:00")));
    let which = json!({ "calendar": OWNER, "id": "today" });
    assert_eq!((&d.events[1].action, &d.events[1].delete), (&Some(Action::with("open_event", which.clone())), &Some(Action::with("delete_event", which))));
    assert_eq!((&d.events[2].delete, &d.events[1].calendar, d.add), (&None, &None, Some(Action::new("add_event"))));

    // The near days are as before: only what is today is in the panel, and only changes are asked for.
    assert_eq!(t.titles(), ["Harbour tour"]);
    t.g().put_event("april", whole("Regatta", "2027-04-03", "2027-04-04"));
    let full = t.count("GET /calendar/v3/calendars/");
    t.later(900);
    assert_eq!(titles(&t.days()).last(), Some(&"Regatta"), "news from far ahead");
    assert_eq!(t.g().log.iter().filter(|l| l.contains("timeMin=")).count(), 1);
    assert_eq!(t.count("GET /calendar/v3/calendars/"), full + 1);
    // Another month, and a week later: everything is looked at once more.
    t.later(5 * DAY / 1000);
    assert_eq!((t.g().log.iter().filter(|l| l.contains("timeMin=")).count(), t.days().from), (2, "2026-11-24".into()));
    t.later(6 * DAY / 1000);
    assert_eq!(t.g().log.iter().filter(|l| l.contains("timeMin=")).count(), 2);
    t.later(2 * DAY / 1000);
    assert_eq!(t.g().log.iter().filter(|l| l.contains("timeMin=")).count(), 3);
}

#[test]
fn other_days_are_asked_for_once() {
    let t = Test::signed_in("look");
    assert_eq!(code(t.command("look_days", json!({ "from": "2027-06-01", "until": "2027-07-01" }))), "no_calendar");
    t.g().put_event("summer", timed("Summer fair", "2027-06-05T10:00", "2027-06-05T11:00"));
    t.g().put_event("night", timed("Night watch", "2027-05-31T22:00", "2027-06-01T02:00"));
    t.g().put_event("autumn", timed("Autumn fair", "2027-09-05T10:00", "2027-09-05T11:00"));
    t.engine.turn();
    let asked = || t.g().log.iter().filter(|l| l.contains("timeMin=")).count();
    assert_eq!(asked(), 1);
    // Days that are kept in step need nobody.
    look(&t, "2026-12-01", "2027-01-01");
    assert_eq!(asked(), 1);
    for _ in 0..3 {
        let d = look(&t, "2027-06-01", "2027-07-01");
        assert_eq!((titles(&d), d.from.as_str(), d.until.as_str()), (vec!["Night watch", "Summer fair"], "2027-06-01", "2027-07-01"));
    }
    assert_eq!(asked(), 2);
    assert!(t.days().events.is_empty(), "they are no part of the topic");
    for (from, until) in [("2027-06-01", "2027-06-01"), ("2027-06-01", "2027-08-03"), ("2027-06-31", "2027-07-02"), ("soon", "2027-07-02")] {
        assert_eq!(code(t.command("look_days", json!({ "from": from, "until": until }))), "bad_input", "{from} {until}");
    }

    // What was found there can be opened, moved, and deleted, and others can be added.
    let d = look(&t, "2027-06-01", "2027-07-01");
    let open = d.events[1].action.clone().unwrap();
    t.ok(&open.command, open.input);
    assert_eq!(t.opened.lock().unwrap().len(), 1);
    let delete = d.events[1].delete.clone().unwrap();
    t.ok(&delete.command, delete.input);
    t.ok("add_event", json!({ "title": "Tea", "start": "2027-06-09T16:00" }));
    for _ in 0..2 {
        // Before Google has them, and after.
        assert_eq!(titles(&look(&t, "2027-06-01", "2027-07-01")), ["Night watch", "Tea"]);
        t.engine.turn();
    }
    let gone = t.g().events["summer"].1["status"].clone();
    assert_eq!((gone, asked()), (json!("cancelled"), 2));

    // After a while it is asked again, and a no is only a no.
    t.pass(1200);
    t.g().error("GET", "timeMin=", 503, "backendError");
    assert_eq!(code(t.command("look_days", json!({ "from": "2027-06-01", "until": "2027-07-01" }))), "no_answer");
    assert_eq!(titles(&look(&t, "2027-06-01", "2027-07-01")), ["Night watch", "Tea"]);
    assert_eq!(asked(), 4);
    t.engine.sign_out(false).unwrap();
    assert_eq!(code(t.command("look_days", json!({ "from": "2027-06-01", "until": "2027-07-01" }))), "signed_out");
}

#[test]
fn a_new_event_is_in_the_days_at_once() {
    let t = Test::signed_in("days-add");
    t.engine.turn();
    let add = t.days().add.unwrap();
    t.ok(&add.command, json!({ "title": "Lunch", "start": "2027-02-01T13:00", "end": "2027-02-01T14:00" }));
    t.ok(&add.command, json!({ "title": "Market", "start": "2027-02-02" }));
    let seen = || t.days().events.into_iter().map(|e| (e.title, e.start, e.end)).collect::<Vec<_>>();
    let both = [("Lunch", "2027-02-01T13:00", "2027-02-01T14:00"), ("Market", "2027-02-02", "2027-02-03")].map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()));
    assert_eq!(seen(), both);
    t.engine.turn();
    assert_eq!((seen(), t.events()), (both.to_vec(), 2));
}

#[test]
fn an_event_before_the_first_look_is_not_left_to_the_bar() {
    let mut t = Test::signed_in("days-early");
    t.unplugged();
    t.engine.turn();
    // The bar shows why, and the words stay in its field.
    let add = t.days().add.expect("the bar would keep it for itself");
    assert_eq!(code(t.command(&add.command, json!({ "title": "Lunch", "start": "2027-02-01T13:00" }))), "no_calendar");
    assert!(t.engine.with(|s| s.kept.changes.is_empty()));
    t.engine.sign_out(false).ok();
    assert_eq!(t.days().add, None);

    // Where it can never come, the bar keeps its own.
    let t = Test::signed_in("days-off");
    assert!(t.days().add.is_some());
    t.g().error("GET", "/me/calendarList", 403, "accessNotConfigured");
    t.engine.turn();
    assert_eq!(t.days().add, None);
    t.engine.refresh().unwrap();
    t.engine.turn();
    let add = t.days().add.unwrap();
    t.ok(&add.command, json!({ "title": "Lunch", "start": "2027-02-01T13:00" }));
    t.engine.turn();
    assert_eq!(t.events(), 1);
}

#[test]
fn several_calendars_have_names() {
    let t = Test::signed_in("names");
    t.g().calendars = vec![json!({ "id": "trips@example.com", "summary": "Trips", "selected": true, "accessRole": "reader" })];
    t.g().event("tea22", "Tea", "19:00", "20:00");
    let mut tour = whole("Harbour tour", "2026-12-29", "2026-12-31");
    tour["calendar"] = json!("trips@example.com");
    t.g().put_event("tour1", tour.clone());
    tour["start"] = json!({ "date": "2027-07-01" });
    tour["end"] = json!({ "date": "2027-07-02" });
    t.g().put_event("tour2", tour);
    t.engine.turn();
    let all = |d: Days| d.events.into_iter().map(|e| (e.title, e.calendar, e.delete.is_some())).collect::<Vec<_>>();
    let trip = ("Harbour tour".to_string(), Some("Trips".to_string()), false);
    assert_eq!(all(t.days()), [("Tea".into(), None, true), trip.clone()], "the main one has only an address");
    assert_eq!(all(look(&t, "2027-07-01", "2027-08-01")), [trip]);
}

#[test]
fn a_reminder_far_ahead_does_not_come_early() {
    let t = Test::signed_in("far-reminder");
    t.g().put_event("far", timed("Regatta", "2027-02-10T10:00", "2027-02-10T11:00"));
    let next = t.engine.turn().unwrap();
    assert_eq!(next, t.time() + 15 * 60_000, "nothing but the next look");
    assert!(t.notices().is_empty() && t.titles().is_empty());
    t.now.store(mantel_google::when::read_time("2027-02-10T09:50:00Z").unwrap(), std::sync::atomic::Ordering::SeqCst);
    t.engine.turn();
    assert_eq!(t.notices().into_values().map(|n| n.title).collect::<Vec<_>>(), ["Regatta"]);
}
