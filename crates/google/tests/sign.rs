//! Signing in and out, against the made-up Google.

mod common;

use common::*;
use mantel_google::engine::Phase;
use mantel_google::sign::Refusal;
use mantel_protocol::json;
use std::time::Duration;

fn phase(t: &Test) -> Phase {
    t.engine.with(|s| s.phase)
}
fn files(t: &Test) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(&t.folder).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    all.sort();
    all
}

#[test]
fn signs_in_shows_and_signs_out() {
    let t = Test::new("in");
    assert_eq!((phase(&t), t.sign_in()), (Phase::NoClient, Err(Refusal::BadClient)));
    assert_eq!(t.engine.turn(), None, "with nobody signed in nothing is ever asked");
    t.engine.set_client(CLIENT, SECRET).unwrap();
    {
        let mut g = t.g();
        g.event("boat1", "Boat trip", "17:00", "18:00");
        g.put_task("a", json!({ "title": "Paint the boat", "due": "2026-12-28T00:00:00.000Z" }));
        g.mail("m1", "Harbour plan");
    }
    // A stranger on this computer who does not know the state is not heard, and an idle connection holds up nobody.
    *t.person.lock().unwrap() = Person::AgreesAfterAStranger;
    t.sign_in().unwrap();
    t.engine.turn();
    assert_eq!(t.titles(), ["Boat trip", "Paint the boat", "Sam Reed"]);
    assert_eq!(t.island(), ["1", "5:00 PM", "Boat trip"]);
    let rows = t.rows();
    assert_eq!((rows[0].detail.as_deref(), rows[1].detail.as_deref(), rows[2].detail.as_deref()), (Some("5:00 PM \u{2013} 6:00 PM"), Some("Tomorrow"), Some("Harbour plan")));

    // Nothing on the disk can be read as it is, and what came from Google is not there at all.
    assert_eq!(files(&t), ["account.dat", "client.dat", "state.dat"]);
    for f in files(&t) {
        let bytes = std::fs::read(t.folder.join(&f)).unwrap();
        for word in ["refresh-1", SECRET, OWNER, "Harbour", "Boat", "Paint"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{f} shows {word}");
        }
    }
    let kept = t.engine.with(|s| serde_json::to_string(&s.kept).unwrap());
    assert!(!kept.contains("Harbour") && !kept.contains("Boat") && !kept.contains("Paint"), "{kept}");

    assert_eq!(t.engine.sign_out(false), Ok(true));
    assert!(t.g().refresh.is_empty(), "Google has forgotten it, too");
    assert_eq!(files(&t), ["client.dat"]);
    assert_eq!(phase(&t), Phase::Out);
    let asked = t.asked();
    assert_eq!(t.later(3600), None);
    assert_eq!(t.asked(), asked, "signed out, nothing is asked");
    assert!(t.rows().is_empty() && t.notices().is_empty());
    assert_eq!(t.engine.sign_out(true), Ok(true));
    assert!(files(&t).is_empty());
}

#[test]
fn a_refusal_has_a_name() {
    let t = Test::new("no");
    t.engine.set_client(CLIENT, SECRET).unwrap();
    *t.person.lock().unwrap() = Person::Refuses;
    assert_eq!(t.sign_in(), Err(Refusal::NotAllowed));
    *t.person.lock().unwrap() = Person::Leaves;
    assert_eq!(t.engine.sign_in(Duration::from_millis(200), |_| ()), Err(Refusal::TimedOut));
    assert_eq!(t.engine.sign_in(Duration::from_secs(20), |c| c.cancel()), Err(Refusal::Cancelled));
    *t.person.lock().unwrap() = Person::Agrees;
    t.g().scope = "openid".into();
    assert_eq!(t.sign_in(), Err(Refusal::NotAllowed), "all boxes were left empty");
    t.engine.set_client("2-other.apps.googleusercontent.com", SECRET).unwrap();
    t.engine.set_client(CLIENT, "wrong").unwrap();
    assert_eq!(t.sign_in(), Err(Refusal::BadClient));
    assert_eq!((phase(&t), files(&t)), (Phase::Out, vec!["client.dat".to_string()]));
    assert_eq!(t.engine.set_client("not a client", "x").unwrap_err().0, "bad_client");
}

#[test]
fn a_part_that_was_not_allowed_is_named_and_left_alone() {
    let t = Test::new("part");
    t.engine.set_client(CLIENT, SECRET).unwrap();
    t.g().scope = "https://www.googleapis.com/auth/tasks".into();
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.sign_in().unwrap();
    t.engine.turn();
    assert_eq!(t.titles(), ["Paint the boat"]);
    assert_eq!(t.notes(), ["Calendar was not allowed.", "Gmail was not allowed."]);
    assert_eq!(t.count("GET /gmail") + t.count("GET /calendar"), 0);
    assert_eq!(t.engine.read_mail("m1", true).unwrap_err().0, "not_allowed");
}

#[test]
fn an_ended_sign_in_keeps_what_was_not_sent_for_the_same_person_only() {
    let mut t = Test::signed_in("ended");
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.engine.turn();
    // Withdrawn in the account, while somebody ticks a task here.
    t.g().refresh.clear();
    t.g().access.clear();
    t.engine.set_task("list-1", "a", Some(true), None, None).unwrap();
    assert_eq!(t.engine.turn(), None);
    assert_eq!((phase(&t), files(&t)), (Phase::Expired, vec!["client.dat".to_string(), "state.dat".into()]));
    assert_eq!(t.notes(), ["Google has ended the sign-in. Sign in again."]);
    t.restart();
    t.sign_in().unwrap();
    t.engine.turn();
    assert_eq!(t.task("a", "status"), "completed");

    // Once more, but then somebody else signs in.
    t.g().put_task("b", json!({ "title": "Mend the sail" }));
    t.engine.refresh().unwrap();
    t.engine.turn();
    t.g().refresh.clear();
    t.g().access.clear();
    t.engine.set_task("list-1", "b", Some(true), None, None).unwrap();
    t.engine.turn();
    t.g().owner = "kim@example.com".into();
    t.sign_in().unwrap();
    t.engine.turn();
    assert_eq!(t.task("b", "status"), "needsAction", "a change of one person must not reach another");
}

#[test]
fn an_old_access_token_is_renewed_once() {
    let t = Test::signed_in("renew");
    t.engine.turn();
    t.g().access.clear();
    t.g().mail("m1", "Harbour plan");
    let before = t.count("POST /token");
    t.later(3600);
    assert_eq!(t.titles(), ["Sam Reed"]);
    assert_eq!(t.count("POST /token"), before + 1);
    // Google takes back a token before its time.
    t.g().access.clear();
    t.g().mail("m2", "Tides");
    t.later(3600);
    assert_eq!(t.titles().len(), 2);
}

#[test]
fn a_sign_in_that_is_overtaken_by_a_sign_out_leaves_nothing() {
    let t = Test::new("overtaken");
    t.engine.set_client(CLIENT, SECRET).unwrap();
    let e = t.engine.clone();
    *t.person.lock().unwrap() = Person::Leaves;
    let r = t.engine.sign_in(Duration::from_secs(20), move |_| drop(e.sign_out(false)));
    assert_eq!((r, files(&t)), (Err(Refusal::Cancelled), vec!["client.dat".to_string()]));
    // Google cannot be told: here it is over all the same.
    *t.person.lock().unwrap() = Person::Agrees;
    t.sign_in().unwrap();
    t.g().fault("POST", "/revoke", How::Lose);
    assert_eq!(t.engine.sign_out(false), Ok(false));
    assert_eq!((phase(&t), files(&t)), (Phase::Out, vec!["client.dat".to_string()]));
}

#[test]
fn without_a_network_the_sign_in_stays() {
    let mut t = Test::signed_in("unplugged");
    t.g().put_task("a", json!({ "title": "Paint the boat" }));
    t.engine.turn();
    t.engine.set_task("list-1", "a", Some(true), None, None).unwrap();
    t.unplugged();
    let next = t.engine.turn().unwrap();
    assert!(next > t.time() + 1000, "not again and again");
    assert_eq!((phase(&t), t.notes()), (Phase::In, vec!["Offline".to_string()]));
    assert_eq!(t.engine.with(|s| s.kept.changes.len()), 1);
    assert_eq!(t.engine.sign_out(false), Ok(false));
    assert_eq!(files(&t), ["client.dat"]);
    assert_eq!(t.sign_in(), Err(Refusal::Unreachable));
}

#[test]
fn a_file_that_stays_does_not_keep_google_from_being_told() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = Test::signed_in("held");
    t.engine.turn();
    // Another program reads it and lets nobody delete it.
    let hold = || std::fs::OpenOptions::new().read(true).share_mode(3).open(t.folder.join("state.dat")).unwrap();
    let held = hold();
    assert_eq!(t.engine.sign_out(false).unwrap_err().0, "disk");
    assert!(t.g().refresh.is_empty(), "Google was told all the same");
    drop(held);
    assert_eq!((t.engine.sign_out(false), files(&t)), (Ok(true), vec!["client.dat".to_string()]));

    // Google cannot be told either. The next try must not say that it was.
    t.sign_in().unwrap();
    t.engine.turn();
    let held = hold();
    t.g().fault("POST", "/revoke", How::Lose);
    assert_eq!(t.engine.sign_out(false).unwrap_err().0, "disk");
    drop(held);
    t.g().fault("POST", "/revoke", How::Lose);
    assert_eq!(t.engine.sign_out(false), Ok(false));
    assert_eq!(t.g().refresh.len(), 1);
    assert_eq!(t.engine.sign_out(false), Ok(true));
    assert!(t.g().refresh.is_empty());
}
