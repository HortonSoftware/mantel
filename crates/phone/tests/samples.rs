//! The conversations that the app plays, too (`phone/link/src/test/kotlin/Samples.kt`), here from the side of the PC.

use mantel_phone::desk::{Answer, At, Desk, Fate, Out};
use mantel_phone::parcels::{not, End, Parcel, Way};
use mantel_phone::remote::{Heard, Track};
use mantel_phone::talk::{Line, Say};
use mantel_protocol::{json, Value};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

const START: u64 = 1_790_000_000_000;

/// What the engine would have to do, as the samples have it.
fn asked(desk: &Desk, o: &Out) -> Value {
    let without = |mut v: Value| {
        v.as_object_mut().unwrap().retain(|k, v| !v.is_null() || k == "shots");
        v
    };
    without(match o {
        Out::Look => json!({ "look": { "media": desk.remote.media, "pc": desk.remote.pc } }),
        Out::Browse(on) => json!({ "browse": on }),
        Out::Press { what, value } => json!({ "press": what, "value": value }),
        Out::Do { n, what, id } => json!({ "do": what, "n": n, "id": id }),
        Out::Remove { n, key } => json!({ "remove": key, "n": n }),
        Out::Shots { n, before, limit } => json!({ "shots": before, "n": n, "limit": limit }),
        Out::Fetch { n, key } => json!({ "fetch": key, "n": n }),
        Out::Begin(way, p) => json!({ "begin": way.word(), "id": p.id, "name": p.name, "n": p.n }),
        Out::CloseLane(id) => json!({ "close": id }),
        _ => panic!("{o:?}"),
    })
}
fn way(v: &Value) -> Way {
    if v == "in" {
        Way::In
    } else {
        Way::Out
    }
}
fn parcel(v: &Value) -> Parcel {
    Parcel { id: v["id"].as_str().unwrap().into(), name: v["name"].as_str().unwrap().into(), ..Parcel::default() }
}
fn track(v: &Value) -> Track {
    let (word, on, ms) = (|k: &str| v[k].as_str().unwrap().to_string(), |k: &str| v[k] == true, |k: &str| v[k].as_u64().unwrap());
    // The one cover that the samples have.
    let cover = v["cover"].as_str().map(|c| {
        assert_eq!(c, "/9j/2Q==");
        Arc::new(vec![0xff, 0xd8, 0xff, 0xd9])
    });
    Track {
        app: word("app"),
        title: word("title"),
        artist: word("artist"),
        playing: on("playing"),
        position: ms("position"),
        length: ms("length"),
        next: on("next"),
        prev: on("prev"),
        seek: on("seek"),
        cover,
    }
}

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
    let mut todo: Vec<Value> = Vec::new();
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
            if let Some(want) = d.get("asked") {
                assert_eq!(json!(std::mem::take(&mut todo)), *want, "{place}");
            }
            if let Some(t) = d.get("plays") {
                out.extend(desk.plays(Heard::Track(Some(t).filter(|t| !t.is_null()).map(track)), at));
            }
            if let Some(v) = d.get("volume") {
                out.extend(desk.plays(Heard::Volume { level: v["level"].as_f64().unwrap(), muted: v["muted"] == true }, at));
            }
            if let Some(t) = d.get("topic") {
                out.extend(desk.topic(t[0].as_str().unwrap(), &t[1], true));
            }
            // An answer belongs to the conversation in which it was asked for. After a break the samples have only late ones.
            let why = |v: &Value| v.get("why").map(|w| serde_json::from_value(w.clone()).unwrap());
            let (round, n) = (desk.round, |v: &Value| v["n"].as_u64().unwrap());
            if let Some(v) = d.get("did") {
                out.extend(desk.did(round, n(v), why(v).map_or(Ok(()), Err)));
            }
            if let Some(v) = d.get("gives") {
                out.extend(desk.shots(round, n(v), serde_json::from_value(v["files"].clone()).unwrap(), v["more"] == true));
            }
            if let Some(v) = d.get("fetched") {
                out.extend(desk.fetched(round, n(v), why(v).map_or_else(|| Ok(parcel(v)), Err), at));
            }
            if let Some(v) = d.get("send") {
                out.extend(desk.send(v.as_array().unwrap().iter().map(parcel).collect(), at).unwrap());
            }
            if let Some(v) = d.get("stop") {
                out.extend(desk.stop_files(way(v), at));
            }
            if let Some(v) = d.get("ended") {
                let end = why(v).map_or_else(|| End::Done(v["path"].as_str().unwrap().into()), not);
                out.extend(desk.ended(way(&v["way"]), v["id"].as_str().unwrap(), end, at));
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
                o => todo.push(asked(&desk, &o)),
            }
        }
    }
    assert!(said.is_empty(), "{name}: said and not expected: {said:?}");
    assert!(todo.is_empty(), "{name}: asked and not expected: {todo:?}");
}

#[test]
fn what_plays_is_told_while_the_phone_looks() {
    play("media");
}
#[test]
fn the_pc_is_pressed_from_the_phone() {
    play("remote");
}
#[test]
fn saved_pictures_come_a_page_at_a_time() {
    play("shots");
}
#[test]
fn files_are_offered_fetched_and_withdrawn() {
    play("files");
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
