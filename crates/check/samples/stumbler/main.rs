//! A module that does one thing wrong, named in `fault.txt` beside its manifest. Without that file it does nothing wrong.
//!
//! `flood` changes its topic without end; `hang` stops reading at the first call; `crash` ends right after its hello;
//! `bad_lines` says something that is not JSON; `late_reply 8000` answers `work` so many milliseconds late;
//! `blocks` works on the thread that reads; `two_replies` answers `work` twice; `ignores_cancel`; `bad_items` shows a button
//! for a command it does not have; `measures` goes on changing while nobody looks; `no_hello`; `wrong_hello` has a token of its own;
//! `stays` does not end when it should.

#[path = "../start.rs"]
mod start;

use mantel_protocol::message::{code, Stop};
use mantel_protocol::*;
use std::io::Write;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

type Raw = Arc<Mutex<Box<dyn Write + Send>>>;

/// Lets us say what `Connection` would never say.
struct Slip(Raw);
impl Write for Slip {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // Whole lines, or ours would come in between.
        self.0.lock().unwrap().write_all(buf).map(|()| buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Side {
    fault: String,
    late: Duration,
    hub: Hub,
    raw: Arc<OnceLock<Raw>>,
    over: Mutex<Sender<()>>,
}

impl Side {
    fn is(&self, fault: &str) -> bool {
        self.fault == fault
    }
}

fn items(n: u64, command: &str) -> Value {
    json!({ "island": { "item": "island", "label": "Stumbler", "parts": [{ "part": "text", "text": n.to_string(), "role": "number" }], "action": { "command": command } } })
}

impl Handler for Side {
    fn started(&self, _: &Connection) {
        let pause = match self.fault.as_str() {
            "crash" => std::process::exit(7),
            "flood" => Duration::from_millis(1),
            "measures" => Duration::from_millis(100),
            _ => return,
        };
        let hub = self.hub.clone();
        std::thread::spawn(move || {
            for n in 1.. {
                let _ = hub.set("stumbler/items", items(n, "work"));
                std::thread::sleep(pause);
            }
        });
    }

    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        if self.is("hang") {
            loop {
                std::thread::park();
            }
        }
        if call.command != "work" {
            return reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "Stumbler has no such command."));
        }
        let mut time = Duration::from_millis(call.input["ms"].as_u64().unwrap_or(300));
        if self.is("late_reply") {
            time += self.late;
        }
        if self.is("blocks") {
            std::thread::sleep(time);
            return reply.finish(Outcome::ok(Value::Null));
        }
        let (tell, stopped) = channel();
        // Kept, so that the wait below lasts even if nobody can cancel.
        let _keep = tell.clone();
        if !self.is("ignores_cancel") {
            reply.on_cancel(move || {
                let _ = tell.send(());
            });
        }
        let twice = self.is("two_replies").then(|| self.raw.get().unwrap().clone());
        std::thread::spawn(move || {
            let _keep = _keep;
            let cancelled = stopped.recv_timeout(time).is_ok();
            reply.finish(if cancelled { Outcome::Cancelled } else { Outcome::ok(Value::Null) });
            if let Some(raw) = twice {
                std::thread::sleep(Duration::from_millis(50));
                let _ = writeln!(raw.lock().unwrap(), "{}", json!({ "kind": "result", "id": call.id, "status": "ok" }));
            }
        });
    }

    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.is("bad_lines") {
            let _ = self.raw.get().unwrap().lock().unwrap().write_all(b"{\"kind\":\"snapshot\",\"topic\":\n");
        }
        if self.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.hub.unsubscribe(topic, conn);
    }

    fn stop(&self, conn: &Connection, _: Stop) {
        if !self.is("stays") {
            conn.close();
        }
    }
    fn ended(&self, _: &Connection, _: Ended) {
        if !self.is("stays") {
            let _ = self.over.lock().unwrap().send(());
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut launch = start::launched()?;
    let text = std::fs::read_to_string("fault.txt").unwrap_or_default();
    let mut words = text.split_whitespace();
    let fault = words.next().unwrap_or_default().to_owned();
    let late = Duration::from_millis(words.next().and_then(|w| w.parse().ok()).unwrap_or(8000));
    let (over, wait) = channel();
    if fault == "no_hello" {
        let _ = wait.recv();
    }
    if fault == "wrong_hello" {
        launch.token = Token::from_text("mine");
    }
    let hub = Hub::new();
    let _ = hub.set("stumbler/items", items(0, if fault == "bad_items" { "dance" } else { "work" }));
    let raw = Arc::new(OnceLock::new());
    let slip = {
        let raw = raw.clone();
        move |ends: Ends| {
            let shared = Arc::new(Mutex::new(ends.write));
            let _ = raw.set(shared.clone());
            Ends { write: Box::new(Slip(shared)), ..ends }
        }
    };
    let stays = fault == "stays";
    start::hello(&launch, "Stumbler", Arc::new(Side { fault, late, hub, raw, over: Mutex::new(over) }), slip)?;
    let _ = wait.recv();
    if stays {
        loop {
            std::thread::park();
        }
    }
    Ok(())
}
