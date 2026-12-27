//! The conversations that the app plays, too (`phone/link/src/test/kotlin/Samples.kt`), here from the side of the PC.

use mantel_phone::desk::{Answer, At, Desk, Fate, Out};
use mantel_phone::talk::{Line, Say};
use mantel_protocol::{json, Value};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

const START: u64 = 1_790_000_000_000;

fn play(name: &str) {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(format!("{name}.jsonl"))).unwrap();
    let mut desk = Desk::default();
    let mut run = 0;
    let mut said = VecDeque::new();
    let mut noted: Vec<Line> = Vec::new();
    let answers: Arc<Mutex<Vec<&str>>> = Arc::default();
    let answer = || -> Answer {
        let a = answers.clone();
        Box::new(move |r| a.lock().unwrap().push(if r.is_ok() { "ok" } else { "failed" }))
    };
    let fates: Arc<Mutex<Vec<&str>>> = Arc::default();
    let mut copies = Vec::new();
    for (i, line) in text.lines().enumerate().skip(1) {
        let step: Value = serde_json::from_str(line).unwrap();
        let place = format!("{name}:{}", i + 1);
        let at = At { clock: START + run, run };
        let mut out = Vec::new();
        if let Some(want) = step.get("pc") {
            // The first word comes from the thread that connects.
            let got = if want["kind"] == "hello" { Some(desk.hello("PC")) } else { said.pop_front() };
            assert_eq!(serde_json::to_value(&got).unwrap(), *want, "{place}");
        }
        for key in ["phone", "phone_newer"] {
            if let Some(m) = step.get(key) {
                out.extend(desk.hear(serde_json::from_value::<Say>(m.clone()).unwrap(), at));
            }
        }
        if step.get("cut").is_some() {
            said.clear();
            out.extend(desk.down(at));
        }
        let d = &step["do"];
        run += d["wait"].as_u64().unwrap_or(0);
        if step["on"] == "pc" {
            if let Some(id) = d["hide"].as_str() {
                out.extend(desk.hide(id, at, answer()));
            }
            if d["check"] == true {
                out.extend(desk.check(at));
            }
            if d["test"] == true {
                out.extend(desk.start_test(at));
            }
            let word = |v: &Value| v.as_str().map(String::from);
            if let Some(a) = d.get("answer") {
                let f = fates.clone();
                let tell = Box::new(move |x| {
                    f.lock().unwrap().push(match x {
                        Fate::Done => "done",
                        Fate::Not(_) => "not",
                        Fate::Unsure => "unsure",
                    })
                });
                out.extend(desk.answer(a["id"].as_str().unwrap(), a["act"].as_str().unwrap(), word(&a["text"]), word(&a["once"]).unwrap(), at, tell));
            }
            if let Some(on) = d["ring"].as_bool() {
                out.extend(desk.ring(on, at, answer()));
            }
            if let Some(g) = d.get("give") {
                out.extend(desk.give(word(&g["text"]).unwrap(), false, at, answer()));
            }
            if d["tick"] == true {
                out.extend(desk.tick(at));
            }
            if let Some(want) = d["open"].as_u64() {
                assert_eq!((desk.due().map(|d| d - at.clock), fates.lock().unwrap().len()), (Some(want * 1000), 0), "{place}");
            }
            if let Some(want) = d["fate"].as_str() {
                assert_eq!(fates.lock().unwrap().drain(..).collect::<Vec<_>>(), [want], "{place}");
            }
            if let Some(want) = d["ringing"].as_bool() {
                assert_eq!(desk.ringing, want, "{place}");
            }
            if let Some(want) = d.get("copies") {
                assert_eq!(json!(std::mem::take(&mut copies)), *want, "{place}");
            }
            if let Some(want) = d.get("texts") {
                let got: serde_json::Map<String, Value> = desk.notices().map(|h| (h.notice.id.clone(), json!(h.notice.text))).collect();
                assert_eq!(Value::Object(got), *want, "{place}");
            }
            if d["hears"] == true {
                out.extend(desk.ask_record(at, answer()));
            }
            if let Some(want) = d["answered"].as_str() {
                assert_eq!(answers.lock().unwrap().drain(..).collect::<Vec<_>>(), [want], "{place}");
            }
            if let Some(want) = d.get("shows") {
                let got: serde_json::Map<String, Value> = desk.notices().map(|h| (h.notice.id.clone(), json!(if h.card { "card" } else { "history" }))).collect();
                assert_eq!(Value::Object(got), *want, "{place}");
            }
            if let Some(want) = d.get("noted") {
                assert_eq!(serde_json::to_value(&noted).unwrap(), *want, "{place}");
            }
        }
        let mut out = VecDeque::from(out);
        while let Some(o) = out.pop_front() {
            match o {
                Out::Copy { n, text, secret } => {
                    out.extend(desk.copied(n, true, if secret { String::new() } else { text.clone() }, at));
                    copies.push(text);
                }
                Out::Say(s) => said.push_back(s),
                Out::Note(l) => noted.push(l),
                Out::Close | Out::Forgotten => panic!("{place}: {o:?}"),
                Out::Heard(_) | Out::Known { .. } => {}
            }
        }
    }
    assert!(said.is_empty(), "{name}: said and not expected: {said:?}");
}

#[test]
fn a_day_with_dismissals_on_both_sides() {
    play("day");
}
#[test]
fn dismissed_while_the_phone_was_away() {
    play("away");
}
#[test]
fn changed_while_it_was_dismissed() {
    play("changed");
}
#[test]
fn a_test_in_the_sleep_of_the_phone() {
    play("test");
}
#[test]
fn replies_go_to_the_same_conversation() {
    play("reply");
}
#[test]
fn a_reply_is_sent_at_most_once() {
    play("broken");
}
#[test]
fn it_rings_until_somebody_stops_it() {
    play("ring");
}
#[test]
fn what_is_copied_goes_both_ways() {
    play("clip");
}
#[test]
fn where_it_is_from_is_said_and_it_goes_like_any_other() {
    play("place");
}
#[test]
fn the_first_app_is_asked_for_nothing_new() {
    play("old-phone");
}
#[test]
fn access_comes_later_and_goes() {
    play("access");
}
