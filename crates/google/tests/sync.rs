//! Hearing what is different at Google, and how often it is asked.

mod common;

use common::*;
use mantel_google::engine::Sight;
use mantel_google::when::{now, write_time};
use mantel_protocol::item::Show;
use mantel_protocol::json;

#[test]
fn everything_comes_in_pages() {
    let t = Test::new("pages");
    t.engine.set_client(CLIENT, SECRET).unwrap();
    {
        let mut g = t.g();
        g.page = 2;
        for i in 0..5 {
            g.event(&format!("event{i}"), &format!("Event {i}"), &format!("{}:00", 16 + i), &format!("{}:30", 16 + i));
            g.put_task(&format!("t{i}"), json!({ "title": format!("Task {i}") }));
        }
    }
    t.sign_in().unwrap();
    t.engine.turn();
    assert_eq!(t.titles(), ["Event 0", "Event 1", "Event 2", "Event 3", "Event 4", "Task 0", "Task 1", "Task 2", "Task 3", "Task 4"]);
    // The changes come in pages as well. If one of them fails, none counts, and the next look has them all.
    for i in 0..5 {
        t.g().put_event(&format!("event{i}"), json!({ "summary": format!("Moved {i}") }));
        t.g().mail(&format!("m{i}"), "Tides");
    }
    t.g().error("GET", "pageToken=2", 503, "backendError");
    t.later(900);
    assert!(t.titles().iter().any(|x| x == "Event 0") && !t.titles().iter().any(|x| x.starts_with("Moved")));
    t.later(900);
    assert_eq!(t.titles().iter().filter(|x| x.starts_with("Moved")).count(), 5);
    assert_eq!(t.titles().iter().filter(|x| *x == "Sam Reed").count(), 5);
    assert_eq!(t.island()[0], "5");
}

#[test]
fn only_changes_are_asked_for() {
    let t = Test::signed_in("changes");
    t.g().event("boat1", "Boat trip", "17:00", "18:00");
    t.g().event("tea22", "Tea", "19:00", "20:00");
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.g().put_task("b", json!({ "title": "Mend the sail" }));
    t.engine.turn();
    let from = t.asked();
    // Deleted, ticked in the app of Google, and new.
    t.g().put_event("boat1", json!({ "status": "cancelled" }));
    t.g().put_task("a", json!({ "status": "completed", "hidden": true }));
    t.g().put_task("b", json!({ "deleted": true }));
    t.g().put_task("c", json!({ "title": "Buy rope" }));
    t.later(900);
    assert_eq!(t.titles(), ["Tea", "Buy rope"]);
    let log = t.g().log[from..].join("\n");
    assert!(log.contains("syncToken=") && log.contains("updatedMin=") && log.contains("startHistoryId="), "{log}");
    assert!(!log.contains("/messages"), "nothing new in the mail, so no list: {log}");
}

#[test]
fn a_forgotten_past_leads_to_a_full_look() {
    let t = Test::signed_in("forgotten");
    t.g().event("boat1", "Boat trip", "17:00", "18:00");
    t.g().mail("m1", "Harbour plan");
    t.engine.turn();
    {
        let mut g = t.g();
        g.events.remove("boat1");
        g.event("tea22", "Tea", "19:00", "20:00");
        g.label("m1", &[], &["UNREAD"]);
        g.now.fetch_add(60_000, std::sync::atomic::Ordering::SeqCst);
        g.mail("m2", "Tides");
        (g.events_from, g.history_from) = (g.version, g.version + 1);
        g.version += 1;
    }
    t.later(900);
    // 410 for the calendar and 404 for the mail. What is gone is gone, and what has come is still told.
    assert_eq!(t.titles(), ["Tea", "Sam Reed", "Sam Reed"]);
    assert_eq!(t.rows().iter().map(|r| r.strong).collect::<Vec<_>>(), [false, true, false]);
    assert_eq!(t.notices().into_keys().collect::<Vec<_>>(), ["mail-m2"]);
}

#[test]
fn it_waits_as_long_as_google_says() {
    let t = Test::signed_in("wait");
    t.engine.turn();
    t.engine.sight(Sight::Panel);
    t.g().fault("GET", "/history", How::Say(429, vec![("Retry-After", "600".into())], json!({})));
    t.later(60);
    let (mail, other) = (t.count("GET /gmail"), t.count("GET /tasks"));
    // Also when the person presses for it. The others go on.
    t.engine.refresh().unwrap();
    let next = t.later(300).unwrap();
    assert_eq!(t.count("GET /gmail"), mail);
    assert!(t.count("GET /tasks") > other);
    assert!(next <= t.time() + 30_000);
    t.later(301);
    assert_eq!(t.count("GET /gmail"), mail + 1);

    // Without a word from Google the pauses grow by themselves.
    let mut gaps = Vec::new();
    for _ in 0..4 {
        t.g().error("GET", "/lists/list-1/tasks", 503, "backendError");
    }
    t.pass(60);
    let mut last = 0;
    while t.g().faults.iter().any(|f| f.path.contains("tasks")) {
        let n = t.count("GET /tasks/v1/users");
        let next = t.engine.turn().unwrap();
        if t.count("GET /tasks/v1/users") > n {
            gaps.push(t.time() - last);
            last = t.time();
        }
        t.now.store(next, std::sync::atomic::Ordering::SeqCst);
    }
    assert!(gaps[1..].iter().all(|g| *g >= 1000), "{gaps:?}");
    assert_eq!(t.notes(), ["Tasks is from 3:11 PM."]);
}

#[test]
fn it_asks_often_only_while_it_is_seen() {
    let t = Test::signed_in("pace");
    let next = |s| {
        t.engine.sight(s);
        t.engine.refresh().unwrap();
        t.engine.turn().unwrap() - t.time()
    };
    assert_eq!(next(Sight::Nothing), 15 * 60_000);
    assert_eq!(next(Sight::Something), 2 * 60_000);
    assert_eq!(next(Sight::Panel), 30_000);
    // Offline there is nothing to wait for but the line.
    t.engine.line(false);
    let asked = t.asked();
    assert_eq!(t.later(3600), None);
    assert_eq!((t.asked(), t.notes()), (asked, vec!["Offline".to_string()]));
    t.engine.line(true);
    t.g().mail("m1", "Harbour plan");
    t.engine.turn();
    assert_eq!((t.titles(), t.notes()), (vec!["Sam Reed".to_string()], vec![]));
}

#[test]
fn a_mail_notice_comes_once_and_goes_when_it_was_read_elsewhere() {
    let mut t = Test::new("notice");
    t.engine.set_client(CLIENT, SECRET).unwrap();
    t.g().mail("old", "From before");
    t.sign_in().unwrap();
    t.engine.turn();
    assert!(t.notices().is_empty(), "what was there before the sign-in is not news");
    t.pass(60);
    t.g().mail("m1", "Harbour plan");
    t.g().mail("m2", "Tides");
    t.g().mail("m3", "Ropes");
    t.later(840);
    let n = t.notices();
    assert_eq!(n.keys().collect::<Vec<_>>(), ["mail-m1", "mail-m2", "mail-m3"]);
    assert!(n.values().all(|n| n.show == Show::Card));
    assert_eq!((n["mail-m1"].title.as_str(), n["mail-m1"].text.as_deref()), ("Sam Reed", Some("Harbour plan\nTides & boats")));

    // Dismissed: the notice is gone, and the mail stays unread, here and there.
    let dismiss = n["mail-m1"].dismiss.clone();
    t.ok(&dismiss.command, dismiss.input);
    t.engine.turn();
    assert_eq!(t.notices().len(), 2);
    assert!(t.unread("m1") && t.titles().len() == 4 && t.count("POST /gmail") == 0);
    // "Mark read" is something else.
    t.ok("mark_read", json!({ "id": "m2" }));
    assert_eq!(t.notices().len(), 1, "at once, and not only after Google has said so");
    t.engine.turn();
    assert!(!t.unread("m2"));
    // Read on the phone.
    t.g().label("m3", &[], &["UNREAD"]);
    t.later(900);
    assert!(t.notices().is_empty());

    // After a pause the mail is old, so it is only in the history. And what was dismissed does not come back.
    t.restart();
    t.pass(7200);
    t.g().mail("m4", "While away");
    t.later(3600);
    let n = t.notices();
    assert_eq!((n.len(), n["mail-m4"].show), (1, Show::History));
}

#[test]
fn a_reminder_comes_at_its_time_and_goes_with_the_event() {
    let mut t = Test::signed_in("reminder");
    t.g().event("boat1", "Boat trip", "15:12", "16:00");
    let next = t.engine.turn().unwrap();
    assert_eq!(next, t.time() + 2 * 60_000, "ten minutes before");
    t.later(120);
    let n = t.notices().into_values().next().unwrap();
    assert_eq!((n.title.as_str(), n.text.as_deref(), n.show), ("Boat trip", Some("3:12 PM \u{2013} 4:00 PM"), Show::Card));
    t.ok(&n.dismiss.command, n.dismiss.input);
    t.engine.turn();
    assert!(t.notices().is_empty());
    t.restart();
    t.engine.turn();
    assert!(t.notices().is_empty(), "dismissed is dismissed");
    // Moved elsewhere to a later time, it counts again. The old one is over.
    t.g().event("boat1", "Boat trip", "15:30", "16:00");
    t.later(18 * 60);
    assert_eq!(t.notices().len(), 1);
    t.later(3600);
    assert!(t.notices().is_empty(), "it is over");
}

#[test]
fn a_reminder_does_not_wait_for_google() {
    let mut t = Test::signed_in("in-time");
    // By the real clock: it comes up in three seconds, and by then Google takes eight for an answer.
    let at = |ms: u64| json!({ "dateTime": write_time(now() + ms) });
    t.g().put_event("boat1", json!({ "summary": "Boat trip", "start": at(603_000), "end": at(3_600_000), "status": "confirmed", "reminders": { "useDefault": true } }));
    t.g().fault("GET", "/tasks/v1/users", How::Slow(8000));
    t.live();
    let start = std::time::Instant::now();
    while t.notices().is_empty() && start.elapsed().as_secs() < 15 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(t.g().slow, 1, "Google has not answered yet");
    let n = t.notices().into_values().next().unwrap();
    assert_eq!((n.title.as_str(), n.show), ("Boat trip", Show::Card));
}
