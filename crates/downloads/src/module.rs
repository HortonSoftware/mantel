//! The conversation with Core.
use crate::engine::{Engine, Face, Wishes};
use crate::show::{items, PANEL, RING};
use crate::{lock, out, HOST};
use mantel_browser::native;
use mantel_browser::setup::Door;
use mantel_protocol::message::{code, ItemRef, Stop, StopReason};
use mantel_protocol::*;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "downloads/items";
/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

/// All that is kept: whether the browser was allowed to tell. Then nothing is offered while it is closed. It is a file without contents.
struct Allowed {
    file: PathBuf,
    now: bool,
}
impl Allowed {
    fn open(data: &Path) -> Allowed {
        let file = data.join("allowed");
        Allowed { now: file.exists(), file }
    }
    fn set(&mut self, on: bool) {
        if std::mem::replace(&mut self.now, on) != on {
            let _ = if on { std::fs::write(&self.file, "") } else { std::fs::remove_file(&self.file) };
        }
    }
}

struct Side {
    hub: Hub,
    /// None: another copy of this module has the browser.
    engine: Option<Engine>,
    allowed: Arc<Mutex<Allowed>>,
    setup: Door,
    data: PathBuf,
    /// The window is there, and closes once the extension is.
    setting_up: Arc<AtomicBool>,
    /// How Core calls us.
    module: String,
    over: Mutex<Sender<()>>,
}
impl Side {
    fn open(&self) -> Outcome {
        let Some(e) = &self.engine else { return Outcome::failed("taken", "Another Mantel is running, and it has the downloads.") };
        let face = e.face();
        if face.allowed {
            return Outcome::failed("done", "The browser tells its downloads already.");
        }
        if face.joined {
            e.ask();
            return Outcome::ok(Value::Null);
        }
        let program = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => return Outcome::failed("failed", e.to_string()),
        };
        if native::register(&HOST, &program, &self.data).is_err() {
            return Outcome::failed("failed", "The browser could not be told about Mantel.");
        }
        self.setting_up.store(true, Relaxed);
        self.setup.open("Downloads", program.with_file_name("extension"), native::browser(None));
        Outcome::ok(Value::Null)
    }
}
impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            self.setup.look(Look::read(data));
        } else if let Some(e) = &self.engine {
            let on = |k: &str| data[k].as_bool().unwrap_or(true);
            e.wishes(Wishes { notice: on("notice"), steam: on("steam") });
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match (call.command.as_str(), &self.engine) {
            ("setup", _) => reply.finish(self.open()),
            // It could be a program. It is not marked as destructive, or a click in the bar would be asked about.
            ("open", _) if call.from != names::BAR && !call.confirmed => reply.finish(Outcome::denied("Only the person can open a download.")),
            (c @ ("open" | "show" | "pause" | "resume" | "cancel" | "hide"), Some(e)) => e.call(c, call.input["id"].as_u64().unwrap_or(0), Box::new(move |o| reply.finish(o))),
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "There is no such command here.")),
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
    fn visible(&self, _: &Connection, all: Vec<ItemRef>) {
        let sees = |i: &str| all.iter().any(|r| r.module == self.module && r.item == i);
        if let Some(e) = &self.engine {
            e.seen(sees(RING), sees(PANEL));
        }
    }
    fn stop(&self, conn: &Connection, stop: Stop) {
        if stop.reason == StopReason::Off {
            // Switched on again, the bar offers the setup until the extension has said that it may.
            lock(&self.allowed).set(false);
        }
        conn.close();
    }
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = lock(&self.over).send(());
    }
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let data = Path::new(&launch.data).to_path_buf();
    let allowed = Arc::new(Mutex::new(Allowed::open(&data)));
    let (hub, setup) = (Hub::new(), Door::default());
    let _ = hub.set(ITEMS, json!(items(&Default::default(), !lock(&allowed).now)));
    let setting_up = Arc::<AtomicBool>::default();
    // What is told here can need the engine, which is there only after this.
    let own = Arc::<Mutex<Option<Engine>>>::default();
    let (h, a, d, up, e) = (hub.clone(), allowed.clone(), setup.clone(), setting_up.clone(), own.clone());
    let engine = Engine::start(&HOST, Wishes::default(), Box::new(out::go), move |book, face: Face| {
        if (face.allowed || face.refused) && up.swap(false, Relaxed) {
            // The extension has been loaded. What is left is a press in the browser.
            d.close();
            if let Some(e) = lock(&e).as_ref().filter(|_| !face.allowed) {
                e.ask();
            }
        }
        let known = {
            let mut a = lock(&a);
            if face.allowed || face.refused {
                a.set(face.allowed);
            }
            a.now
        };
        let _ = h.set(ITEMS, json!(items(book, !known)));
    })
    .ok();
    lock(&own).clone_from(&engine);
    if engine.is_some() {
        // The extension may be there already, for another module. If this fails, `setup` says why.
        let _ = std::env::current_exe().and_then(|p| native::register(&HOST, &p, &data));
    }
    let (over, wait) = channel();
    let side = Arc::new(Side { hub, engine, allowed, setup, setting_up, data, module: launch.module.clone(), over: Mutex::new(over) });
    let stream = pipe::connect(&pipe::PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Downloads", env!("CARGO_PKG_VERSION"), role), side.clone(), SHORT)?;
    let _ = wait.recv();
    drop(conn);
    if let Some(e) = &side.engine {
        e.end();
        native::unregister(&HOST, &side.data);
    }
    side.setup.close();
    Ok(())
}
