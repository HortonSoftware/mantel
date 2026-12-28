//! The commands, and the conversation with Core.

use crate::alarm::{Alarm, Line};
use crate::engine::{chance, refused, Engine, No, Sight, World};
use crate::http::WinHttp;
use crate::outbox::Due;
use crate::sign::{mail_page, Places};
use crate::when::{now, read_day, Moment, Zone};
use crate::{lock, pictures, show, window};
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::page::PageAsk;
use mantel_protocol::*;
use std::error::Error;
use std::os::windows::process::CommandExt;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};

/// How long the person has in the browser.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
const SHORT: Duration = Duration::from_secs(5);

/// Opens a page in the browser of the person. Outside of our job, or the browser would close when the module is switched off.
fn browse(url: &str) -> std::io::Result<()> {
    let folder = std::env::var_os("SystemRoot").ok_or(std::io::ErrorKind::NotFound)?;
    let program = std::path::Path::new(&folder).join("System32").join("rundll32.exe");
    std::process::Command::new(program).arg("url.dll,FileProtocolHandler").arg(url).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0 | CREATE_NO_WINDOW.0).spawn().map(drop)
}

pub struct Side {
    module: String,
    engine: Arc<Engine>,
    window: Arc<window::Setup>,
    over: Mutex<Sender<()>>,
}

fn answer(r: Result<Value, No>) -> Outcome {
    match r {
        Ok(v) => Outcome::ok(v),
        Err(No(code, text)) => Outcome::failed(code, text),
    }
}

fn day(text: &str) -> Result<i64, No> {
    read_day(text).ok_or(No(code::BAD_INPUT, "A day is written like 2026-12-27."))
}

/// The same for one that can be taken away.
fn due(text: &str) -> Result<Due, No> {
    if text.is_empty() {
        Ok(Due::Never)
    } else {
        day(text).map(Due::On)
    }
}

/// All that is done at once. None: there is no such command.
pub fn command(e: &Engine, name: &str, input: &Value) -> Option<Outcome> {
    let text = |key: &str| input[key].as_str();
    // Core has checked that they are there.
    let must = |key: &str| text(key).unwrap_or("");
    let moment = |key: &str| text(key).map(|t| Moment::read(t, e.world.zone).ok_or(No(code::BAD_INPUT, "A time is written like 2026-12-27T16:00."))).transpose();
    let done = |r: Result<(), No>| r.map(|()| Value::Null);
    let id = must("id");
    Some(answer(match name {
        "set_client" => done(e.set_client(id, must("secret"))),
        "cancel_sign_in" => {
            e.cancel_sign_in();
            Ok(Value::Null)
        }
        "refresh" => done(e.refresh()),
        "hide" => done(e.hide(id)),
        "mark_read" if input["conversation"] == true => done(e.read_talk(id)),
        "mark_read" => done(e.read_mail(id, true)),
        "mark_unread" => done(e.mark_unread(id)),
        "archive" => done(e.archive(id)),
        "open_mail" => done(e.open(e.with(|s| s.thread_of(id).map(|t| mail_page(s.kept.owner.as_deref(), &t))))),
        // The text comes later, see [`Side::call`].
        "open_letter" => done(e.open_letter(id)),
        "close_letter" => {
            e.close_letter();
            Ok(Value::Null)
        }
        "unfold" => done(e.unfold(id)),
        // This one may ask Google or the web, see `call`.
        "read_page" => read_page(e, input, &|| false),
        "show_pictures" => done(e.show_pictures(id)),
        "always_pictures" => done(e.always_pictures(id, input["value"] != false)),
        "older" => done(e.older()),
        "switch_on" => done(e.switch_on()),
        "open_event" => done(e.open(e.with(|s| s.event(must("calendar"), id)?.link.clone()))),
        "open_task" => done(e.open(e.with(|s| s.lists.get(must("list"))?.tasks.get(s.task_id(id))?.link.clone()))),
        "tick_task" => done(e.set_task(must("list"), id, Some(input["value"] == true), None, None)),
        "add_task" => text("due").map(day).transpose().and_then(|due| e.add_task(text("list"), text("title").unwrap_or(must("value")), due)).map(|id| json!({ "id": id })),
        "change_task" => done(text("due").map(due).transpose().and_then(|due| e.set_task(must("list"), id, None, text("title").or(text("value")), due))),
        "set_task_day" => done(due(must("value")).and_then(|due| e.set_task(must("list"), id, None, None, Some(due)))),
        "delete_task" => done(e.delete_task(must("list"), id)),
        "add_event" => moment("start").and_then(|start| {
            let start = start.ok_or(No(code::BAD_INPUT, "It needs a start."))?;
            e.add_event(text("calendar"), must("title"), start, moment("end")?).map(|id| json!({ "id": id }))
        }),
        "change_event" => done(moment("start").and_then(|start| e.set_event(must("calendar"), id, text("title"), start, moment("end")?))),
        "delete_event" => done(e.delete_event(must("calendar"), id)),
        // This one may ask Google, see `call`.
        "look_days" => e.look_days(must("from"), must("until")),
        _ => return None,
    }))
}

/// `gone`: whoever asked does not want it any more.
fn read_page(e: &Engine, input: &Value, gone: &dyn Fn() -> bool) -> Result<Value, No> {
    let ask: PageAsk = serde_json::from_value(input.clone()).map_err(|_| No(code::BAD_INPUT, "It needs a mail and a place in it."))?;
    e.read_page(input["id"].as_str().unwrap_or(""), &ask, gone)
}

impl Side {
    /// `over` hears when the connection has ended.
    pub fn new(module: String, engine: Arc<Engine>, over: Sender<()>) -> Side {
        Side { module, window: Arc::new(window::Setup::new(engine.clone())), engine, over: Mutex::new(over) }
    }
    fn sign_in(&self, reply: Reply) {
        let engine = self.engine.clone();
        std::thread::spawn(move || {
            let result = engine.sign_in(PATIENCE, |cancel| {
                reply.progress(None, Some("Waiting for the browser"));
                reply.on_cancel(move || cancel.cancel());
            });
            reply.finish(match result {
                Ok(()) => Outcome::ok(Value::Null),
                Err(crate::sign::Refusal::Cancelled) => Outcome::Cancelled,
                Err(why) => refused(why),
            });
        });
    }
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            self.window.look(Look::read(data));
        } else {
            self.engine.load_pictures(data["pictures"] == true);
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match call.command.as_str() {
            "set_up" => {
                self.window.open();
                reply.finish(Outcome::ok(Value::Null));
            }
            "sign_in" if self.engine.with(|s| s.client.is_none()) => {
                self.window.open();
                reply.finish(Outcome::ok(Value::Null));
            }
            "sign_in" => self.sign_in(reply),
            // It asks Google, so it must not hold up the others.
            "sign_out" => {
                let (engine, client) = (self.engine.clone(), call.input["client"] == true);
                std::thread::spawn(move || {
                    reply.finish(match engine.sign_out(client) {
                        Ok(true) => Outcome::ok(Value::Null),
                        Ok(false) => Outcome::failed("not_withdrawn", "Signed out here, but Google could not be told. Remove Mantel at myaccount.google.com/connections."),
                        Err(No(code, text)) => Outcome::failed(code, text),
                    });
                });
            }
            // Gmail is asked on a thread of its own: neither the next click nor a turn that is under way has to be waited for.
            "open_letter" => {
                reply.finish(command(&self.engine, "open_letter", &call.input).unwrap_or(Outcome::Cancelled));
                let engine = self.engine.clone();
                std::thread::spawn(move || engine.read_letter());
            }
            // These, too.
            "look_days" | "read_page" => {
                let engine = self.engine.clone();
                std::thread::spawn(move || {
                    let o = match call.command.as_str() {
                        "read_page" => Some(answer(read_page(&engine, &call.input, &|| reply.is_cancelled()))),
                        name => command(&engine, name, &call.input),
                    };
                    if let Some(o) = o {
                        let o = if reply.is_cancelled() { Outcome::Cancelled } else { o };
                        reply.finish(o);
                    }
                });
            }
            name => reply.finish(command(&self.engine, name, &call.input).unwrap_or_else(|| Outcome::failed(code::UNKNOWN_COMMAND, "Google has no such command."))),
        }
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.engine.world.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.engine.world.hub.unsubscribe(topic, conn);
    }
    fn visible(&self, _: &Connection, items: Vec<ItemRef>) {
        self.engine.sight(match () {
            _ if items.iter().any(|i| i.item == show::PANEL) => Sight::Panel,
            _ if items.is_empty() => Sight::Nothing,
            _ => Sight::Something,
        });
    }
    fn stop(&self, conn: &Connection, _: Stop) {
        conn.close();
    }
    /// Whatever is under way is on the disk, so nothing has to be waited for.
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = lock(&self.over).send(());
    }
}

/// One thread asks Google, and one looks after the reminders. So these are in time also while Google does not answer.
pub fn run_by(engine: Arc<Engine>, alarm: Arc<Alarm>, clock: Arc<Alarm>) {
    let e = engine.clone();
    std::thread::spawn(move || loop {
        let next = e.tick();
        clock.sleep(next);
    });
    std::thread::spawn(move || loop {
        let next = engine.turn();
        alarm.sleep(next);
    });
}

/// The program.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let alarm = Arc::new(Alarm::new()?);
    let clock = Arc::new(Alarm::new()?);
    let (bell, both, wound) = (alarm.clone(), clock.clone(), clock.clone());
    let engine = Arc::new(Engine::new(World {
        web: Box::new(WinHttp::default()),
        places: Places::google(),
        folder: launch.data.clone().into(),
        hub: Hub::new(),
        zone: Zone::Windows,
        now: Box::new(now),
        chance: Box::new(chance),
        open: Box::new(browse),
        picture: Box::new(pictures::fetch),
        wake: Box::new(move || {
            bell.ring();
            both.ring();
        }),
        wound: Box::new(move || wound.ring()),
    }));
    let told = engine.clone();
    // Without it a request that fails says the same.
    let _line = Line::listen(move |up| told.line(up));

    let (over, wait) = channel();
    let stream = pipe::connect(&pipe::PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let side = Side::new(launch.module.clone(), engine.clone(), over);
    Connection::open(stream.ends()?, &Hello::new("Google", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;

    run_by(engine, alarm, clock);
    // The end of the program ends whatever is still being asked.
    let _ = wait.recv();
    Ok(())
}

/// For the window: signs in without anybody waiting for the answer. What went wrong shows there.
pub fn sign_in_from_window(engine: &Engine) -> Result<(), &'static str> {
    engine.sign_in(PATIENCE, |_| ()).map_err(|r| r.text())
}

/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");
