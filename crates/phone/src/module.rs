//! The commands, and the conversation with Core.

use crate::alarm::Network;
use crate::desk::Fate;
use crate::engine::{Core, Engine, Tools};
use crate::parcels::Way;
use crate::{lock, out, show, window, ID};
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::*;
use std::error::Error;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);

/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

pub struct Side {
    pub engine: Arc<Engine>,
    pub window: window::Pairing,
    pub over: Mutex<Sender<()>>,
}

fn answer(reply: Reply) -> crate::desk::Answer {
    Box::new(move |r| {
        reply.finish(match r {
            Ok(()) => Outcome::ok(Value::Null),
            Err(why) => Outcome::failed("phone", why),
        })
    })
}

fn told(reply: Reply) -> crate::desk::Tell {
    Box::new(move |f| {
        reply.finish(match f {
            Fate::Done => Outcome::ok(Value::Null),
            Fate::Not(why) => Outcome::failed("phone", why),
            Fate::Unsure => Outcome::uncertain("The connection broke, and the phone does not say whether it was sent."),
        })
    })
}

/// The other modules.
struct Through(Connection);
impl Core for Through {
    fn call(&self, call: Call, done: Box<dyn FnOnce(Outcome) + Send>) {
        let mut done = Some(done);
        self.0.call_then(call, move |u| {
            if let (Update::Done(o), Some(done)) = (u, done.take()) {
                done(o);
            }
        });
    }
    fn listen(&self, topics: &[&str], on: bool) {
        topics.iter().for_each(|t| if on { self.0.subscribe(t) } else { self.0.unsubscribe(t) });
    }
}

/// `from` is what Core says about who asks. What speaks for the person, gives away what they copied, or opens a page takes a press in
/// the bar or of a shortcut; no other module and no script may do it.
pub fn may(command: &str, from: &str) -> bool {
    let person = matches!(from, names::BAR | names::CORE);
    match command {
        "answer" | "ring" | "send_clip" | "follow" | "open" | "show" | "stop_files" => person,
        // These have the button for it.
        "send_file" => person || matches!(from, "library" | "capture" | "recording" | "menu" | "files"),
        _ => true,
    }
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        conn.subscribe(&names::settings_topic(ID));
        self.engine.meets(Arc::new(Through(conn.clone())));
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            self.window.look(Look::read(data));
        } else if topic != names::settings_topic(ID) {
            self.engine.topic(topic, data);
        } else {
            self.engine.no_gmail(data["no_gmail"] == true);
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        let e = &self.engine;
        let paired = e.with(|s| s.kept.phone.is_some());
        match call.command.as_str() {
            name if !may(name, &call.from) => return reply.finish(Outcome::denied("Only the person can do that, in the bar.")),
            "pair" => self.window.open(),
            "forget" => e.forget(),
            "connect" | "test" if !paired => return reply.finish(Outcome::failed("not_paired", "No phone is paired.")),
            "connect" => e.now(),
            "hide" => return e.hide(call.input["id"].as_str().unwrap_or_default(), answer(reply)),
            "answer" => {
                let word = |key: &str| call.input[key].as_str();
                return e.answer(word("id").unwrap_or_default(), word("act").unwrap_or_default(), word("value").map(Into::into), told(reply));
            }
            "follow" if !out::open(call.input["link"].as_str().unwrap_or_default()) => return reply.finish(Outcome::failed("link", "This link cannot be opened.")),
            "follow" => {}
            "ring" => return e.ring(true, answer(reply)),
            "stop_ring" => return e.ring(false, answer(reply)),
            "send_clip" => return e.send_clip(answer(reply)),
            "send_file" => {
                let paths = call.input["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(Into::into)).collect();
                return e.send_files(paths, answer(reply));
            }
            "open" | "show" => return answer(reply)(e.open_files(call.input["id"].as_str().unwrap_or_default(), call.command == "show")),
            "stop_files" => e.stop_files(if call.input["way"] == "out" { Way::Out } else { Way::In }),
            "test" => e.test(true),
            "stop_test" => e.test(false),
            "record" => {
                let (engine, hours) = (e.clone(), call.input["hours"].as_u64());
                // The newest of the phone first. Without it there is still what came before.
                return e.fresh(Box::new(move |_| {
                    // The desk is in use until this returns.
                    std::thread::spawn(move || reply.finish(Outcome::ok(json!({ "text": engine.report(hours) }))));
                }));
            }
            _ => return reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "Phone has no such command.")),
        }
        reply.finish(Outcome::ok(Value::Null));
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.engine.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.engine.hub.unsubscribe(topic, conn);
    }
    /// Somebody opens the panel to see whether the phone is there, so it is better not to have waited.
    fn visible(&self, _: &Connection, items: Vec<ItemRef>) {
        if items.iter().any(|i| i.item == show::PANEL) && self.engine.with(|s| s.kept.phone.is_some() && !s.desk.up) {
            self.engine.now();
        }
    }
    fn stop(&self, conn: &Connection, _: Stop) {
        conn.close();
    }
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = lock(&self.over).send(());
    }
}

/// The two threads of the engine. They end with the program.
pub fn run_by(engine: &Arc<Engine>) {
    engine.starts();
    let (a, b) = (engine.clone(), engine.clone());
    std::thread::spawn(move || a.look_after());
    std::thread::spawn(move || b.stay());
}

/// The program.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    // Only the phone gets to see it.
    let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
    let data = std::path::PathBuf::from(launch.data.clone());
    let tools = if std::env::var_os("MANTEL_TEST").is_some() { Tools::made_up(&data) } else { Tools::windows() };
    let engine = Arc::new(Engine::with_tools(data, name, tools)?);
    let (over, wait) = channel();
    let stream = pipe::connect(&pipe::PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let side = Side { engine: engine.clone(), window: window::Pairing::new(engine.clone()), over: Mutex::new(over) };
    Connection::open(stream.ends()?, &Hello::new("Phone", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;

    let told = engine.clone();
    let _network = Network::listen(move || told.now());
    run_by(&engine);
    let _ = wait.recv();
    Ok(())
}
