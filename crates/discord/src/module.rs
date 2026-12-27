//! The commands, and the conversation with Core.

use crate::engine::{Do, Engine, World, LOOK_EVERY};
use crate::rpc::places;
use crate::sign::{Client, Places, Why, PAGE};
use crate::{lock, show, window};
use mantel_google::http::WinHttp;
use mantel_google::when::now;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::*;
use std::error::Error;
use std::os::windows::process::CommandExt;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};

const SHORT: Duration = Duration::from_secs(5);

/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

/// Opens the page for applications in the browser of the person. Outside of our job, or the browser would close with the module.
pub(crate) fn open_page() -> std::io::Result<()> {
    let folder = std::env::var_os("SystemRoot").ok_or(std::io::ErrorKind::NotFound)?;
    let program = std::path::Path::new(&folder).join("System32").join("rundll32.exe");
    std::process::Command::new(program).arg("url.dll,FileProtocolHandler").arg(PAGE).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0 | CREATE_NO_WINDOW.0).spawn().map(drop)
}

/// What a command asks for. None: it is not one for the engine.
pub fn read(name: &str, input: &Value) -> Option<Result<Do, Outcome>> {
    // Core has checked that what has to be there is there.
    let text = |key: &str| input[key].as_str().unwrap_or("").to_string();
    let value = input["value"].as_bool();
    Some(Ok(match name {
        "set_client" => match Client::new(&text("id"), &text("secret")) {
            Ok(c) => Do::SetClient(c),
            Err(why) => return Some(Err(Outcome::failed(code::BAD_INPUT, why))),
        },
        "sign_in" => Do::SignIn,
        "sign_out" => Do::SignOut(input["client"] == true),
        "mute" => Do::Mute(value),
        "deafen" => Do::Deafen(value),
        "hang_up" => Do::HangUp,
        "volume" => Do::Volume { id: text("id"), to: input["value"].as_i64(), by: input["by"].as_i64().unwrap_or(0) },
        "microphone" => Do::Microphone(text("value")),
        "speakers" => Do::Speakers(text("value")),
        _ => return None,
    }))
}

/// How it went, for Core.
pub fn outcome(r: Result<Value, Why>) -> Outcome {
    match r {
        Ok(v) if v["withdrawn"] == false => Outcome::failed("not_withdrawn", "Signed out here, but Discord could not be told. Remove it there under Authorized Apps."),
        Ok(_) => Outcome::ok(Value::Null),
        Err(Why::Cancelled) => Outcome::Cancelled,
        Err(why) => Outcome::failed(why.code(), why.text()),
    }
}

struct Side {
    engine: Arc<Engine>,
    window: window::Setup,
    over: Mutex<Sender<()>>,
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
    }
    fn changed(&self, _: &Connection, _: &str, _: u64, data: &Arc<Value>) {
        self.window.look(Look::read(data));
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match call.command.as_str() {
            "set_up" => {
                self.window.open();
                reply.finish(Outcome::ok(Value::Null));
            }
            "cancel_sign_in" => {
                self.engine.cancel_sign_in();
                reply.finish(Outcome::ok(Value::Null));
            }
            name => match read(name, &call.input) {
                Some(Ok(what)) => {
                    if matches!(what, Do::SignIn) {
                        reply.progress(None, Some("Waiting for Discord"));
                        let engine = self.engine.clone();
                        reply.on_cancel(move || engine.cancel_sign_in());
                    }
                    self.engine.ask(what, move |r| reply.finish(outcome(r)));
                }
                Some(Err(no)) => reply.finish(no),
                None => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "Discord has no such command.")),
            },
        }
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.engine.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.engine.hub.unsubscribe(topic, conn);
    }
    fn visible(&self, _: &Connection, items: Vec<ItemRef>) {
        self.engine.seen(items.iter().any(|i| i.item == show::PILL || i.item == show::PANEL));
    }
    fn stop(&self, conn: &Connection, _: Stop) {
        conn.close();
    }
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = lock(&self.over).send(());
    }
}

/// The program.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let engine = Arc::new(Engine::start(World {
        web: Box::new(WinHttp::default()),
        places: Places::discord(),
        pipes: places(),
        folder: launch.data.clone().into(),
        hub: Hub::new(),
        now,
        look_every: LOOK_EVERY,
    }));
    let (over, wait) = channel();
    let stream = pipe::connect(&pipe::PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let side = Side { window: window::Setup::new(engine.clone()), engine, over: Mutex::new(over) };
    Connection::open(stream.ends()?, &Hello::new("Discord", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;
    // Nothing has to be put away. The end of the program ends the conversation with Discord.
    let _ = wait.recv();
    Ok(())
}
