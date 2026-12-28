//! The panel: the inbox, an open mail, and the tasks.

mod common;

use common::*;
use mantel_google::engine::Sight;
use mantel_protocol::item::{Item, Part, Press, Row, MAX_ITEMS_BYTES};
use mantel_protocol::{json, Value};

const OLA: &str = "Ola <ola@example.com>";
const PER: &str = "Per <per@example.com>";

/// The panel is open, and everything was looked at.
fn seen(name: &str, fill: impl FnOnce(&mut Google)) -> Test {
    let t = Test::signed_in(name);
    fill(&mut t.g());
    t.engine.sight(Sight::Panel);
    t.engine.turn();
    t
}
fn main_rows(t: &Test) -> Vec<Row> {
    t.main().parts.into_iter().filter_map(|p| if let Part::Row(r) = p { Some(r) } else { None }).filter(|r| r.id != "account").collect()
}
fn labels(parts: &[Part]) -> Vec<&str> {
    parts.iter().filter_map(|p| if let Part::Button { label, .. } = p { Some(label.as_str()) } else { None }).collect()
}
/// A click on a button of a row, or on the row itself.
fn press(t: &Test, r: &Row, label: &str) {
    let found = r.parts.iter().find_map(|p| match p {
        Part::Button { label: l, press: Press::Action(a), .. } if l == label => Some(a.clone()),
        _ => None,
    });
    let a = found.unwrap_or_else(|| panic!("no button {label}"));
    t.ok(&a.command, a.input);
}
fn waiting(t: &Test) -> usize {
    t.engine.with(|s| s.kept.changes.len())
}

#[test]
fn the_inbox_has_read_and_unread_conversations() {
    let t = seen("inbox", |g| {
        g.now.fetch_sub(24 * 3_600_000, std::sync::atomic::Ordering::SeqCst);
        g.write("m1", "t-1", OLA, Value::Null);
        g.label("m1", &[], &["UNREAD"]);
        g.write("m2", "t-2", OLA, Value::Null);
        g.label("m2", &[], &["UNREAD"]);
        g.now.fetch_add(24 * 3_600_000, std::sync::atomic::Ordering::SeqCst);
        g.write("m3", "t-2", PER, Value::Null);
        // Neither a draft nor what was sent makes it look different.
        g.write("m4", "t-2", "me@example.com", Value::Null);
        g.label("m4", &["DRAFT"], &["INBOX", "UNREAD"]);
    });
    let s = t.sections();
    assert_eq!(s.iter().map(|s| (s.id.as_str(), s.title.as_str(), s.main)).collect::<Vec<_>>(), [("inbox", "Inbox", true), ("day", "Today", false)]);
    let r = main_rows(&t);
    let look = |r: &Row| (r.title.clone(), r.detail.clone().unwrap(), r.text.clone().unwrap(), r.aside.clone().unwrap(), r.strong);
    assert_eq!(look(&r[0]), ("Per (2)".into(), "Harbour plan".into(), "Tides & boats".into(), "3:00 PM".into(), true));
    assert_eq!(look(&r[1]), ("Ola".into(), "Harbour plan".into(), "Tides & boats".into(), "Yesterday".into(), false));
    assert_eq!((labels(&r[0].parts), labels(&r[1].parts)), (vec!["Mark read", "Archive"], vec!["Mark unread", "Archive"]));
    assert_eq!(t.island()[0], "1");

    // Both ways show at once, and only what is different is asked for again.
    press(&t, &r[0], "Mark read");
    press(&t, &r[1], "Mark unread");
    assert_eq!((main_rows(&t).iter().map(|r| r.strong).collect::<Vec<_>>(), t.island()[0].as_str()), (vec![false, true], "1"));
    t.engine.turn();
    assert_eq!((waiting(&t), t.unread("m1"), t.unread("m3"), t.count("POST /gmail")), (0, true, false, 2));
    assert_eq!((main_rows(&t).iter().map(|r| r.strong).collect::<Vec<_>>(), t.island()[0].as_str()), (vec![false, true], "1"));
    t.later(60);
    // Yesterday's second one is hidden behind the newest, so nobody has asked what is in it.
    let asked = t.count("GET /gmail/v1/users/me/messages/");
    assert_eq!(asked, 2, "changes of what is known cost only the lists");
    t.g().write("m5", "t-5", PER, Value::Null);
    t.later(60);
    assert_eq!((main_rows(&t).len(), t.count("GET /gmail/v1/users/me/messages/")), (3, asked + 1));
    press(&t, &main_rows(&t)[0], "Archive");
    t.engine.turn();
    assert!(main_rows(&t).len() == 2 && !t.g().mails["m5"].labels.contains("INBOX"));
}

#[test]
fn older_mail_comes_on_demand() {
    let t = seen("older", |g| {
        for i in 0..90 {
            g.now.fetch_add(1000, std::sync::atomic::Ordering::SeqCst);
            g.write(&format!("m{i:02}"), &format!("t-{i:02}"), OLA, Value::Null);
            g.label(&format!("m{i:02}"), &[], &["UNREAD"]);
        }
    });
    assert_eq!((main_rows(&t).len(), labels(&t.main().parts)), (40, vec!["Older"]));
    let asked = t.count("GET /gmail/v1/users/me/messages/");
    assert_eq!(asked, 40);
    t.click("Older");
    assert!(t.main().parts.iter().any(|p| matches!(p, Part::Progress { .. })) && labels(&t.main().parts).is_empty());
    t.engine.turn();
    assert_eq!((main_rows(&t).len(), t.count("GET /gmail/v1/users/me/messages/")), (80, 80), "what is known is not asked for again");
    t.click("Older");
    t.engine.turn();
    assert_eq!((main_rows(&t).len(), labels(&t.main().parts)), (90, vec![]));
    t.engine.sight(Sight::Something);
    assert_eq!(main_rows(&t).len(), 40);
    t.later(900);
    t.engine.sight(Sight::Panel);
    assert_eq!((main_rows(&t).len(), labels(&t.main().parts)), (40, vec!["Older"]));
}

#[test]
fn a_conversation_opens_in_the_panel_and_is_read_once() {
    let t = seen("open", |g| {
        let both = json!({ "mimeType": "multipart/alternative", "parts": [part("text/plain", "Only words"), part("text/html", "<p>Boats at <b>noon</b> \u{2013} s\u{e9}e you</p>")] });
        g.write("m1", "t-1", OLA, both);
        g.now.fetch_add(60_000, std::sync::atomic::Ordering::SeqCst);
        let file = json!({ "mimeType": "application/pdf", "filename": "Harbour plan.pdf", "body": { "attachmentId": "x" } });
        g.write("m2", "t-1", PER, json!({ "mimeType": "multipart/mixed", "parts": [part("text/plain", "Fine with me.\r\n\r\nOn Sunday, Ola wrote:\r\n> Boats at noon\r\n"), file] }));
    });
    let r = main_rows(&t);
    let a = r[0].action.clone().unwrap();
    t.ok(&a.command, a.input);
    let m = t.main();
    assert_eq!((m.id.as_str(), m.title.as_str(), m.back.as_ref().map(|b| b.command.as_str())), ("mail-t-1", "Harbour plan", Some("close_letter")));
    assert!(m.parts.iter().any(|p| matches!(p, Part::Progress { label, .. } if label == "Loading")));
    t.engine.read_letter();
    // Two clicks are one.
    t.open("t-1");
    assert_eq!(t.count("GET /gmail/v1/users/me/threads/t-1?format=full"), 1);
    assert_eq!(labels(&t.main().parts), ["Archive", "Mark unread", "Open in Gmail"]);
    let r = main_rows(&t);
    assert_eq!((r[0].title.as_str(), r[0].detail.as_deref(), r[0].aside.as_deref(), &r[0].text), ("Per", Some("per@example.com"), Some("3:01 PM"), &None));
    assert_eq!((r[1].title.as_str(), r[1].text.as_deref()), ("Ola", Some("Tides & boats")));
    assert_eq!(t.text().trim(), "Fine with me.");
    assert!(t.main().parts.iter().any(|p| matches!(p, Part::Text { text, .. } if text == "Attached: Harbour plan.pdf")));
    // The older one is folded until somebody clicks on it.
    let a = r[1].action.clone().unwrap();
    t.ok(&a.command, a.input.clone());
    assert!(t.text().contains("Boats at noon \u{2013} s\u{e9}e you") && !t.text().contains("Only words"), "{}", t.text());
    t.ok(&a.command, a.input);
    assert!(!t.text().contains("noon"));

    // All of it is read, each mail once.
    assert_eq!(t.island()[0], "0");
    t.engine.turn();
    t.open("t-1");
    t.later(60);
    assert_eq!((waiting(&t), t.unread("m1"), t.unread("m2"), t.count("POST /gmail")), (0, false, false, 2));
    t.click("Open in Gmail");
    assert!(t.opened.lock().unwrap()[0].ends_with("#all/t-1"));
    let back = t.main().back.unwrap();
    t.ok(&back.command, json!({}));
    assert_eq!((t.main().id.as_str(), main_rows(&t)[0].strong), ("inbox", false));

    // Unread again is the last word, and the mail is closed.
    t.open("m2");
    t.click("Mark unread");
    assert_eq!((t.main().id.as_str(), main_rows(&t)[0].strong), ("inbox", true));
    t.engine.turn();
    assert!(t.unread("m2") && !t.unread("m1"));
}

#[test]
fn a_notice_still_opens_gmail() {
    let t = seen("notice-click", |_| ());
    t.g().write("m1", "t-1", OLA, Value::Null);
    t.later(60);
    let a = t.notices()["mail-m1"].action.clone().unwrap();
    t.ok(&a.command, a.input);
    assert!(t.opened.lock().unwrap()[0].starts_with("https://mail.google.com/") && t.main().id == "inbox");
    // Reading it in the panel takes the notice away.
    t.open("m1");
    assert!(t.notices().is_empty());
}

#[test]
fn a_long_conversation_stays_within_the_limits() {
    let t = seen("long", |g| {
        for i in 0..25 {
            g.now.fetch_add(1000, std::sync::atomic::Ordering::SeqCst);
            // Three bytes each, so that the bytes run out as well as the characters.
            g.write(&format!("m{i:02}"), "t-1", OLA, part("text/plain", &format!("{i:02}{}\n", "\u{6e2f}".repeat(29_997))));
        }
    });
    t.open("t-1");
    assert_eq!(main_rows(&t).len(), 20);
    assert_eq!(t.notes(), ["Earlier mails are in Gmail."]);
    for i in 22..24 {
        t.ok("unfold", json!({ "id": format!("m{i}") }));
    }
    let text = t.text();
    assert!(text.starts_with("24") && text.contains("23") && !text.contains("22\u{6e2f}"));
    assert!(text.chars().count() <= 60_000 && t.notes().iter().any(|n| n == "The rest is in Gmail."), "{:?}", t.notes());
    let items = serde_json::to_vec(&t.items()).unwrap().len();
    assert!(items < MAX_ITEMS_BYTES, "{items}");
    // There is room for the third once the first is folded.
    t.ok("unfold", json!({ "id": "m24" }));
    assert!(t.text().contains("22\u{6e2f}"));
}

#[test]
fn a_mail_without_text_says_so() {
    let t = seen("no-text", |g| {
        g.write("m1", "t-1", OLA, json!({ "mimeType": "multipart/mixed", "parts": [part("text/html", "<html><body> </body></html>")] }));
        g.write("m2", "t-2", OLA, part("text/html", "<p>Only a page</p>"));
    });
    t.open("t-1");
    assert!(t.text().is_empty() && t.main().parts.iter().any(|p| matches!(p, Part::Text { text, .. } if text == "No text")));
    t.open("t-2");
    assert_eq!(t.text().trim(), "Only a page");
}

#[test]
fn an_open_mail_says_that_earlier_text_was_left_out() {
    let quote = "<div style='border:none;border-top:solid 1pt'>From: Per<br>Sent: Monday<br>To: Ola<br>Subject: Gate</div><p>The code is 4711.</p>";
    let t = seen("left-out", |g| {
        for (id, thread, own) in [("m1", "t-1", "FYI"), ("m2", "t-1", "Fine."), ("m3", "t-2", "Hello"), ("m4", "t-2", "See below")] {
            g.now.fetch_add(1000, std::sync::atomic::Ordering::SeqCst);
            g.write(id, thread, OLA, part("text/html", &format!("<p>{own}</p>{quote}")));
        }
        g.mails.get_mut("m4").unwrap().subject = "WG: Gate".into();
    });
    let said = |t: &Test| t.main().parts.iter().filter(|p| matches!(p, Part::Text { text, .. } if text == "Earlier text is in Gmail.")).count();
    t.open("t-1");
    assert_eq!((t.text().trim(), said(&t)), ("Fine.", 1));
    // The first one of a conversation is whole: what it quotes is nowhere else.
    t.ok("unfold", json!({ "id": "m1" }));
    assert!(t.text().contains("FYI") && t.text().contains("4711") && said(&t) == 1, "{}", t.text());
    t.open("t-2");
    assert!(t.text().contains("See below") && t.text().contains("4711") && said(&t) == 0, "{}", t.text());
}

#[test]
fn a_mail_that_does_not_come_can_be_tried_again() {
    let t = seen("again-mail", |g| g.write("m1", "t-1", OLA, part("text/plain", "Boats at noon")));
    t.g().error("GET", "/threads/t-1?format=full", 503, "backendError");
    t.open("t-1");
    assert_eq!((t.notes(), labels(&t.main().parts)), (vec!["Gmail does not answer.".to_string()], vec!["Try again", "Open in Gmail"]));
    assert!(t.unread("m1") && waiting(&t) == 0, "nobody has read it yet");
    t.click("Try again");
    t.engine.read_letter();
    assert_eq!(t.text(), "Boats at noon");
    // When Google asks for a pause, it gets it, whatever is clicked.
    t.ok("close_letter", json!({}));
    t.g().fault("GET", "/threads/t-1?format=full", How::Say(429, vec![("Retry-After", "600".into())], json!({})));
    t.open("t-1");
    let asked = t.count("GET /gmail");
    t.click("Try again");
    t.engine.read_letter();
    assert_eq!((t.count("GET /gmail"), t.notes()), (asked, vec!["Google asks for a pause. Try again later.".to_string()]));
    t.pass(601);
    t.click("Try again");
    t.engine.read_letter();
    assert_eq!(t.text(), "Boats at noon");
    // Gone in the meantime.
    t.open("nowhere");
    assert_eq!(t.notes(), ["It is not there any more."]);
}

#[test]
fn closing_the_panel_forgets_the_text() {
    let t = seen("forget", |g| g.write("m1", "t-1", OLA, part("text/plain", "Boats at noon")));
    let shown = |t: &Test| serde_json::to_string(&t.items()).unwrap().contains("Boats at noon");
    t.open("t-1");
    t.engine.turn();
    assert!(shown(&t));
    t.engine.sight(Sight::Something);
    assert!(!shown(&t) && t.engine.with(|s| s.letter.is_none()));
    t.engine.sight(Sight::Panel);
    assert_eq!(t.main().id, "inbox");
    // Closed before the answer is there.
    t.g().label("m1", &["UNREAD"], &[]);
    t.ok("open_letter", json!({ "id": "t-1" }));
    let asked = t.count("GET /gmail/v1/users/me/threads/t-1?format=full");
    t.engine.sight(Sight::Nothing);
    t.engine.read_letter();
    assert!(!shown(&t) && t.unread("m1") && t.count("GET /gmail/v1/users/me/threads/t-1?format=full") == asked);
    for f in std::fs::read_dir(&t.folder).unwrap() {
        let bytes = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!bytes.windows(5).any(|w| w == b"Boats"));
    }
    assert!(!t.engine.with(|s| serde_json::to_string(&s.kept).unwrap()).contains("Boats"));
}

#[test]
fn archiving_an_open_mail_goes_back() {
    let t = seen("archive-open", |g| g.write("m1", "t-1", OLA, part("text/plain", "Boats at noon")));
    t.open("t-1");
    // A reply that came since the mail was opened stays.
    t.pass(60);
    t.g().write("m2", "t-1", PER, Value::Null);
    t.later(60);
    t.click("Archive");
    assert_eq!((t.main().id.as_str(), main_rows(&t).len()), ("inbox", 1));
    t.engine.turn();
    let inbox = |id: &str| t.g().mails[id].labels.contains("INBOX");
    assert_eq!((inbox("m1"), inbox("m2")), (false, true));
    t.open("t-1");
    t.click("Archive");
    t.engine.turn();
    assert!(main_rows(&t).is_empty() && !inbox("m2"));
    assert!(t.main().parts.iter().any(|p| matches!(p, Part::Text { text, .. } if text == "No mail")));
}

#[test]
fn a_mail_opens_while_google_is_slow_elsewhere() {
    let mut t = seen("quick", |g| g.write("m1", "t-1", OLA, part("text/plain", "Boats at noon")));
    t.g().fault("GET", "/tasks/v1/users", How::Slow(8000));
    t.live();
    t.engine.sight(Sight::Panel);
    let start = std::time::Instant::now();
    while t.g().slow == 0 && start.elapsed().as_secs() < 15 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    t.open("t-1");
    assert_eq!((t.text().as_str(), t.g().slow), ("Boats at noon", 1));
}

#[test]
fn tasks_are_ticked_written_and_deleted_in_their_rows() {
    let t = seen("tasks", |g| {
        g.put_task("a", json!({ "title": "Paint the boat", "due": "2026-12-28T00:00:00.000Z" }));
        g.put_task("b", json!({ "title": "Mend the sail" }));
    });
    let day = t.sections().remove(1);
    assert!(!day.main && day.parts.iter().all(|p| !matches!(p, Part::Switch { .. })));
    let field = day.parts.iter().find_map(|p| if let Part::Field { label, action, .. } = p { Some((label.clone(), action.clone())) } else { None }).unwrap();
    assert_eq!(field.0, "Add a task");
    // What the bar adds is the value.
    let call = |a: &mantel_protocol::item::Action, v: Value| t.ok(&a.command, a.input_with(v));
    call(&field.1, json!("Buy rope"));
    assert_eq!(t.command("add_task", json!({})), mantel_protocol::Outcome::failed("bad_input", "It needs a title."));
    let row = |title: &str| t.rows().into_iter().find(|r| r.title == title).unwrap_or_else(|| panic!("no {title}"));
    let edit = row("Paint the boat").edit.unwrap();
    assert_eq!(edit.text, "Paint the boat");
    call(&edit.action, json!("Paint the red boat"));
    let [Part::Day { day, action, .. }, Part::Button { label, press: Press::Action(delete), .. }] = &edit.parts[..] else { panic!("{:?}", edit.parts) };
    assert_eq!((day.as_deref(), label.as_str()), (Some("2026-12-28"), "Delete"));
    call(action, json!("2026-12-30"));
    assert_eq!(row("Paint the red boat").detail.as_deref(), Some("Dec 30"));
    t.engine.turn();
    assert_eq!((t.task("a", "title"), t.task("a", "due")), (json!("Paint the red boat"), json!("2026-12-30T00:00:00.000Z")));
    call(action, json!(""));
    t.engine.turn();
    assert_eq!((t.task("a", "due"), row("Paint the red boat").detail), (Value::Null, None));
    assert!(t.g().tasks.values().any(|x| x["title"] == "Buy rope"));

    // The bar asks before it calls a command that is marked like this.
    let (manifest, _) = mantel_protocol::Manifest::read(mantel_google::module::MANIFEST).unwrap();
    assert!(manifest.command(&delete.command).unwrap().destructive);
    t.ok(&delete.command, delete.input.clone());
    t.engine.turn();
    assert_eq!((t.task("a", "deleted"), t.titles()), (json!(true), vec!["Buy rope".to_string(), "Mend the sail".into()]));
}

#[test]
fn a_done_task_stays_until_the_panel_is_closed() {
    let t = seen("done", |g| g.put_task("a", json!({ "title": "Paint the boat" })));
    let tick = |on: bool| {
        let c = t.rows()[0].check.clone().unwrap();
        assert_eq!(c.on, !on);
        t.ok(&c.action.command, c.action.input_with(json!(on)));
        t.later(60);
    };
    tick(true);
    assert!(t.rows()[0].check.as_ref().unwrap().on && t.task("a", "status") == "completed");
    tick(false);
    assert_eq!(t.task("a", "status"), "needsAction");
    tick(true);
    t.engine.sight(Sight::Something);
    t.engine.turn();
    assert!(t.rows().is_empty());
}

#[test]
fn what_is_not_on_can_be_switched_on() {
    let t = Test::signed_in("switch");
    t.engine.sight(Sight::Panel);
    t.g().write("m1", "t-1", OLA, Value::Null);
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    // First it asks twice whose it is, and then each part has its look.
    for path in ["/me/profile", "/me/profile", "/me/calendarList", "/me/calendarList"] {
        t.g().error("GET", path, 403, "accessNotConfigured");
    }
    t.engine.turn();
    let m = t.main();
    assert_eq!((t.sections().len(), m.id.as_str(), m.title.as_str()), (1, "day", "Tasks"), "without mail the day is what the panel is for");
    assert_eq!(t.notes(), ["Calendar is not switched on in your Google project.", "Gmail is not switched on in your Google project."]);
    t.click("Switch on");
    assert_eq!(t.opened.lock().unwrap()[..], ["https://console.cloud.google.com/flows/enableapi?apiid=calendar-json.googleapis.com,gmail.googleapis.com"]);
    // From now on it is looked at often, and not only after an hour.
    t.g().faults.clear();
    t.later(20);
    assert_eq!((t.main().id.as_str(), t.notes().len(), main_rows(&t).len()), ("inbox", 0, 1));
    assert_eq!(t.command("switch_on", json!({})), mantel_protocol::Outcome::failed("not_there", "It is not there any more."));
    // By now Google can say whose it is.
    t.engine.turn();
    assert_eq!(t.engine.with(|s| s.kept.owner.clone()).as_deref(), Some(OWNER));
}

#[test]
fn only_the_inbox_without_calendar_and_tasks() {
    let t = Test::new("mail-only");
    t.engine.set_client(CLIENT, SECRET).unwrap();
    t.g().scope = "https://www.googleapis.com/auth/gmail.modify".into();
    t.g().write("m1", "t-1", OLA, Value::Null);
    t.sign_in().unwrap();
    t.engine.turn();
    assert_eq!((t.sections().len(), t.main().id.as_str(), main_rows(&t).len()), (1, "inbox", 1));
    assert!(matches!(t.items().remove("panel"), Some(Item::Panel(_))));
}

/// Whether it says so somewhere in a section.
fn says(t: &Test, section: &str, words: &str) -> bool {
    t.sections().iter().filter(|s| s.id == section).flat_map(|s| &s.parts).any(|p| matches!(p, Part::Text { text, .. } if text == words))
}
fn bars(t: &Test, section: &str) -> usize {
    t.sections().iter().filter(|s| s.id == section).flat_map(|s| &s.parts).filter(|p| matches!(p, Part::Progress { .. })).count()
}
/// Signed in with a new project, where nothing is switched on, and the person has just clicked on "Switch on".
fn switching(name: &str) -> Test {
    let t = Test::signed_in(name);
    t.engine.sight(Sight::Panel);
    // First it asks twice whose it is, and then each part has its look.
    for path in ["/me/profile", "/me/profile", "/me/calendarList", "/me/calendarList", "/tasks/v1/users"] {
        t.g().error("GET", path, 403, "accessNotConfigured");
    }
    t.engine.turn();
    assert!(t.g().faults.is_empty() && t.notes().len() == 3, "{:?}", t.notes());
    t.ok("switch_on", json!({}));
    t
}

#[test]
fn with_nothing_switched_on_the_panel_is_small() {
    let t = switching("off");
    assert!(t.sections().is_empty(), "a section would make it tall");
    assert!(labels(&t.panel()).contains(&"Switch on") && t.panel().iter().any(|p| matches!(p, Part::Row(r) if r.id == "account")));
}

#[test]
fn a_calendar_that_comes_on_before_gmail_stops_nothing() {
    let t = switching("calendar-first");
    // Gmail says no in this look, and once more when it is asked whose it is.
    for _ in 0..2 {
        t.g().error("GET", "/me/profile", 403, "accessNotConfigured");
    }
    t.later(20);
    assert_eq!(t.notes(), ["Gmail is not switched on in your Google project."]);
    let next = t.engine.turn().unwrap();
    assert!(t.g().faults.is_empty());
    assert_eq!((t.engine.with(|s| (s.kept.sure, s.kept.owner.clone())), next), ((true, Some(OWNER.to_string())), t.time() + 20_000));
    t.g().write("m1", "t-1", OLA, Value::Null);
    t.later(20);
    assert_eq!((t.notes().len(), t.main().id.as_str(), main_rows(&t).len()), (0, "inbox", 1));
}

#[test]
fn tasks_that_come_on_first_do_not_ask_whose_they_are() {
    let t = switching("tasks-first");
    let off = || ["/me/profile", "/me/calendarList"].map(|path| t.g().error("GET", path, 403, "accessNotConfigured"));
    off();
    let next = t.later(20).unwrap();
    assert_eq!((t.engine.with(|s| s.kept.sure), next), (true, t.time() + 20_000));
    t.ok("add_task", json!({ "value": "Buy rope" }));
    off();
    t.later(20);
    assert!(waiting(&t) == 0 && t.g().tasks.values().any(|x| x["title"] == "Buy rope"));
    // Now the others as well, and then it is known.
    t.later(20);
    t.engine.turn();
    assert_eq!((t.notes().len(), t.engine.with(|s| s.kept.owner.clone()).as_deref()), (0, Some(OWNER)));
}

#[test]
fn a_hiccup_while_it_comes_on_does_not_hide_whose_it_is() {
    let t = switching("hiccup");
    for path in ["/me/profile", "/me/calendarList"] {
        t.g().error("GET", path, 503, "backendError");
    }
    t.later(20);
    assert!(t.g().faults.is_empty());
    t.later(600);
    t.engine.turn();
    assert_eq!((t.notes().len(), t.engine.with(|s| s.kept.owner.clone()).as_deref()), (0, Some(OWNER)));
}

#[test]
fn a_new_task_that_is_ticked_at_once_is_there_once() {
    let t = seen("tick-new", |_| ());
    t.ok("add_task", json!({ "value": "Buy rope" }));
    let row = t.rows().remove(0);
    let tick = row.check.unwrap().action;
    for on in [true, false, true] {
        t.ok(&tick.command, tick.input_with(json!(on)));
        assert_eq!(t.rows().iter().map(|r| (r.id.as_str(), r.check.as_ref().unwrap().on)).collect::<Vec<_>>(), [(row.id.as_str(), on)]);
    }
    t.engine.turn();
    assert_eq!((waiting(&t), t.rows().len(), t.rows()[0].id.as_str(), t.rows()[0].check.as_ref().unwrap().on), (0, 1, row.id.as_str(), true));
    assert!(t.g().tasks.values().all(|x| x["status"] == "completed"));
}

#[test]
fn a_new_task_keeps_its_row_when_google_has_it() {
    let t = seen("first-id", |_| ());
    t.ok("add_task", json!({ "value": "Buy rope" }));
    let before = t.rows().remove(0);
    t.engine.turn();
    let google = t.g().tasks.keys().next().unwrap().clone();
    assert_eq!((waiting(&t), t.rows()), (0, vec![before.clone()]), "all of it, or the bar closes what is open in it");
    t.later(60);
    assert_eq!(t.rows(), [before.clone()]);
    // What the person writes there arrives, and so do the day and the tick.
    let edit = before.edit.unwrap();
    t.ok(&edit.action.command, edit.action.input_with(json!("Buy long rope")));
    let [Part::Day { action: day, .. }, Part::Button { press: Press::Action(delete), .. }] = &edit.parts[..] else { panic!("{:?}", edit.parts) };
    t.ok(&day.command, day.input_with(json!("2026-12-30")));
    t.engine.turn();
    assert_eq!((t.task(&google, "title"), t.task(&google, "due")), (json!("Buy long rope"), json!("2026-12-30T00:00:00.000Z")));
    let tick = before.check.unwrap().action;
    for on in [true, false] {
        t.ok(&tick.command, tick.input_with(json!(on)));
        t.engine.turn();
        assert_eq!((t.rows().len(), t.rows()[0].id.as_str(), t.rows()[0].check.as_ref().unwrap().on), (1, before.id.as_str(), on));
    }
    // The id of Google does as well.
    t.ok("change_task", json!({ "list": "list-1", "id": google, "title": "Buy rope" }));
    t.ok(&delete.command, delete.input.clone());
    t.engine.turn();
    assert!(t.rows().is_empty() && t.task(&google, "deleted") == true);

    // With the panel closed nobody needs the first id any more.
    t.ok("add_task", json!({ "value": "Mend the sail" }));
    t.engine.turn();
    let first = t.rows().remove(0).id;
    t.engine.sight(Sight::Something);
    t.engine.turn();
    assert_ne!(t.rows()[0].id, first);
}

#[test]
fn a_long_name_of_a_task_is_not_cut_at_google() {
    let long = format!("{}end", "word ".repeat(60));
    let t = seen("long-name", |g| g.put_task("a", json!({ "title": long })));
    let r = t.rows().remove(0);
    let edit = r.edit.unwrap();
    assert!(r.title.chars().count() <= 201 && edit.text == long);
    t.ok(&edit.action.command, edit.action.input_with(json!(long[5..])));
    t.engine.turn();
    assert_eq!(t.task("a", "title"), json!(long[5..]));
    t.ok("add_task", json!({ "value": "x".repeat(1024) }));
    t.engine.turn();
    assert!(t.g().tasks.values().any(|x| x["title"] == "x".repeat(1024)));
}

#[test]
fn mark_unread_means_the_mail_in_the_inbox() {
    let t = seen("own-answer", |g| {
        g.write("m1", "t-1", OLA, part("text/plain", "Boats at noon"));
        g.now.fetch_add(60_000, std::sync::atomic::Ordering::SeqCst);
        g.write("m2", "t-1", "me@example.com", part("text/plain", "I will be there"));
        g.label("m2", &["SENT"], &["INBOX", "UNREAD"]);
    });
    t.open("t-1");
    t.engine.turn();
    assert!(!t.unread("m1") && main_rows(&t)[0].id == "letter-m2");
    t.click("Mark unread");
    t.engine.turn();
    assert_eq!((t.unread("m1"), t.unread("m2"), main_rows(&t)[0].strong, t.island()[0].as_str()), (true, false, true, "1"));
}

#[test]
fn long_conversations_do_not_hide_the_others() {
    let long = |g: &mut Google, from: usize| {
        for i in from..from + 12 {
            g.now.fetch_add(1000, std::sync::atomic::Ordering::SeqCst);
            g.write(&format!("m{i:02}"), "t-long", OLA, Value::Null);
        }
    };
    let t = seen("many-pages", |g| {
        g.mail_page = 4;
        g.write("a", "t-a", OLA, Value::Null);
        g.label("a", &[], &["UNREAD"]);
        g.now.fetch_add(1000, std::sync::atomic::Ordering::SeqCst);
        g.write("b", "t-b", PER, Value::Null);
        long(g, 0);
    });
    let look = |t: &Test| main_rows(t).iter().map(|r| (r.title.clone(), r.strong)).collect::<Vec<_>>();
    // The second one is unread behind twelve others that are.
    assert_eq!(look(&t), [("Ola (12)".into(), true), ("Per".into(), true), ("Ola".into(), false)]);
    assert!(t.notes().is_empty() && labels(&t.main().parts).is_empty());
    // Further back than it looks: then it says so, and no button promises more.
    long(&mut t.g(), 12);
    t.later(60);
    assert_eq!((look(&t).len(), t.notes(), labels(&t.main().parts)), (1, vec!["The rest is in Gmail.".to_string()], vec![]));
}

#[test]
fn an_empty_day_says_so_and_a_new_one_loads() {
    let t = Test::signed_in("empty-day");
    t.engine.sight(Sight::Panel);
    assert!(!says(&t, "day", "Nothing planned") && bars(&t, "day") == 1);
    t.engine.line(false);
    assert_eq!(bars(&t, "day"), 0, "nothing comes without a line");
    t.engine.line(true);
    t.g().error("GET", "/tasks/v1/users", 503, "backendError");
    t.engine.turn();
    assert!(says(&t, "day", "Nothing planned") && bars(&t, "day") == 1, "the tasks are still to come");
    t.later(60);
    assert!(says(&t, "day", "Nothing planned") && bars(&t, "day") == 0);
    t.g().event("tea22", "Tea", "19:00", "20:00");
    t.later(60);
    assert!(!says(&t, "day", "Nothing planned") && t.titles() == ["Tea"]);
}
