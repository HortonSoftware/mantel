//! Changes made here: sent once, looked up when it is not clear, and careful with changes from elsewhere.

mod common;

use common::*;
use mantel_google::engine::Sight;
use mantel_google::when::{read_day, Moment};
use mantel_protocol::json;

fn waiting(t: &Test) -> usize {
    t.engine.with(|s| s.kept.changes.len())
}

#[test]
fn a_change_shows_at_once_and_is_sent_once() {
    let t = Test::signed_in("once");
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.g().mail("m1", "Harbour plan");
    t.engine.turn();
    t.engine.sight(Sight::Panel);
    t.ok("tick_task", json!({ "list": "list-1", "id": "a", "value": true }));
    t.ok("archive", json!({ "id": "m1" }));
    // The ticked one stays while the panel is open, so that a wrong tick can be taken back.
    assert_eq!(t.titles(), ["Paint the boat"]);
    t.engine.turn();
    assert_eq!((waiting(&t), t.titles().len()), (0, 1));
    t.ok("tick_task", json!({ "list": "list-1", "id": "a", "value": false }));
    t.engine.turn();
    assert_eq!(t.task("a", "status"), "needsAction");
    t.ok("tick_task", json!({ "list": "list-1", "id": "a", "value": true }));
    t.engine.turn();
    t.engine.sight(Sight::Nothing);
    t.engine.turn();
    assert!(t.titles().is_empty());
    assert_eq!((t.count("PATCH /tasks"), t.count("POST /gmail")), (3, 1));
    assert_eq!(t.g().mails["m1"].labels.iter().collect::<Vec<_>>(), ["UNREAD"]);
}

#[test]
fn a_lost_answer_is_looked_up_and_not_repeated() {
    let mut t = Test::signed_in("lost");
    t.g().put_task("old", json!({ "title": "Buy rope" }));
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.g().mail("m1", "Harbour plan");
    t.engine.turn();
    for (method, path) in [("POST", "/lists/list-1/tasks"), ("PATCH", "/tasks/a"), ("POST", "/events"), ("POST", "/modify")] {
        t.g().fault(method, path, How::DoAndLose);
    }
    // One of the same name is there already.
    t.ok("add_task", json!({ "title": "Buy rope" }));
    t.ok("change_task", json!({ "list": "list-1", "id": "a", "due": "2026-12-30" }));
    t.ok("add_event", json!({ "title": "Tea", "start": "2026-12-27T19:00" }));
    t.ok("mark_read", json!({ "id": "m1" }));
    t.engine.turn();
    assert_eq!(waiting(&t), 4);
    // The program ends before it knows. Nothing of it is forgotten.
    t.restart();
    t.later(60);
    assert_eq!(waiting(&t), 0);
    let g = t.g();
    assert_eq!(g.tasks.values().filter(|x| x["title"] == "Buy rope").count(), 2);
    assert_eq!(g.tasks["a"]["due"], "2026-12-30T00:00:00.000Z");
    assert_eq!(g.events.len(), 1);
    assert_eq!((g.count("POST /tasks"), g.count("PATCH /tasks"), g.count("POST /calendar"), g.count("POST /gmail")), (1, 1, 1, 1), "nothing was sent twice");
    drop(g);
    assert_eq!(t.titles(), ["Tea", "Paint the boat", "Buy rope", "Buy rope", "Sam Reed"]);
    assert!(!t.rows()[4].strong, "the mail is read, and still in the inbox");
}

#[test]
fn a_lost_request_is_sent_again_after_looking() {
    let t = Test::signed_in("again");
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.engine.turn();
    t.g().fault("POST", "/lists/list-1/tasks", How::Lose);
    t.g().fault("POST", "/events", How::Lose);
    t.g().error("DELETE", "/tasks/a", 500, "backendError");
    t.ok("add_task", json!({ "title": "Buy rope" }));
    t.ok("delete_task", json!({ "list": "list-1", "id": "a" }));
    t.ok("add_event", json!({ "title": "Tea", "start": "2026-12-27T19:00", "end": "2026-12-27T19:30" }));
    let next = t.engine.turn().unwrap();
    assert!(next >= t.time() + 5000, "not at once, for it may still be on its way");
    assert_eq!(t.titles(), ["Tea", "Buy rope"], "meanwhile it shows as wanted");
    t.later(60);
    assert_eq!(waiting(&t), 0);
    assert_eq!(t.titles(), ["Tea", "Buy rope"]);
    assert_eq!((t.events(), t.task("a", "deleted")), (1, json!(true)));
    assert_eq!(t.g().tasks.values().filter(|x| x["title"] == "Buy rope").count(), 1);
}

#[test]
fn a_change_of_something_new_follows_it() {
    let t = Test::signed_in("follow");
    t.engine.turn();
    let id = t.ok("add_task", json!({ "title": "Buy rope", "due": "2026-12-28" }))["id"].clone();
    t.ok("change_task", json!({ "list": "list-1", "id": id, "title": "Buy long rope" }));
    let id = t.ok("add_event", json!({ "title": "Tea", "start": "2026-12-27T19:00" }))["id"].clone();
    t.ok("change_event", json!({ "calendar": OWNER, "id": id, "start": "2026-12-27T20:00" }));
    assert_eq!(t.titles(), ["Tea", "Buy long rope"]);
    t.engine.turn();
    assert_eq!((waiting(&t), t.titles()), (0, vec!["Tea".into(), "Buy long rope".into()]));
    assert_eq!(t.rows()[0].detail.as_deref(), Some("8:00 PM \u{2013} 9:00 PM"));
    assert_eq!(t.g().tasks.values().next().unwrap()["title"], "Buy long rope");
}

#[test]
fn both_sides_change_at_once() {
    let t = Test::signed_in("both");
    for id in ["event1", "event2", "event3", "event4"] {
        t.g().event(id, "Tea", "19:00", "20:00");
    }
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.g().put_task("b", json!({ "title": "Mend the sail" }));
    t.engine.turn();
    {
        // Elsewhere, before we have heard of it.
        let mut g = t.g();
        g.put_event("event1", json!({ "summary": "Tea with Kim" }));
        g.event("event2", "Tea", "21:00", "22:00");
        g.put_event("event3", json!({ "summary": "Dinner" }));
        g.put_event("event4", json!({ "status": "cancelled" }));
        g.put_task("a", json!({ "title": "Paint the red boat" }));
        g.put_task("b", json!({ "deleted": true }));
    }
    let late = json!({ "calendar": OWNER, "id": "event1", "start": "2026-12-27T19:30" });
    for id in ["event1", "event2"] {
        let mut v = late.clone();
        v["id"] = json!(id);
        t.ok("change_event", v);
    }
    t.ok("delete_event", json!({ "calendar": OWNER, "id": "event3" }));
    t.ok("change_event", json!({ "calendar": OWNER, "id": "event4", "title": "Late tea" }));
    t.ok("change_task", json!({ "list": "list-1", "id": "a", "due": "2026-12-28" }));
    t.engine.turn();
    let g = t.g();
    // They renamed it and we moved it: both.
    assert_eq!((g.events["event1"].1["summary"].clone(), g.events["event1"].1["start"]["dateTime"].as_str().unwrap().contains("19:30")), (json!("Tea with Kim"), true));
    // Both moved it: theirs stays, and we say so.
    assert!(g.events["event2"].1["start"]["dateTime"].as_str().unwrap().contains("21:00"));
    // It became something else, so it is not deleted.
    assert_eq!(g.events["event3"].1["status"], "confirmed");
    assert_eq!((g.tasks["a"]["title"].clone(), g.tasks["a"]["due"].clone()), (json!("Paint the red boat"), json!("2026-12-28T00:00:00.000Z")));
    drop(g);
    assert_eq!(waiting(&t), 0);
    let said: Vec<_> = t.notices().into_values().filter(|n| n.title == "Not changed").map(|n| n.text.unwrap()).collect();
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(said.iter().all(|s| s.starts_with("Tea\n")));
    t.later(900);
    assert_eq!(t.titles(), ["Dinner", "Tea with Kim", "Tea", "Paint the red boat"]);
}

#[test]
fn what_would_write_to_others_is_refused() {
    let t = Test::signed_in("guests");
    t.g().event("party", "Harbour party", "19:00", "20:00");
    t.g().put_event("party", json!({ "attendees": [{ "email": "kim@example.com" }, { "self": true }] }));
    t.engine.turn();
    let no = t.engine.delete_event(OWNER, "party").unwrap_err();
    assert_eq!(no.0, "guests");
    let day = |d| Moment::Day(read_day(d).unwrap());
    assert_eq!(t.engine.add_event(None, "Trip", day("2026-12-28"), Some(day("2026-12-28"))).unwrap_err().0, "bad_input");
    assert_eq!(t.engine.add_event(Some("other"), "Trip", day("2026-12-28"), None).unwrap_err().0, "no_calendar");
    assert_eq!(t.engine.add_task(None, " \n", None).unwrap_err().0, "bad_input");
    assert_eq!(waiting(&t), 0);
}

#[test]
fn a_change_waits_out_a_quota_and_a_time_without_a_line() {
    let t = Test::signed_in("quota");
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.engine.turn();
    t.g().fault("PATCH", "/tasks/a", How::Say(403, vec![], json!({ "error": { "errors": [{ "reason": "rateLimitExceeded" }] } })));
    t.ok("tick_task", json!({ "list": "list-1", "id": "a", "value": true }));
    let next = t.engine.turn().unwrap();
    assert!(waiting(&t) == 1 && next > t.time());
    t.engine.line(false);
    let asked = t.asked();
    t.later(600);
    assert_eq!(t.asked(), asked);
    assert_eq!(t.task("a", "status"), "needsAction");
    t.engine.line(true);
    t.engine.turn();
    assert_eq!((waiting(&t), t.task("a", "status"), t.count("PATCH")), (0, json!("completed"), 2));
}

#[test]
fn a_change_that_never_works_is_given_up_and_told() {
    let t = Test::signed_in("never");
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.engine.turn();
    t.g().error("PATCH", "/tasks/a", 400, "badRequest");
    t.ok("change_task", json!({ "list": "list-1", "id": "a", "title": "Paint" }));
    t.engine.turn();
    assert_eq!((waiting(&t), t.titles()), (0, vec!["Paint the boat".to_string()]));
    let (id, n) = t.notices().into_iter().next().unwrap();
    assert_eq!(n.title, "Not changed");
    t.ok("hide", json!({ "id": id }));
    assert!(t.notices().is_empty());
    for _ in 0..5 {
        t.g().fault("PATCH", "/tasks/a", How::Lose);
    }
    t.ok("change_task", json!({ "list": "list-1", "id": "a", "title": "Paint" }));
    for _ in 0..12 {
        t.later(120);
    }
    assert_eq!((waiting(&t), t.count("PATCH"), t.notices().len()), (0, 6, 1));
}

fn not_changed(t: &Test) -> Vec<String> {
    t.notices().into_values().filter(|n| n.title == "Not changed").map(|n| n.text.unwrap()).collect()
}

#[test]
fn a_new_task_is_not_taken_for_an_old_one_that_is_done() {
    let t = Test::signed_in("errand");
    t.g().put_task("old", json!({ "title": "Buy milk", "status": "completed", "hidden": true }));
    t.engine.turn();
    t.g().fault("POST", "/lists/list-1/tasks", How::Lose);
    t.ok("add_task", json!({ "title": "Buy milk" }));
    t.engine.turn();
    assert_eq!(waiting(&t), 1);
    t.later(60);
    assert_eq!(waiting(&t), 0);
    assert_eq!(t.g().tasks.values().filter(|x| x["title"] == "Buy milk" && x["status"] == "needsAction").count(), 1);
    assert_eq!(t.titles(), ["Buy milk"]);
}

#[test]
fn two_equal_new_tasks_become_two() {
    for (name, how) in [("equal-lost", How::Lose), ("equal-done", How::DoAndLose)] {
        let t = Test::signed_in(name);
        t.engine.turn();
        t.g().fault("POST", "/lists/list-1/tasks", how);
        t.ok("add_task", json!({ "title": "Buy milk" }));
        t.ok("add_task", json!({ "title": "Buy milk" }));
        for _ in 0..4 {
            t.later(60);
        }
        assert_eq!((waiting(&t), t.g().tasks.len(), t.titles().len()), (0, 2, 2), "{name}");
    }
}

#[test]
fn an_event_that_has_got_guests_is_left_alone() {
    let t = Test::signed_in("invited");
    for id in ["event1", "event2", "event3"] {
        t.g().event(id, "Tea", "19:00", "20:00");
    }
    t.engine.turn();
    let invite = |id: &str| t.g().put_event(id, json!({ "attendees": [{ "email": "kim@example.com" }, { "self": true }] }));
    invite("event1");
    invite("event2");
    t.ok("delete_event", json!({ "calendar": OWNER, "id": "event1" }));
    t.ok("change_event", json!({ "calendar": OWNER, "id": "event2", "start": "2026-12-27T21:00" }));
    // This one is done, but nobody hears of it. Then come guests, and only then would the second change go out.
    t.g().fault("PATCH", "/events/event3", How::DoAndLose);
    t.ok("change_event", json!({ "calendar": OWNER, "id": "event3", "title": "Late tea" }));
    t.engine.turn();
    t.ok("delete_event", json!({ "calendar": OWNER, "id": "event3" }));
    invite("event3");
    t.later(60);
    let g = t.g();
    assert!(["event1", "event2", "event3"].iter().all(|e| g.events[*e].1["status"] == "confirmed"));
    assert!(g.events["event2"].1["start"]["dateTime"].as_str().unwrap().contains("19:00"));
    drop(g);
    let said = not_changed(&t);
    assert_eq!((waiting(&t), said.len()), (0, 3), "{said:?}");
    assert!(said.iter().all(|s| s.contains("invited")), "{said:?}");
}

#[test]
fn archiving_leaves_a_reply_that_nobody_has_seen() {
    let t = Test::signed_in("reply");
    t.g().reply("m0", "t-1", "Harbour plan");
    t.g().label("m0", &[], &["UNREAD"]);
    t.pass(60);
    t.g().reply("m1", "t-1", "Harbour plan");
    t.engine.turn();
    t.engine.line(false);
    t.ok("archive", json!({ "id": "m1" }));
    assert!(t.titles().is_empty());
    t.pass(60);
    t.g().reply("m2", "t-1", "Harbour plan");
    t.engine.line(true);
    t.engine.turn();
    let inbox = |id: &str| t.g().mails[id].labels.contains("INBOX");
    // What was read before belongs to the conversation as well.
    assert_eq!((inbox("m0"), inbox("m1"), inbox("m2")), (false, false, true));
    t.later(900);
    assert_eq!((waiting(&t), t.titles().len()), (0, 1));
    assert_eq!(t.notices().into_keys().collect::<Vec<_>>(), ["mail-m2"]);
}

#[test]
fn a_newer_decision_from_elsewhere_stays() {
    let t = Test::signed_in("newer");
    t.g().mail("m1", "Harbour plan");
    t.g().mail("m2", "Tides");
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.g().event("event1", "Tea", "19:00", "20:00");
    t.engine.turn();
    for (method, path) in [("POST", "/m1/modify"), ("POST", "/batchModify"), ("PATCH", "/tasks/a"), ("PATCH", "/events/event1")] {
        t.g().fault(method, path, How::DoAndLose);
    }
    t.ok("mark_read", json!({ "id": "m1" }));
    t.ok("archive", json!({ "id": "m2" }));
    t.ok("tick_task", json!({ "list": "list-1", "id": "a", "value": true }));
    t.ok("change_event", json!({ "calendar": OWNER, "id": "event1", "title": "Late tea" }));
    t.engine.turn();
    assert_eq!((waiting(&t), t.unread("m1"), t.task("a", "status")), (4, false, json!("completed")));
    t.engine.line(false);
    t.pass(3600);
    // All of it taken back on the phone.
    t.g().label("m1", &["UNREAD"], &[]);
    t.g().label("m2", &["INBOX"], &[]);
    t.g().put_task("a", json!({ "status": "needsAction" }));
    t.g().put_event("event1", json!({ "summary": "Tea" }));
    t.engine.line(true);
    t.engine.turn();
    t.later(60);
    assert_eq!(waiting(&t), 0);
    assert!(t.unread("m1") && t.g().mails["m2"].labels.contains("INBOX"));
    assert_eq!((t.task("a", "status"), t.g().events["event1"].1["summary"].clone()), (json!("needsAction"), json!("Tea")));
    assert_eq!((t.count("POST /gmail"), t.count("PATCH")), (2, 2), "nothing was sent again");
    assert_eq!(t.titles(), ["Tea", "Paint the boat", "Sam Reed", "Sam Reed"]);
    // Gmail says that both were done. Of the other two nobody knows, so it is told.
    assert_eq!(not_changed(&t).len(), 2);
}

#[test]
fn a_lost_mail_change_is_sent_again() {
    let t = Test::signed_in("mail-again");
    t.g().mail("m1", "Harbour plan");
    t.g().mail("m2", "Tides");
    t.engine.turn();
    t.g().fault("POST", "/m1/modify", How::Lose);
    t.g().fault("POST", "/batchModify", How::Lose);
    t.ok("mark_read", json!({ "id": "m1" }));
    t.ok("archive", json!({ "id": "m2" }));
    t.engine.turn();
    assert!(waiting(&t) == 2 && t.unread("m1"));
    t.later(60);
    assert!(waiting(&t) == 0 && !t.unread("m1") && !t.g().mails["m2"].labels.contains("INBOX"));
    assert_eq!(t.count("POST /gmail"), 4);
}
