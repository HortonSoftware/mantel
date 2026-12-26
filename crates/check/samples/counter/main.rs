//! A module as it should be: an island, a panel, a setting, and a slow command that says how far it is and can be
//! stopped. What it draws a chart of is measured only while somebody sees the chart.

#[path = "../start.rs"]
mod start;

use mantel_protocol::item::*;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::*;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct State {
    count: u64,
    step: u64,
    /// How far each slow count is.
    running: Vec<(u64, f64)>,
    /// One a second, only while the panel is seen.
    chart: Vec<f64>,
    seen: bool,
}

struct Counter {
    hub: Hub,
    file: PathBuf,
    state: Mutex<State>,
    seen: Condvar,
}

impl Counter {
    fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut s = self.state.lock().unwrap();
        let before = s.count;
        let result = f(&mut s);
        if s.count != before {
            // Beside it first, so that there is always a whole one.
            let new = self.file.with_extension("new");
            let _ = std::fs::write(&new, s.count.to_string()).and_then(|()| std::fs::rename(&new, &self.file));
        }
        let _ = self.hub.set("counter/items", serde_json::to_value(items(&s)).unwrap());
        result
    }

    fn measure(&self) {
        let mut s = self.state.lock().unwrap();
        loop {
            while !s.seen {
                s = self.seen.wait(s).unwrap();
            }
            drop(s);
            self.change(|s| {
                s.chart.push(s.count as f64);
                let more = s.chart.len().saturating_sub(60);
                s.chart.drain(..more);
            });
            s = self.state.lock().unwrap();
            if s.seen {
                s = self.seen.wait_timeout(s, Duration::from_secs(1)).unwrap().0;
            }
        }
    }
}

fn items(s: &State) -> Items {
    let number = |role| Part::Text { text: s.count.to_string(), role };
    let button = |label: &str, role, command: &str| Part::Button { label: label.into(), icon: None, role, press: Press::Action(Action::new(command)) };
    let mut panel = vec![number(TextRole::Title), button("Add", ButtonRole::Primary, "add"), button("Reset", ButtonRole::Danger, "reset")];
    if s.chart.len() > 1 {
        panel.push(Part::Chart { points: s.chart.clone(), top: None, label: "Count".into() });
    }
    let mut all = Items::from([
        ("island".into(), Item::Island(Island { label: "Counter".into(), parts: vec![number(TextRole::Number)], open: Some("panel".into()), action: None })),
        ("panel".into(), Item::Panel(Panel { title: "Counter".into(), parts: panel })),
    ]);
    if let Some((_, share)) = s.running.first() {
        let parts = vec![Part::Ring { level: Level::Share(*share), label: "Counting".into() }];
        all.insert("counting".into(), Item::Activity(Activity { label: "Counting".into(), parts, more: Vec::new(), urgency: Urgency::Low, open: Some("panel".into()), action: None }));
    }
    all
}

struct Side {
    counter: Arc<Counter>,
    over: Mutex<Sender<()>>,
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(&names::settings_topic("counter"));
    }

    fn changed(&self, _: &Connection, _: &str, _: u64, settings: &Arc<Value>) {
        let step = settings["step"].as_u64().unwrap_or(1);
        self.counter.change(|s| s.step = step);
    }

    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match call.command.as_str() {
            "add" => reply.finish(Outcome::ok(json!(self.counter.change(|s| {
                s.count += s.step;
                s.count
            })))),
            "reset" => {
                self.counter.change(|s| s.count = 0);
                reply.finish(Outcome::ok(Value::Null));
            }
            // It takes time, so it runs elsewhere: other calls are answered meanwhile.
            "count" => {
                let counter = self.counter.clone();
                std::thread::spawn(move || count(&counter, &call, reply));
            }
            "find" => {
                let query = call.input["query"].as_str().unwrap_or_default().to_lowercase();
                let count = self.counter.state.lock().unwrap().count.to_string();
                let found = !query.is_empty() && ("counter".contains(&query) || count.contains(&query));
                let row = Row { id: "count".into(), title: format!("Counter: {count}"), action: Some(Action::new("add")), ..Row::default() };
                reply.finish(Outcome::ok(serde_json::to_value(Results { results: found.then_some(row).into_iter().collect() }).unwrap()));
            }
            "process" => reply.finish(Outcome::ok(json!(std::process::id()))),
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "Counter has no such command.")),
        }
    }

    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.counter.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.counter.hub.unsubscribe(topic, conn);
    }

    fn visible(&self, _: &Connection, items: Vec<ItemRef>) {
        self.counter.state.lock().unwrap().seen = items.iter().any(|i| i.item == "panel");
        self.counter.seen.notify_all();
    }

    fn stop(&self, conn: &Connection, _: Stop) {
        conn.close();
    }
    /// Asked to end, or Core has died: the same for us.
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = self.over.lock().unwrap().send(());
    }
}

fn count(counter: &Counter, call: &Call, reply: Reply) {
    let times = call.input["times"].as_u64().unwrap_or(1);
    let pause = Duration::from_millis(call.input["pause_ms"].as_u64().unwrap_or(100));
    let (tell, stopped) = channel();
    reply.on_cancel(move || {
        let _ = tell.send(());
    });
    counter.change(|s| s.running.push((call.id, 0.0)));
    let mut outcome = None;
    for n in 1..=times {
        if stopped.recv_timeout(pause).is_ok() {
            outcome = Some(Outcome::Cancelled);
            break;
        }
        let share = n as f64 / times as f64;
        counter.change(|s| {
            s.count += s.step;
            s.running.iter_mut().filter(|r| r.0 == call.id).for_each(|r| r.1 = share);
        });
        reply.progress(Some(share), Some(&format!("{n} of {times}")));
    }
    let count = counter.change(|s| {
        s.running.retain(|r| r.0 != call.id);
        s.count
    });
    reply.finish(outcome.unwrap_or_else(|| Outcome::ok(json!(count))));
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let launch = start::launched()?;
    let file = PathBuf::from(&launch.data).join("count.txt");
    let count = std::fs::read_to_string(&file).ok().and_then(|t| t.parse().ok()).unwrap_or(0);
    let counter = Arc::new(Counter { hub: Hub::new(), file, state: Mutex::new(State { count, step: 1, ..State::default() }), seen: Condvar::new() });
    counter.change(|_| ());
    let measuring = counter.clone();
    std::thread::spawn(move || measuring.measure());

    let (over, wait) = channel();
    start::hello(&launch, "Counter", Arc::new(Side { counter, over: Mutex::new(over) }), |ends| ends)?;
    // The end of the program ends whatever still counts.
    let _ = wait.recv();
    Ok(())
}
