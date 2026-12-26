//! Plays the recorded conversations in `samples` against the real connection. The first line says which side
//! is ours; docs/PROTOCOL.md lists the others.

use mantel_protocol::connection::MAX_CHANGES;
use mantel_protocol::line::LineReader;
use mantel_protocol::message::*;
use mantel_protocol::*;
use std::io::Write;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);

/// What the conversation tells our side, in the words of the samples.
struct Side {
    hub: Hub,
    tell: Mutex<Sender<Value>>,
}

impl Side {
    fn tell(&self, v: Value) {
        let _ = self.tell.lock().unwrap().send(v);
    }
}

impl Handler for Side {
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match call.command.as_str() {
            "echo" => reply.finish(Outcome::ok(call.input)),
            "slow" => {
                reply.progress(Some(0.5), Some("Half"));
                // On another thread, and late enough for the progress to be out: it would be left out otherwise.
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(50));
                    reply.finish(Outcome::ok(call.input))
                });
            }
            "wait" => {
                let reply = Arc::new(Mutex::new(Some(reply)));
                let later = reply.clone();
                reply.lock().unwrap().as_ref().unwrap().on_cancel(move || {
                    // Runs on another turn of this thread, never inside `on_cancel` here: the cancel comes later.
                    later.lock().unwrap().take().unwrap().finish(Outcome::Cancelled)
                });
            }
            other => panic!("a sample calls {other}"),
        }
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.hub.unsubscribe(topic, conn);
    }
    fn changed(&self, _: &Connection, topic: &str, revision: u64, data: &Arc<Value>) {
        self.tell(json!({ "changed": { "topic": topic, "revision": revision, "data": **data } }));
    }
    fn topic_closed(&self, _: &Connection, topic: &str, _: &str, _: &str) {
        self.tell(json!({ "closed": topic }));
    }
    fn visible(&self, _: &Connection, items: Vec<ItemRef>) {
        self.tell(json!({ "visible": items.iter().map(|i| format!("{}/{}", i.module, i.item)).collect::<Vec<_>>() }));
    }
    fn ended(&self, conn: &Connection, why: Ended) {
        self.hub.leave(conn);
        let why = match why {
            Ended::Closed => "closed",
            Ended::Left => "left",
            Ended::Broken(_) => "broken",
        };
        self.tell(json!({ "ended": why }));
    }
}

fn play(name: &'static str) {
    let (done, finished) = channel();
    let run = std::thread::spawn(move || {
        steps(name);
        let _ = done.send(());
    });
    // A conversation that hangs is a failure too, and should say so.
    if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = finished.recv_timeout(Duration::from_secs(30)) {
        panic!("{name} hangs");
    }
    if let Err(e) = run.join() {
        std::panic::resume_unwind(e);
    }
}

fn steps(name: &str) {
    let text = std::fs::read_to_string(format!("{}/samples/{name}.jsonl", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut lines = text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap_or_else(|e| panic!("{name}: {e}: {l}")));
    let head = lines.next().unwrap();
    assert!(head["about"].is_string());

    let (ours, theirs) = ends::duplex(head["room"].as_u64().unwrap_or(64 * 1024) as usize);
    let (tell, told) = channel();
    let hub = Hub::new();
    let side = Arc::new(Side { hub: hub.clone(), tell: Mutex::new(tell.clone()) });
    let server = head["side"] == "server";
    let (opened, conn) = channel();
    std::thread::spawn(move || {
        let r = if server {
            Connection::accept(ours, &Hello::new("Core", "0.1.0", Role::Core), SHORT, move |hello| match &hello.role {
                Role::Module { token, .. } if *token != Token::from_text("good") => Err(Refused::new(code::TOKEN, "Only Core starts modules.")),
                _ => Ok(side),
            })
        } else {
            Connection::open(ours, &Hello::new("Bar", "0.6.0", Role::Bar), side, SHORT)
        };
        let _ = opened.send(r);
    });

    let mut from_us = LineReader::new(theirs.read);
    let mut to_us = theirs.write;
    let mut ours: Option<Connection> = None;
    let mut next = |at: &str| -> Option<Value> { from_us.next_line().unwrap_or_else(|e| panic!("{at}: {e:?}")).map(|l| serde_json::from_slice(&l).unwrap()) };

    for (i, step) in lines.enumerate() {
        let at = format!("{name}.jsonl:{}", i + 2);
        let (what, v) = step.as_object().unwrap().iter().next().unwrap();
        match what.as_str() {
            "they" => writeln!(to_us, "{v}").unwrap(),
            "they_raw" => writeln!(to_us, "{}", v.as_str().unwrap()).unwrap(),
            // Our side may hang up before it has all of it.
            "they_long" => drop(writeln!(to_us, "{}", "x".repeat(v.as_u64().unwrap() as usize))),
            "they_leave" => (theirs.close)(),
            "we" => assert_eq!(next(&at).as_ref(), Some(v), "{at}"),
            "we_after_changes" => {
                let mut passed = 0;
                loop {
                    let line = next(&at).unwrap();
                    if line["kind"] != "change" {
                        assert_eq!(&line, v, "{at}");
                        break;
                    }
                    passed += 1;
                }
                assert!(passed <= MAX_CHANGES + 1, "{at}: {passed} changes came first");
            }
            "we_leave" => assert_eq!(next(&at), None, "{at}"),
            "do" => {
                if ours.is_none() {
                    ours = Some(conn.recv().unwrap().unwrap_or_else(|e| panic!("{at}: {e}")));
                }
                act(v, ours.as_ref().unwrap(), &hub, &tell);
            }
            "refused" => match conn.recv().unwrap() {
                Err(OpenError::Refused(r)) => assert_eq!(&r.code, v, "{at}"),
                Err(e) => panic!("{at}: {e:?}"),
                Ok(_) => panic!("{at}: not refused"),
            },
            "outcome" | "changed" | "closed" | "visible" | "ended" => expect(&told, &step, &at),
            other => panic!("{at}: no such step: {other}"),
        }
    }
    assert!(told.try_recv().is_err(), "{name}: more happened than the sample says");
}

fn act(v: &Value, conn: &Connection, hub: &Hub, tell: &Sender<Value>) {
    if let Some(call) = v.get("call") {
        let tell = tell.clone();
        let pending = conn.call(serde_json::from_value(call.clone()).unwrap());
        std::thread::spawn(move || tell.send(json!({ "outcome": Answer { id: pending.id, outcome: pending.wait() } })));
    } else if let Some(id) = v.get("cancel") {
        conn.cancel(id.as_u64().unwrap());
    } else if let Some(topic) = v.get("subscribe") {
        conn.subscribe(topic.as_str().unwrap());
    } else if let Some(topic) = v.get("set") {
        hub.set(topic.as_str().unwrap(), v["data"].clone()).unwrap();
    } else if let Some(topic) = v.get("count") {
        for n in 1..=v["to"].as_u64().unwrap() {
            hub.set(topic.as_str().unwrap(), json!({ "n": n })).unwrap();
        }
    } else if let Some(stop) = v.get("stop") {
        conn.stop(serde_json::from_value(stop.clone()).unwrap());
    } else {
        panic!("nothing to do: {v}");
    }
}

/// The outcome of a call and the end of the conversation come from two threads, so either may be first.
fn expect(told: &Receiver<Value>, step: &Value, at: &str) {
    thread_local!(static EARLY: std::cell::RefCell<Vec<Value>> = const { std::cell::RefCell::new(Vec::new()) });
    let early = EARLY.with_borrow_mut(|e| e.iter().position(|v| v == step).map(|i| e.remove(i)));
    if early.is_some() {
        return;
    }
    let got = told.recv_timeout(SHORT).unwrap_or_else(|_| panic!("{at}: nothing happened"));
    if &got == step {
        return;
    }
    assert!(got.get("ended").is_some() && step.get("outcome").is_some(), "{at}: {got}");
    EARLY.with_borrow_mut(|e| e.push(got));
    expect(told, step, at);
}

macro_rules! samples {
    ($($test:ident $file:literal)*) => {
        $(#[test] fn $test() { play($file) })*
        /// So that a new sample is not forgotten here.
        #[test]
        fn every_sample_is_played() {
            let mut there: Vec<String> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/samples")).unwrap()
                .map(|e| e.unwrap().path().file_stem().unwrap().to_str().unwrap().to_owned()).collect();
            let mut played = vec![$($file),*];
            there.sort();
            played.sort();
            assert_eq!(there, played);
        }
    };
}

samples! {
    sample_bar "bar"
    sample_module "module"
    sample_outcomes "outcomes"
    sample_newer_minor "newer-minor"
    sample_wrong_major "wrong-major"
    sample_refused "refused"
    sample_wrong_token "wrong-token"
    sample_no_hello "no-hello"
    sample_too_long_line "too-long-line"
    sample_broken_json "broken-json"
    sample_lost_reply "lost-reply"
    sample_event_gap "event-gap"
    sample_cancel "cancel"
    sample_slow_listener "slow-listener"
    sample_look "look"
    sample_notice "notice"
}
